"""Download, verify and manage separation helper and model installs on local disk."""

from __future__ import annotations

import contextlib
import hashlib
import http.client
import json
import os
import shutil
import subprocess
import urllib.request
import uuid
from collections.abc import Callable
from dataclasses import dataclass
from pathlib import Path
from typing import TypedDict
from urllib.error import HTTPError

from infamous_audio.adapters.separation.layout import (
    ACTIVE_FILE,
    helper_executable_name,
    helper_path,
)
from infamous_audio.adapters.separation.manifest import (
    ManifestInvalid,
    is_acceptable_url,
    is_safe_identifier,
    parse_manifest,
)
from infamous_audio.application.ports import InstalledHelper, UpdateStatus
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.jobs import CancelToken
from infamous_audio.domain.separation import SEPARATION_PROTOCOL, HelperVersion
from infamous_audio.domain.separation_manifest import (
    HelperBuild,
    ModelEntry,
    ModelFile,
    current_platform,
    version_sort_key,
)

# Contains a space, so it can never collide with a manifest identifier.
PARTIAL_DIR = "partial downloads"
HELPER_META = "helper.json"
MODEL_META = "model.json"
_CHUNK = 1 << 20
_TIMEOUT = 30
_MANIFEST_LIMIT = 4 << 20
_PROBE_TIMEOUT = 180

VersionProbe = Callable[[Path], HelperVersion]
Progress = Callable[[float], None]


class InstallError(AudioWorkflowError):
    """An install, activation or removal could not be completed."""


class OfflineRefused(InstallError):
    """Offline mode is on, so nothing was fetched."""


class InstallCancelled(InstallError):
    """The install was cancelled; temporary files were removed."""


class _KeepPartial(InstallError):
    """A transport failure; the partial file stays so the next attempt can resume."""


class _HelperMeta(TypedDict):
    version: str
    protocol: int


class _ModelFileMeta(TypedDict):
    name: str
    url: str
    sha256: str
    size: int


class _ModelMeta(TypedDict):
    id: str
    revision: str
    license: str
    note: str
    files: list[_ModelFileMeta]


def probe_helper_version(path: Path) -> HelperVersion:
    """Run ``<helper> --version`` and read its ``{version, protocol}`` JSON."""
    try:
        done = subprocess.run(
            [str(path), "--version"],
            capture_output=True,
            text=True,
            timeout=_PROBE_TIMEOUT,
            check=False,
        )
    except (OSError, subprocess.SubprocessError) as exc:
        raise InstallError(f"could not run the helper to check its version: {exc}") from exc
    try:
        data: object = json.loads(done.stdout.strip().splitlines()[-1])
    except (ValueError, IndexError) as exc:
        raise InstallError("the helper did not report a version") from exc
    if not isinstance(data, dict):
        raise InstallError("the helper did not report a version")
    version, protocol = data.get("version"), data.get("protocol")
    if not isinstance(version, str) or isinstance(protocol, bool) or not isinstance(protocol, int):
        raise InstallError("the helper reported an invalid version")
    return HelperVersion(version, protocol)


@dataclass(frozen=True)
class _Source:
    url: str
    sha256: str
    size: int


class LocalSeparationInstaller:
    def __init__(
        self,
        separation_dir: Path,
        models_dir: Path,
        public_key: bytes,
        offline: Callable[[], bool],
        version_probe: VersionProbe = probe_helper_version,
    ) -> None:
        self._sep = separation_dir
        self._models = models_dir
        self._public_key = public_key
        self._offline = offline
        self._probe = version_probe

    # ---- queries -------------------------------------------------------

    def installed(self) -> tuple[InstalledHelper, ...]:
        active = self._active_version()
        found: list[InstalledHelper] = []
        for child in self._children(self._sep):
            meta = self._read_helper_meta(child)
            exe = helper_path(self._sep, child.name)
            if meta is None or not exe.is_file():
                continue
            found.append(InstalledHelper(child.name, meta["protocol"], exe, child.name == active))
        return tuple(sorted(found, key=lambda h: version_sort_key(h.version), reverse=True))

    def active(self) -> InstalledHelper | None:
        return next((h for h in self.installed() if h.active), None)

    def installed_models(self) -> tuple[ModelEntry, ...]:
        found: list[ModelEntry] = []
        for model_dir in self._children(self._models):
            for revision_dir in self._children(model_dir):
                entry = self._read_model(revision_dir)
                if entry is not None:
                    found.append(entry)
        return tuple(found)

    def prune_candidates(self) -> tuple[InstalledHelper, ...]:
        """Versions beyond the active one and the newest other one. Never auto-removed."""
        others = [h for h in self.installed() if not h.active]
        return tuple(others[1:])

    # ---- manifest ------------------------------------------------------

    def check(self, manifest_url: str) -> UpdateStatus:
        if self._offline():
            return UpdateStatus(None, (), False, "Offline mode is on; not checking for updates.")
        if not is_acceptable_url(manifest_url):
            return UpdateStatus(None, (), False, "The manifest address is not acceptable.")
        try:
            signed = self._fetch(manifest_url)
            signature = self._fetch(manifest_url + ".sig")
        except HTTPError as exc:
            return UpdateStatus(None, (), False, f"Update server answered {exc.code}.")
        except (OSError, http.client.HTTPException, ValueError) as exc:
            return UpdateStatus(None, (), False, f"Could not reach the update server: {exc}")
        try:
            manifest = parse_manifest(signed, signature, self._public_key)
        except ManifestInvalid as exc:
            return UpdateStatus(None, (), False, f"The update manifest was rejected: {exc}")
        best = manifest.best_helper_for_platform(current_platform(), SEPARATION_PROTOCOL)
        active = self.active()
        newer = best
        if (
            best is not None
            and active is not None
            and version_sort_key(best.version) <= version_sort_key(active.version)
        ):
            newer = None
        have = {(m.id, m.revision) for m in self.installed_models()}
        missing = tuple(m for m in manifest.models if (m.id, m.revision) not in have)
        if best is None:
            message = "No compatible helper is published for this platform."
        elif newer is None:
            message = "The separation helper is up to date."
        else:
            message = f"Helper {newer.version} is available."
        return UpdateStatus(newer, missing, True, message)

    # ---- installs ------------------------------------------------------

    def install_helper(
        self, build: HelperBuild, on_progress: Progress, cancel: CancelToken
    ) -> None:
        self._refuse_offline()
        if not is_safe_identifier(build.version):
            raise InstallError(f"unsafe helper version: {build.version!r}")
        self._check_source(build.url, build.size)
        final = self._contained(self._sep, self._sep / build.version)
        staged = self._contained(self._sep, self._sep / PARTIAL_DIR / build.version)
        exe = staged / helper_executable_name()
        try:
            staged.mkdir(parents=True, exist_ok=True)
            done = self._download(
                _Source(build.url, build.sha256, build.size),
                exe,
                0,
                build.size,
                on_progress,
                cancel,
            )
            self._verify(exe, build.sha256, build.size, done)
            if os.name != "nt":
                exe.chmod(0o755)
            reported = self._probe(exe)
            if not reported.is_compatible:
                raise InstallError(
                    f"helper protocol {reported.protocol} is not compatible with this app "
                    f"(needs {SEPARATION_PROTOCOL})"
                )
            meta: _HelperMeta = {"version": build.version, "protocol": reported.protocol}
            (staged / HELPER_META).write_text(json.dumps(meta), encoding="utf-8")
            self._swap(staged, final)
        except _KeepPartial:
            raise
        except BaseException:
            self._discard(staged, self._sep)
            raise
        self._tidy(self._sep)
        on_progress(1.0)

    def install_model(self, entry: ModelEntry, on_progress: Progress, cancel: CancelToken) -> None:
        self._refuse_offline()
        if not is_safe_identifier(entry.id) or not is_safe_identifier(entry.revision):
            raise InstallError("unsafe model identifier")
        if not entry.files:
            raise InstallError("model lists no files")
        names = [f.name for f in entry.files]
        if len(set(names)) != len(names) or not all(is_safe_identifier(n) for n in names):
            raise InstallError("unsafe model file name")
        for f in entry.files:
            self._check_source(f.url, f.size)
        final = self._contained(self._models, self._models / entry.id / entry.revision)
        staged = self._contained(
            self._models, self._models / PARTIAL_DIR / entry.id / entry.revision
        )
        total = sum(f.size for f in entry.files)
        try:
            staged.mkdir(parents=True, exist_ok=True)
            base = 0
            for f in entry.files:
                target = self._contained(self._models, staged / f.name)
                got = self._download(
                    _Source(f.url, f.sha256, f.size), target, base, total, on_progress, cancel
                )
                self._verify(target, f.sha256, f.size, got)
                base += f.size
            meta = _ModelMeta(
                id=entry.id,
                revision=entry.revision,
                license=entry.license,
                note=entry.note,
                files=[
                    _ModelFileMeta(name=f.name, url=f.url, sha256=f.sha256, size=f.size)
                    for f in entry.files
                ],
            )
            (staged / MODEL_META).write_text(json.dumps(meta), encoding="utf-8")
            final.parent.mkdir(parents=True, exist_ok=True)
            self._swap(staged, final)
        except _KeepPartial:
            raise
        except BaseException:
            self._discard(staged, self._models)
            raise
        self._tidy(self._models)
        on_progress(1.0)

    # ---- activation and removal ---------------------------------------

    def activate(self, version: str) -> None:
        if not is_safe_identifier(version) or version not in {h.version for h in self.installed()}:
            raise InstallError(f"helper {version!r} is not installed")
        self._sep.mkdir(parents=True, exist_ok=True)
        temp = self._sep / f"{ACTIVE_FILE}.{uuid.uuid4().hex}.tmp"
        temp.write_text(version + "\n", encoding="utf-8")
        os.replace(temp, self._sep / ACTIVE_FILE)

    def remove(self, version: str) -> None:
        if not is_safe_identifier(version):
            raise InstallError(f"unsafe helper version: {version!r}")
        if version == self._active_version():
            raise InstallError("the active helper cannot be removed")
        if version not in {h.version for h in self.installed()}:
            raise InstallError(f"helper {version!r} is not installed")
        shutil.rmtree(self._contained(self._sep, self._sep / version))

    def remove_old(self) -> int:
        """Remove the prune candidates; returns the bytes freed."""
        freed = 0
        for helper in self.prune_candidates():
            folder = helper.path.parent
            freed += sum(p.stat().st_size for p in folder.rglob("*") if p.is_file())
            self.remove(helper.version)
        return freed

    # ---- internals -----------------------------------------------------

    def _refuse_offline(self) -> None:
        if self._offline():
            raise OfflineRefused("Offline mode is on; nothing was downloaded.")

    def _active_version(self) -> str | None:
        try:
            text = (self._sep / ACTIVE_FILE).read_text(encoding="utf-8").strip()
        except (OSError, ValueError):
            return None
        return text or None

    @staticmethod
    def _children(root: Path) -> list[Path]:
        if not root.is_dir():
            return []
        return sorted(p for p in root.iterdir() if p.is_dir() and is_safe_identifier(p.name))

    @staticmethod
    def _contained(root: Path, path: Path) -> Path:
        resolved_root = root.resolve()
        if not path.resolve().is_relative_to(resolved_root):
            raise InstallError("path escapes the install directory")
        return path

    @staticmethod
    def _check_source(url: str, size: int) -> None:
        if not is_acceptable_url(url):
            raise InstallError(f"download address is not acceptable: {url!r}")
        if size <= 0:
            raise InstallError("download size must be positive")

    @staticmethod
    def _read_helper_meta(folder: Path) -> _HelperMeta | None:
        try:
            data: object = json.loads((folder / HELPER_META).read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return None
        if not isinstance(data, dict):
            return None
        version, protocol = data.get("version"), data.get("protocol")
        if version != folder.name or isinstance(protocol, bool) or not isinstance(protocol, int):
            return None
        return {"version": folder.name, "protocol": protocol}

    @staticmethod
    def _read_model(folder: Path) -> ModelEntry | None:
        try:
            data: object = json.loads((folder / MODEL_META).read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return None
        if not isinstance(data, dict):
            return None
        ident, revision = data.get("id"), data.get("revision")
        licence, note, raw_files = data.get("license"), data.get("note"), data.get("files")
        if not (
            isinstance(ident, str)
            and isinstance(revision, str)
            and isinstance(licence, str)
            and isinstance(note, str)
            and isinstance(raw_files, list)
            and raw_files
            and folder.name == revision
            and folder.parent.name == ident
        ):
            return None
        files: list[ModelFile] = []
        for item in raw_files:
            if not isinstance(item, dict):
                return None
            name, url, sha, size = (item.get(k) for k in ("name", "url", "sha256", "size"))
            if not (
                isinstance(name, str)
                and isinstance(url, str)
                and isinstance(sha, str)
                and isinstance(size, int)
                and is_safe_identifier(name)
            ):
                return None
            path = folder / name
            if not path.is_file() or path.stat().st_size != size:
                return None
            files.append(ModelFile(name, url, sha, size))
        return ModelEntry(ident, revision, tuple(files), licence, note)

    @staticmethod
    def _fetch(url: str) -> bytes:
        with urllib.request.urlopen(url, timeout=_TIMEOUT) as response:  # noqa: S310
            data: bytes = response.read(_MANIFEST_LIMIT + 1)
        if len(data) > _MANIFEST_LIMIT:
            raise ValueError("response is too large")
        return data

    def _download(
        self,
        source: _Source,
        target: Path,
        base: int,
        total: int,
        on_progress: Progress,
        cancel: CancelToken,
    ) -> int:
        """Stream ``source`` into ``target`` (resuming a partial file); returns bytes on disk."""
        if cancel.cancelled:
            raise InstallCancelled("install cancelled")
        offset = target.stat().st_size if target.exists() else 0
        if offset > source.size:
            target.unlink()
            offset = 0
        if offset == source.size:
            on_progress(min(1.0, (base + offset) / total))
            return offset
        response = self._open(source.url, offset)
        try:
            if offset and not _resumes_at(response, offset):
                offset = 0
            mode = "ab" if offset else "wb"
            written = offset
            promised = _content_length(response)
            try:
                with target.open(mode) as out:
                    while True:
                        chunk = response.read(_CHUNK)
                        if not chunk:
                            break
                        out.write(chunk)
                        written += len(chunk)
                        on_progress(min(1.0, (base + written) / total))
                        if cancel.cancelled:
                            raise InstallCancelled("install cancelled")
                        if written > source.size:
                            break
                if promised is not None and written - offset < promised:
                    raise OSError("connection closed before the download finished")
            except (OSError, http.client.HTTPException) as exc:
                raise _KeepPartial(f"download interrupted: {exc}") from exc
        finally:
            response.close()
        return written

    @staticmethod
    def _open(url: str, offset: int) -> http.client.HTTPResponse:
        request = urllib.request.Request(url)
        if offset:
            request.add_header("Range", f"bytes={offset}-")
        try:
            response: http.client.HTTPResponse = urllib.request.urlopen(  # noqa: S310
                request, timeout=_TIMEOUT
            )
        except HTTPError as exc:
            raise InstallError(f"download failed: server answered {exc.code}") from exc
        except (OSError, http.client.HTTPException) as exc:
            raise _KeepPartial(f"download failed: {exc}") from exc
        return response

    @staticmethod
    def _verify(path: Path, sha256: str, size: int, written: int) -> None:
        if written != size or path.stat().st_size != size:
            raise InstallError(f"size mismatch for {path.name}: expected {size} bytes")
        digest = hashlib.sha256()
        with path.open("rb") as handle:
            while block := handle.read(_CHUNK):
                digest.update(block)
        if digest.hexdigest() != sha256:
            raise InstallError(f"checksum mismatch for {path.name}")

    @staticmethod
    def _swap(staged: Path, final: Path) -> None:
        """Move ``staged`` to ``final``, replacing any existing directory."""
        old: Path | None = None
        if final.exists():
            old = staged.parent / f"old-{uuid.uuid4().hex}"
            os.replace(final, old)
        try:
            final.parent.mkdir(parents=True, exist_ok=True)
            os.replace(staged, final)
        except OSError:
            if old is not None:
                os.replace(old, final)
            raise
        if old is not None:
            shutil.rmtree(old, ignore_errors=True)

    @staticmethod
    def _discard(staged: Path, root: Path) -> None:
        shutil.rmtree(staged, ignore_errors=True)
        LocalSeparationInstaller._tidy(root)

    @staticmethod
    def _tidy(root: Path) -> None:
        """Remove now-empty bookkeeping directories under the partial area."""
        partial = root / PARTIAL_DIR
        if not partial.is_dir():
            return
        for folder in sorted(partial.rglob("*"), key=lambda p: len(p.parts), reverse=True):
            if folder.is_dir():
                with contextlib.suppress(OSError):
                    folder.rmdir()
        with contextlib.suppress(OSError):
            partial.rmdir()


def _content_length(response: http.client.HTTPResponse) -> int | None:
    value = response.headers.get("Content-Length", "")
    return int(value) if value.isdigit() else None


def _resumes_at(response: http.client.HTTPResponse, offset: int) -> bool:
    if response.status != 206:
        return False
    header = response.headers.get("Content-Range", "")
    return header.startswith(f"bytes {offset}-")


__all__ = [
    "InstallCancelled",
    "InstallError",
    "LocalSeparationInstaller",
    "OfflineRefused",
    "probe_helper_version",
]
