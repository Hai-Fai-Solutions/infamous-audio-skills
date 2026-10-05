# References

Retrieved 2026-10-05. Entries marked *official* are first-party pages; the rest are third-party
summaries or blogs and may be out of date or biased. Prefer the official pages for decisions.

## Google Cloud

- [Cloud Run pricing](https://cloud.google.com/run/pricing) *(official)*
- [Cloud Run Functions pricing breakdown, nOps](https://www.nops.io/blog/cloud-run-functions-pricing/)
- [Cloud Run pricing guide, Pump](https://www.pump.co/blog/google-cloud-run-pricing/)
- [Cloud Run pricing: free tier, limits and billing, Unanswered](https://unanswered.io/guide/google-cloud-run-pricing-free-tier-limits-billing)
- [Overcoming Cloud Run's 32 MB request limit](https://dev.to/stack-labs/how-to-overcome-cloud-runs-32mb-request-limit-190j)
- [Cloud Run request limits, issue discussion](https://github.com/zhaofengli/attic/issues/122)
- [Cloud Functions quotas](https://docs.cloud.google.com/functions/quotas) *(official)*
- [Cloud Functions version comparison](https://firebase.google.com/docs/functions/version-comparison) *(official)*
- [Firebase Hosting configuration](https://firebase.google.com/docs/hosting/full-config) *(official)*
- [Firebase Hosting rewrites to Cloud Run, OneUptime](https://oneuptime.com/blog/post/2026-02-17-how-to-use-firebase-hosting-rewrites-to-route-traffic-to-cloud-run-services/view)

## AWS

- [AWS Lambda limits, middleware.io](https://middleware.io/blog/aws-lambda-limits/)
- [Lambda container images, Pulumi](https://www.pulumi.com/blog/aws-lambda-container-support/)
- [Lambda response streaming now supports 200 MB](https://aws.amazon.com/about-aws/whats-new/2025/07/aws-lambda-response-streaming-200-mb-payloads) *(official)*
- [Introducing Lambda response streaming](https://aws.amazon.com/blogs/compute/introducing-aws-lambda-response-streaming) *(official)*
- [Lambda 90-minute timeout on Managed Instances](https://shattered.io/aws-lambda-90-minute-timeout-managed-instances-2026/)
- [Fargate vs Lambda 2026](https://tech-insider.org/aws-fargate-vs-lambda-2026/)

## Azure

- [Azure Container Apps pricing](https://azure.microsoft.com/en-us/pricing/details/container-apps/) *(official)*
- [Azure Container Apps pricing: consumption vs dedicated and the idle bill](https://www.devzero.io/blog/azure-container-apps-pricing)
- [Azure Container Apps vs a €4 Hetzner box](https://bex.co/blog/2026/09/07/azure-container-apps-vs-hetzner-box)
- [Ongoing costs for a Container App environment, Microsoft Q&A](https://learn.microsoft.com/en-us/answers/questions/5560085/ongoing-costs-for-azure-container-app-environment)

## Independent hosts

- [Fly.io resource pricing](https://fly.io/docs/about/pricing/) *(official)*
- [Fly.io fee layers itemized](https://bex.co/blog/2026/09/24/fly-io-fee-layers-itemized-bill-behind-2-dollar-machine)
- [Hetzner new shared vCPU plans](https://www.hetzner.com/pressroom/new-cx-plans/) *(official)*
- [Hetzner CX23 (formerly CX22) pricing tables](https://www.cloudhim.com/cloud-costs/hetzner-cx22-pricing-2026)
- [Hetzner Cloud review, Better Stack](https://betterstack.com/community/guides/web-servers/hetzner-cloud-review/)
- [Oracle free tier changes 2026](https://terminalbytes.com/oracle-cloud-free-tier-changes-2026/)
- [Oracle Always Free ARM limits cut](https://www.cnelecar.com/blog/oracle-always-free-arm-limits-cut-2026/)
- [Is Oracle's free tier still worth it?](https://draft-publish.com/articles/is-oracle-clouds-free-tier-still-worth-it-in-2026--0c75b5b7)
- [Cloudflare Containers in 2026](https://sliplane.io/blog/cloudflare-released-containers-everything-you-need-to-know)
- [Cloudflare Containers public beta announcement](https://blog.cloudflare.com/containers-are-available-in-public-beta-for-simple-global-and-programmable/) *(official)*
- [Cloudflare Containers vs an always-on VPS](https://bex.co/blog/2026/08/06/cloudflare-containers-pricing-vs-always-on-vps)
- [Modal pricing explained](https://www.beam.cloud/blog/modal-pricing-explained)
- [Modal free tier credits](https://aicreditmart.com/ai-credits-providers/modal-free-tier-how-to-get-30-month-in-compute-credits-2026/)
- [Hugging Face pricing](https://huggingface.co/pricing) *(official)*
- [Hugging Face Spaces overview](https://huggingface.co/docs/hub/en/spaces-overview) *(official)*

## Object storage

- [Cloudflare R2 pricing 2026](https://egresscost.com/cloudflare/)
- [Cloudflare R2 vs S3 vs B2](https://tech-insider.org/cloudflare-r2-vs-s3-vs-backblaze-b2-2026/)
- [Cloudflare R2 vs S3: what egress really costs](https://www.alekseialeinikov.com/en/blog/topics/cloud/cloudflare-r2-vs-s3-egress-costs-2026)
- [Cloud storage pricing, July 2026](https://www.buildmvpfast.com/api-costs/cloud-storage)

## In this repository

- Release workflow: `.github/workflows/release.yml`
- UI entry point: `src/infamous_audio/ui/server.py`
- Upload and job routes: `src/infamous_audio/ui/app.py`
- Host and origin guard: `src/infamous_audio/ui/guard.py`
