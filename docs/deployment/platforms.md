# Platform comparison

Pricing is as reported on 2026-10-05, mostly by third-party summaries. Verify against the official
pages in [References](references.md).

| Option | Fit | Light-use cost | Main catch |
|---|---|---|---|
| **Cloud Run** (optionally behind Firebase Hosting) | Best | Free tier, then $0.000018/vCPU-s and $0.000002/GiB-s | 32 MB request limit (HTTP/1); local disk is in-memory |
| **Cloud Functions 2nd gen** | Poor | Same engine as Cloud Run | No advantage over Cloud Run; needs restructuring |
| **AWS Lambda** (container image) | Poor | 1M free requests, then $0.20 per 1M | 15 min cap, 6 MB sync payload, 10 GB `/tmp` |
| **Azure Container Apps** | OK | Same free grant as Cloud Run | Active vCPU about 33% dearer; storage via Azure Files or Blob |
| **Hetzner VPS** | Easiest lift-and-shift | about €6–8/month | Self-managed; 40 GB disk; no scale to zero |
| **Oracle Always Free (ARM)** | Cheapest | $0 | Allocation reportedly cut to 2 OCPU / 12 GB; signups often rejected; ARM image needed |
| **Fly.io** | OK | about $2/month plus $0.15/GB volumes | No free tier |
| **Modal** | Batch jobs only | $30/month free credits | Requires rewriting into Modal functions |
| **Cloudflare Containers** | OK for sporadic use | Small free allowance | Reported 5–10x an always-on VPS for long-running services |
| **Hugging Face Spaces** | Poor | Docker Spaces need PRO ($9/month) | Free disk is not persistent |

## Google: Cloud Run, Cloud Functions, Firebase

- **Cloud Run** runs a container and scales to zero. The existing FastAPI app runs unchanged
  inside it.
    - Free tier (request-based billing): 2M requests, 180,000 vCPU-seconds and 360,000
      GiB-seconds per month.
    - Beyond that: $0.000018 per vCPU-second, $0.000002 per GiB-second and $0.40 per million
      requests.
    - The container filesystem is **in-memory**, so a 1 GB project counts against memory. Mount a
      Cloud Storage volume or use signed URLs.
- **Cloud Functions 2nd gen** is built on Cloud Run. HTTP functions allow up to 60 minutes, event
  functions up to 9 minutes. Choosing it over Cloud Run buys nothing here.
- **Firebase Hosting** can rewrite paths such as `/api/**` to a Cloud Run service, giving one
  domain. It is only worthwhile if you want Firebase Auth or static assets on the CDN.

!!! warning "Unverified"
    Firebase Hosting rewrites to Cloud Run are believed to have their own request timeout
    (about 60 seconds). This was not confirmed in the research; check the
    [Hosting configuration docs](references.md#google-cloud) before relying on it for long jobs.

## AWS

- **Lambda** supports container images up to 10 GB, 10 GB of `/tmp` and 10 GB of memory, which is
  enough for librosa and scipy. The blockers are the **15-minute cap** (a newer 90-minute limit
  applies only to Lambda Managed Instances, async) and the **6 MB** synchronous payload.
- **Response streaming** raises the response limit to 200 MB via Function URLs, but not through
  API Gateway's `LAMBDA_PROXY` integration, and `HTTP_PROXY` caps at 10 MB.
- Realistic AWS paths are App Runner or Fargate (not scale-to-zero in the same way) or a Lambda
  web adapter with S3 signed uploads. Both are more work than Cloud Run.

## Azure

- **Container Apps (Consumption)** is the closest analogue to Cloud Run. Free grant: 180,000
  vCPU-seconds, 360,000 GiB-seconds and 2M requests per subscription per month. Active rates (East
  US): $0.000024/vCPU-s and $0.000003/GiB-s, with a cheaper idle rate. With minimum replicas at
  zero and no traffic, compute costs nothing.
- Storage means Azure Files or Blob Storage. There is no pricing advantage over Google.

## Independents

- **Hetzner Cloud**: CX23 (formerly CX22) has 2 shared vCPUs, 4 GB RAM, 40 GB NVMe and 20 TB
  traffic. Reported at €5.99–7.99/month; sources disagree. A fixed VPS keeps the local-disk model,
  so it needs the least code change.
- **Oracle Always Free**: free for the life of the account if you stay inside limits, but
  reported cut to 2 OCPU / 12 GB in 2026, and ARM requires an `aarch64` image (librosa and scipy
  have wheels, `rubberband-cli` and `ffmpeg` are in Debian's ARM repo).
- **Fly.io**: Machines billed per second while running; auto-stop is supported. Stopped machines
  still bill rootfs at $0.15/GB-month, and volumes bill whether attached or not.
- **Modal**: per-second billing with scale-to-zero, $30/month free credits, volumes $0.09/GiB-month
  with 1 TiB free. Best for offloading the analysis and stretching jobs rather than hosting the UI.
- **Cloudflare Containers**: GA since 2026-04-13, billed per 10 ms, scale-to-zero. Memory and disk
  bill while awake and CPU bills on active use.
- **Hugging Face Spaces**: CPU Basic is 2 vCPU / 16 GB, but Docker Spaces need a paid plan and the
  free disk is not persistent.
