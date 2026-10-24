# Task 1 — **Gate**: weights licence, conversion, release asset, manifest

> Task 1 of the stem separation plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 3 · **Shared files:** `THIRD_PARTY.md`

**This task can stop the sub-project.** Two outcomes only: the file exists as our release asset with
a recorded sha256, or the task stops and reports. There is no "point at the official URL" fallback:
the official artifact is a `.th` checkpoint and the helper loads safetensors.

**Files:**
- Create: `docs/superpowers/spikes/2026-10-24-htdemucs-weights.md`
- Modify: `THIRD_PARTY.md` (the weights row)
- Modify: `docs/superpowers/plans/2026-10-24-stem-separation/api-inventory.md` (the `demucs-core`
  section Task 0 could not write — the checkout does not exist yet)

- [ ] **Step 1: Confirm the licence permits redistribution**

Read `facebookresearch/demucs`'s `LICENSE` **and** the model's own model card (the repository's
model page / the Hugging Face card `demucs` ships for `htdemucs`). Record, verbatim:
- the licence the **code** carries;
- the licence the **weights** carry, if the card states one separately;
- any use restriction the card states (non-commercial, research-only, “for academic use”), and any
  note about the training data's terms (MUSDB18 is not permissively licensed);
- the release/commit the checkpoint comes from.

The two are often different: a MIT repository with a card that restricts the weights is a **stop**,
not a “yes”. The gate's question is only: *may we redistribute a converted copy of these weights to
our users, for the app's use?* If the answer is not an unconditional yes: write the finding and the
exact quotes in the spike file, commit it, and **stop** — report to the human. Do not invent a
fallback: the helper loads safetensors and the official artifact is a `.th`.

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

- [ ] **Step 5: Append the `demucs-core` inventory** (Task 0 could not: no checkout yet)

In `api-inventory.md`, add the `## demucs-core` section with the commit hash and the **real** names
from the checkout — `Demucs::<B>::from_bytes` (and what `B`/the device argument is), `warmup`,
`separate` / `separate_with_listener` and the listener trait's methods and event enum, the `Stem`
fields, `StemId::as_str`, `num_chunks` (signature and units), `ModelOptions`' four-stem variant,
the default backend type, the Burn version it pins, and the licence. Tasks 2, 8, 10 and 11 read only
this section for those names.

- [ ] **Step 6: Write the manifest**

```markdown
# HTDemucs v4 weights — htDemucs

**Model id:** `htdemucs` · **Revision:** `models-htdemucs-v1` · **Converted:** 2026-10-24
**Source:** facebookresearch/demucs `<release>`, `htdemucs.th` (`<url>`)
**Licence:** <the exact licence name(s) from Step 1> — redistribution: <permitted / restricted: the
exact restriction>; <one sentence quoting the card>
**Training data:** <what the card says, if anything> 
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
git add docs/superpowers/spikes/2026-10-24-htdemucs-weights.md THIRD_PARTY.md \
        docs/superpowers/plans/2026-10-24-stem-separation/api-inventory.md
git commit -m "docs(stem-separation): task 1 — htdemucs weights converted, licensed and published"
```

## Report

Say: the licence verdict, the sha256, the size, the URL (HTTP 200 verified), the demucs-rs commit,
whether the local file is at `/tmp/opencode/htdemucs.safetensors`, and the `demucs-core` commit the
inventory names. Later tasks copy these numbers, so they must be exact.
