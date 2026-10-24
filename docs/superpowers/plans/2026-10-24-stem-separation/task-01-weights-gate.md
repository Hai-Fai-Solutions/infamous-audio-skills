# Task 1 — **Gate**: weights licence, conversion, release asset, manifest

> Task 1 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 3, 4, 5 · **Shared files:** `THIRD_PARTY.md`

**This task can stop the sub-project.** Two outcomes only: the file exists as our release asset with
a recorded sha256, or the task stops and reports. There is no "point at the official URL" fallback:
the official artifact is a `.th` checkpoint and the helper loads safetensors.

**Files:**
- Create: `docs/superpowers/spikes/2026-10-24-htdemucs-weights.md`
- Modify: `THIRD_PARTY.md` (the weights row)

- [ ] **Step 1: Confirm the licence permits redistribution**

Read `facebookresearch/demucs`'s `LICENSE` (and `README.md`'s model section) at the pinned release
the checkpoint comes from. Record the exact licence, the commit/release, and the sentence that
covers **weights** (not just code). If the weights are not redistributable: write the finding in the
spike file, commit it, and **stop** — report to the human.

- [ ] **Step 2: Build the converter**

```bash
git clone https://github.com/nikhilunni/demucs-rs /tmp/opencode/demucs-rs
cd /tmp/opencode/demucs-rs && git log --oneline -1   # record this hash: Task 6 pins it
ls bench/
python3 -m venv /tmp/opencode/demucs-venv
/tmp/opencode/demucs-venv/bin/pip install torch safetensors   # the bench script's imports
/tmp/opencode/demucs-venv/bin/python bench/dump_checkpoints.py --help
```

Record the script's real flags in the manifest (the plan does not guess them).

- [ ] **Step 3: Convert the official `htdemucs` checkpoint**

Download the checkpoint from the URL in demucs's own `htdemucs` definition (the `.th` file that
`demucs.pretrained.get_model("htdemucs")` resolves to — read `demucs/remote/htdemucs.py` in a
checkout of `facebookresearch/demucs` at the same release). Run the dumper to produce
`/tmp/opencode/htdemucs.safetensors`. Record the exact command lines.

```bash
sha256sum /tmp/opencode/htdemucs.safetensors
stat -c '%s' /tmp/opencode/htdemucs.safetensors
```

Expected: one safetensors file, ≈84 MB (84 000 000 ± 10 %). If the dumper needs a different model
name or emits several files, stop and report.

- [ ] **Step 4: Publish the asset**

```bash
gh release create models-htdemucs-v1 /tmp/opencode/htdemucs.safetensors \
  --repo Hai-Fai-Solutions/infamous-audio-skills \
  --title "HTDemucs v4 weights (htdemucs)" \
  --notes "Converted from the official facebookresearch/demucs htdemucs checkpoint. Licence: <the Step 1 verdict>. sha256: <hash>."
curl -sIL https://github.com/Hai-Fai-Solutions/infamous-audio-skills/releases/download/models-htdemucs-v1/htdemucs.safetensors | head -5
```

Expected: `HTTP/2 200` and `content-length: <size>`. If the release cannot be published (no `gh`
auth, no permission), **stop** and report — Task 6 cannot pin a URL that does not resolve.

- [ ] **Step 5: Write the manifest**

```markdown
# HTDemucs v4 weights — htDemucs

**Model id:** `htdemucs` · **Revision:** `models-htdemucs-v1` · **Converted:** 2026-10-24
**Source:** facebookresearch/demucs `<release>`, `htdemucs.th` (`<url>`)
**Licence:** <verdict from Step 1> — redistribution permitted: yes
**Conversion:** demucs-rs `<commit>`, `bench/dump_checkpoints.py <flags>`
**File:** `htdemucs.safetensors`, <size> bytes
**sha256:** `<hash>`
**URL:** https://github.com/Hai-Fai-Solutions/infamous-audio-skills/releases/download/models-htdemucs-v1/htdemucs.safetensors
**Local copy for tests:** `/tmp/opencode/htdemucs.safetensors` (`INFAMOUS_SEPARATION_WEIGHTS`)
```

Add the `THIRD_PARTY.md` row: model name, licence, source, "converted by us, hosted as a release
asset", and the sha256.

- [ ] **Step 6: Commit**

```bash
git add docs/superpowers/spikes/2026-10-24-htdemucs-weights.md THIRD_PARTY.md
git commit -m "docs(stem-separation): task 1 — htdemucs weights converted, licensed and published"
```

## Report

Say: the licence verdict, the sha256, the size, the URL (HTTP 200 verified), the demucs-rs commit,
and whether the local file is at `/tmp/opencode/htdemucs.safetensors`. Later tasks copy these
numbers, so they must be exact.
