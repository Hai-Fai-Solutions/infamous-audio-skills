"""Wiring for the web UI entry point — re-uses CLI adapter factories (no new adapters needed).

Mirrors cli/container.py: UI routes import from here, not directly from cli/container.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Annotated, Protocol

from fastapi import Depends, Request

from infamous_audio.adapters.separation.installer import LocalSeparationInstaller
from infamous_audio.adapters.separation.layout import resolve_active_helper
from infamous_audio.adapters.separation.public_key import PUBLIC_KEY
from infamous_audio.adapters.separation.subprocess_separator import (
    SubprocessStemSeparator,
    read_helper_version,
)
from infamous_audio.adapters.storage.local import LocalProjectStorage
from infamous_audio.application.jobs import JobRunner
from infamous_audio.application.ports import (
    AudioImporter,
    ProjectStorage,
    SeparationInstaller,
    StemSeparator,
)
from infamous_audio.cli.container import (
    analyze_take,
    compute_waveform,
    detect_onsets,
    drum_mapper,
    extract_region,
    render_preview,
    transcribe_bass,
    transcribe_drums,
    warp_take,
    wav_metadata_writer,
)
from infamous_audio.domain.errors import AudioWorkflowError
from infamous_audio.domain.projects import LOCAL_USER
from infamous_audio.ui.config import (
    SeparationPaths,
    ServerConfig,
    effective_separation,
    effective_separation_paths,
)
from infamous_audio.ui.job_ledger import JobLedger
from infamous_audio.ui.separation_consent import ConsentRegistry, InstallJobIds, UpdateCache
from infamous_audio.ui.settings import LocalUserSettings, SettingsStore, UserSettingsRepository


class SeparatorFactory(Protocol):
    """Builds the active separator; callers pass resolved paths to keep one request consistent."""

    def __call__(self, paths: SeparationPaths | None = None) -> StemSeparator | None: ...


class InstallerFactory(Protocol):
    """Builds the installer; callers pass resolved paths to keep one request consistent."""

    def __call__(self, paths: SeparationPaths | None = None) -> SeparationInstaller: ...


def _no_separator(paths: SeparationPaths | None = None) -> StemSeparator | None:
    return None


def _no_installer(paths: SeparationPaths | None = None) -> SeparationInstaller:
    raise AudioWorkflowError("The separator installer is not configured.")


def _make_importer() -> AudioImporter:
    from infamous_audio.adapters.audio.audio_importer import AudioFileImporter

    return AudioFileImporter()


@dataclass(frozen=True)
class UiContainer:
    """Dependency container for the web UI.

    Holds references to storage and configuration needed by routes.
    """

    config: ServerConfig
    storage: ProjectStorage
    user_settings: UserSettingsRepository
    local_storage: LocalProjectStorage | None = None
    jobs: JobRunner = field(default_factory=JobRunner)
    job_ledger: JobLedger = field(default_factory=JobLedger)
    separator_factory: SeparatorFactory = _no_separator
    installer_factory: InstallerFactory = _no_installer
    consents: ConsentRegistry = field(default_factory=ConsentRegistry)
    install_jobs: InstallJobIds = field(default_factory=InstallJobIds)
    update_cache: UpdateCache = field(default_factory=UpdateCache)
    importer: AudioImporter = field(default_factory=lambda: _make_importer())


def separation_paths(
    config: ServerConfig, user_settings: UserSettingsRepository
) -> SeparationPaths:
    """Current separation folders from stored settings plus environment overrides."""
    stored = user_settings.load(LOCAL_USER).separation
    return effective_separation_paths(config, stored)


class HelperUnusable(AudioWorkflowError):
    """The active helper exists but cannot be run (it did not report a usable version)."""


UNUSABLE_HINT = "Reinstall or activate another version in Settings → Separation."


def separator_factory_for(
    config: ServerConfig, user_settings: UserSettingsRepository
) -> SeparatorFactory:
    """A factory for the active, compatible separator helper.

    None when no helper is active or the active one speaks another protocol (both are fixed
    by installing). Raises HelperUnusable when the active helper cannot be run at all.
    """

    def make(paths: SeparationPaths | None = None) -> StemSeparator | None:
        # Resolved on each call so a change on the Settings page applies without a restart.
        paths = paths or separation_paths(config, user_settings)
        helper = resolve_active_helper(paths.separation_dir)
        if helper is None:
            return None
        try:
            version = read_helper_version(helper)
        except AudioWorkflowError as exc:
            raise HelperUnusable(f"{str(exc).rstrip('. ')}. {UNUSABLE_HINT}") from exc
        if not version.is_compatible:
            return None
        stored = user_settings.load(LOCAL_USER).separation
        device = effective_separation(config, stored).device
        return SubprocessStemSeparator(helper, paths.models_dir, device=device)

    return make


def installer_factory_for(
    config: ServerConfig, user_settings: UserSettingsRepository
) -> InstallerFactory:
    """A factory for the installer; offline mode is read from the settings on every use."""

    def offline() -> bool:
        return effective_separation(config, user_settings.load(LOCAL_USER).separation).offline

    def make(paths: SeparationPaths | None = None) -> SeparationInstaller:
        paths = paths or separation_paths(config, user_settings)
        return LocalSeparationInstaller(paths.separation_dir, paths.models_dir, PUBLIC_KEY, offline)

    return make


def local_container(config: ServerConfig) -> UiContainer:
    """Create a UiContainer with local filesystem storage.

    The storage root is determined by:
    1. If settings.json exists, use the projects_root from it
    2. Otherwise, use config.default_projects_root

    Does not create any folders.
    """
    store = SettingsStore(config.settings_path)

    # Determine storage root
    if config.settings_path.exists():
        settings = store.load()
        storage_root = settings.projects_root
    else:
        storage_root = config.default_projects_root

    # Create storage adapter
    local_storage = LocalProjectStorage(storage_root)

    # Create user settings repository
    user_settings = LocalUserSettings(store)

    return UiContainer(
        config=config,
        storage=local_storage,
        user_settings=user_settings,
        local_storage=local_storage,
        separator_factory=separator_factory_for(config, user_settings),
        installer_factory=installer_factory_for(config, user_settings),
    )


def get_container(request: Request) -> UiContainer:
    """Extract UiContainer from the request app state."""
    return request.app.state.container  # type: ignore


ContainerDep = Annotated[UiContainer, Depends(get_container)]


__all__ = [
    "analyze_take",
    "compute_waveform",
    "detect_onsets",
    "drum_mapper",
    "extract_region",
    "render_preview",
    "transcribe_bass",
    "transcribe_drums",
    "warp_take",
    "wav_metadata_writer",
    "UiContainer",
    "HelperUnusable",
    "local_container",
    "get_container",
    "ContainerDep",
]
