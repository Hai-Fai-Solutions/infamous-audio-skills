# Stem separation

Stem separation splits a stereo file or downmix into **drums, bass, vocals and other**, or
removes one instrument to give you a "minus bass" backing track. It runs on your computer.

!!! info "Your audio stays on your machine"
    **No audio, project name or project data is ever sent anywhere.** The only network traffic
    is downloading the separator and its model, and fetching the manifest that describes them
    (below). Nothing is downloaded until you click **Download**.

## What gets downloaded

The base app contains no machine-learning code. Separation needs two extra things, installed
the first time you use it, after a confirmation dialog that shows the sizes and sources:

| Part | What it is | Size (about) | Source |
|---|---|---|---|
| **Separator helper** | `infamous-audio-separate`, a separate program that bundles PyTorch and Demucs. The app runs it for each job. | about 170 MB on macOS arm64, measured with the torch version of the build spike (2.14.1); other platforms are not measured yet | GitHub release assets of this repository |
| **Model `htdemucs`** | The default 4-stem model: a small `htdemucs.yaml` plus a 84 MB `.safetensors` weights file | 84 MB | Hugging Face (`adefossez/HTDemucs`), pinned to one commit |

Every file is checked against a SHA-256 value in a **signed manifest** before it is used. The
app only trusts a manifest whose signature verifies with a public key built into the app, because
the helper is a program it will run on your machine. A file that does not match is deleted, not
installed.

!!! warning "Model licence"
    The Demucs code is MIT licensed. The author of the `htdemucs` weights has not stated a
    licence for them, so the manifest lists it as *unspecified (code: MIT)*. The consent dialog
    shows this text before you download. Check it fits your use.

## Where it is stored

Under the app data folder (`~/.infamous-audio` by default):

| Folder | Content |
|---|---|
| `separation/<version>/` | One folder per installed helper version. A file named `active` selects the one in use. |
| `models/<id>/<revision>/` | The model files, e.g. `models/htdemucs/<commit>/htdemucs.yaml` |

The helper reads weights only from the `models/` folder; it never downloads anything itself.

## Using it

1. Open a file in a project and choose **Separate** (all four stems) or **Remove** (one
   instrument).
2. The first time, confirm the download. Later runs start straight away.
3. Separation is a background job with progress and a Cancel button. It takes minutes: on a
   CPU expect roughly 2 to 4 times the length of the audio (a 4 minute song takes about 8 to
   16 minutes; one 10 second test clip took 12 to 22 seconds).
4. Results are written to the project: stems to `stems/` and removal tracks to `mixdowns/`,
   named `<source>__<model>__<kind>.wav` (removal: `<source>__<model>__no_<kind>.wav`). A
   `<output>.separation.json` file next to each result records the helper version and model
   revision that produced it. Your original file is never modified.

The helper has a start-up cost of several seconds each time it launches, because it unpacks
itself; this is normal.

## Choosing the device

Settings, Separation has a **Device** choice: *auto* (the default: Apple's GPU, `mps`, when
the helper finds it, otherwise the CPU), *cpu*, or *mps*. The helper ships a CPU build of
PyTorch, so CUDA is not offered. Pick *cpu* if *mps* gives errors on your Mac.

## Models

Only the models published in the signed manifest can be selected; the first release publishes
`htdemucs`. The higher-quality `htdemucs_ft` is a planned follow-up and is not available yet.

## Offline use

Once the helper and model are installed, separation needs no network at all. To prevent any
network access, turn on the **offline switch** in Settings, Separation: update checks and
downloads then refuse to run, while separation of local files keeps working.

To install on a machine that is never online, copy the `separation/` and `models/` folders
from an installed machine into the same place in the app data folder, then make sure the
`separation/active` file names the version you copied.

## Updating

Updates are never automatic and never run while a job is running.

- Use **Check for updates** in Settings, Separation, or let a check happen when a separation
  starts. A check at app launch exists but is off by default.
- A banner tells you when a newer helper or model is available ("Separator 1.2 available, you
  have 1.1"). **Update** downloads and verifies the new files first and only then switches
  the active version.
- The app only accepts a helper that speaks the same **protocol number** as itself. If the
  app and the helper are out of step, the message says which of the two to update and the
  separation action is disabled until you do.
- **Rolling back:** under Advanced, pick an older installed helper version.

## Removing old versions

The app keeps the active helper plus one previous version and **never deletes anything on its
own**. To free space, remove old versions from Settings, Separation; the dialog shows how much
space each removal frees. You can also delete a `separation/<version>/` or
`models/<id>/<revision>/` folder by hand. Helper versions have an active one, so do not
remove the version named in `separation/active`; models have no active state, and a removed
model is simply offered for download again the next time it is needed.

## Mirrors and the manifest URL

What is installed is described by `separation-manifest.json`, with its signature next to it as
`separation-manifest.json.sig`. The default location is the stable release asset

```
https://github.com/Hai-Fai-Solutions/infamous-audio-skills/releases/download/separator-latest/separation-manifest.json
```

To use a mirror (a company network, say), copy the manifest, the signature and the files it
lists to your server and set the **manifest URL** in Settings, Separation. A mirror must serve
the **original, unmodified** manifest and signature: the signature is checked with the app's
built-in key, so a mirror cannot change what is installed, only where it comes from. URLs must
be `https`, except `http` to `localhost` for testing.

## What is contacted

| When | Host | Why |
|---|---|---|
| You click Check or Download, or a separation starts and checks for updates | the manifest URL (GitHub by default) | fetch the manifest and signature |
| You confirm a download | GitHub release assets, and Hugging Face for model weights (or your mirror) | download the helper and model |

Nothing else. No usage data, no audio, no project names.

Maintainers: see [Releasing the separator](separation-release.md).
