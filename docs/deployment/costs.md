# Cost model

!!! warning "Estimates, not measurements"
    Inputs are assumptions chosen to be plausible for a band recording. Replace them with measured
    numbers once the analysis and stretching jobs have been benchmarked.

## Assumptions

| Input | Value |
|---|---|
| Stem size | about 86 MB (5 min, stereo, 24-bit, 48 kHz) |
| Stems per project | 8–24, so about 1 GB per project on average |
| Projects stored | 100, so about 100 GB |
| Compute per session | 10 minutes at 2 vCPU and 4 GiB |

## Compute (Cloud Run, request-based billing)

```
10 min × 60 s × (2 vCPU × $0.000018 + 4 GiB × $0.000002) = 600 × $0.000044 ≈ $0.026
```

The free tier gives 180,000 vCPU-seconds per month, which is 90,000 seconds at 2 vCPU, or about
**25 hours of compute**, roughly 150 sessions of this size. Light use is free.

## Storage at rest (100 GB)

| Provider | Rate | 100 GB / month |
|---|---|---|
| Cloudflare R2 | $0.015/GB-month | about $1.50 |
| Google Cloud Storage | about $0.02/GB-month | about $2.00 |
| AWS S3 Standard | $0.023/GB-month | about $2.30 |
| Fly volume | $0.15/GB-month | about $15 |
| Modal volume | $0.09/GiB-month, 1 TiB free | $0 within the free allowance |

## Egress is the hidden cost

Users download stretched stems and MIDI. Internet egress is roughly **$0.12/GB on GCS**,
**$0.09/GB on S3** and **$0 on R2**. A user downloading a 1 GB project costs about $0.12 on GCS and
nothing on R2. If downloads dominate, R2 wins; the trade-off is cross-cloud traffic between a Cloud
Run service and R2.

## Rough monthly totals (light use, single digit users)

| Setup | Estimate |
|---|---|
| Cloud Run + GCS | $0–3 |
| Cloud Run + R2 | $0–2 |
| Hetzner VPS | €6–8 flat |
| Oracle Always Free | $0 (if you can get an instance) |
| Fly.io | about $2 plus volume |
| Desktop app, user's own machine | $0 |
