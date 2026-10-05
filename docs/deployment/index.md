# Web UI deployment

Research into hosting the FastAPI + HTMX web UI (`infamous-audio-ui`) somewhere other than a
user's own machine. Written 2026-10-05.

!!! summary "Bottom line"
    - **Best fit:** Cloud Run (a scale-to-zero container) plus object storage. About **$0–3/month**
      for light use. See [Recommendation](recommendation.md).
    - **Least code change:** a small VPS (Hetzner, about €6–8/month) running Docker and a reverse
      proxy.
    - **Plain functions** (AWS Lambda, Cloud Functions) are a poor fit: request-size limits,
      runtime caps and the shell-out to `rubberband`. See [Platform comparison](platforms.md).
    - **Cheapest of all** is not hosting it: ship the desktop binary or a macOS `.app`.
    - Any hosted option needs the same code work first: auth, per-user storage and direct-to-bucket
      uploads. See [Constraints](constraints.md).

## Pages

1. [Constraints](constraints.md): what the app assumes today that a hosted version breaks.
2. [Platform comparison](platforms.md): Google, AWS, Azure and the independents side by side.
3. [Cost model](costs.md): worked numbers for compute and storage.
4. [Recommendation](recommendation.md): the proposed path and the code changes it needs.
5. [References](references.md): every source, grouped by platform.

## How this was researched

Pricing and limits were gathered by web search on 2026-10-05, then read against the actual code
under `src/infamous_audio/ui/`. Compute and storage sizes in the cost model are **estimates, not
measurements**. Many sources are third-party blogs rather than official pricing pages.
