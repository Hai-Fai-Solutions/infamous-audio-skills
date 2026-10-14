# Recommendation

This is a proposal, not a decision.

## Path A: Cloud Run plus object storage (preferred)

- One container image containing the FastAPI app, `rubberband-cli` and `ffmpeg`.
- Cloud Run service with 2 vCPU, 4 GiB and minimum instances 0.
- A GCS bucket for stems and outputs; browsers upload and download via signed URLs.
- Login in front of it: Cloud Run IAP, or Firebase Auth if Firebase Hosting is added.
- Expected cost: about $0–3/month for light use.

## Path B: small VPS (least code change)

- Docker plus Caddy (automatic HTTPS) plus basic auth, on a Hetzner CX23 or an Oracle free
  instance.
- Keeps the local-disk project store, so no storage abstraction is needed initially.
- Costs about €6–8/month and is capped by the 40 GB disk unless a volume is added.

## Path C: do not host it

Ship the desktop binary, and make it double-clickable on macOS: a windowed `--onedir` `.app`
bundle, `.dmg` packaging, and signing plus notarization (needs a paid Apple Developer account).
Zero running cost, no upload limits, no auth, no storage bill. See the earlier notes on
Gatekeeper and executable permissions in the release workflow.

## Code work common to every hosted path

1. **Authentication and per-user namespacing** of projects and settings.
2. **A storage port** with a local-filesystem adapter (desktop) and an object-store adapter
   (hosted), following the existing ports-and-adapters layout in `application/ports.py`.
3. **Signed-URL upload and download** so large stems bypass the request-size limits.
4. **Disable desktop-only routes** when running hosted: pick-folder, open-folder and
   export-to-path.
5. **A Dockerfile** with `rubberband-cli`, and a documented way to set
   `INFAMOUS_AUDIO_ALLOWED_HOSTS`.
6. **Background jobs** for analysis and stretching if the platform's request timeout is short.

## Open questions

- Who are the users: just you and a few bandmates, or the public? This decides whether auth can be
  a single shared login or needs real accounts.
- How long do analysis and stretching take for a real 16-stem project? Benchmark before sizing.
- Is egress of finished stems significant? If so, R2 deserves a closer look.
