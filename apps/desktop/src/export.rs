//! The offline exporter: its own engine, built on the job's thread.
//!
//! An export runs on a worker thread and must not touch the live engine: CLAP wants every
//! plugin instance to live and die on the thread that created it. The exporter therefore
//! builds its own [`OfflineEngine`] inside the job, with its own resolver and its own
//! source cache over the job's `cache/` folder.

use std::sync::Arc;

use infamous_adapter_audio_files::{FileSourceCache, WavFileFactory};
use infamous_adapter_engine::{ClapEffectResolver, EffectRegistry, OfflineEngine};
use infamous_application::{
    CancelToken, ExportJob, MixExporter, PluginLocator, RenderError, RenderMix, RenderMixRequest,
    RenderOutcome, RenderPhase, SourceOpener,
};

/// Renders an [`ExportJob`] to a WAV file without touching the live engine.
pub struct OfflineMixExporter {
    locator: Arc<dyn PluginLocator>,
}

impl OfflineMixExporter {
    /// An exporter finding plugins through `locator`; prepared audio comes from each job's `cache_dir`.
    pub fn new(locator: Arc<dyn PluginLocator>) -> Self {
        Self { locator }
    }
}

impl MixExporter for OfflineMixExporter {
    fn export(
        &self,
        job: &ExportJob,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<RenderOutcome, RenderError> {
        let mut registry = EffectRegistry::with_builtin();
        registry.register_resolver(
            "clap:",
            Arc::new(ClapEffectResolver::new(Arc::clone(&self.locator))),
        );
        let opener: Arc<dyn SourceOpener> = Arc::new(FileSourceCache::new(&job.cache_dir));
        let engine = OfflineEngine::new(registry, opener);
        let request = RenderMixRequest {
            spec: &job.spec,
            start: job.start,
            end: job.end,
            path: &job.path,
            format: job.format,
            mode: job.mode,
            target_lufs: job.target_lufs,
            ceiling_db: job.ceiling_db,
            block_frames: job.block_frames,
            loop_region: job.loop_region,
        };
        let total = (job.end.0.saturating_sub(job.start.0)).max(1) as f32;
        RenderMix::new(&engine, &WavFileFactory).run(&request, cancel, &mut |phase, done| {
            let base = if phase == RenderPhase::Measure {
                0.0
            } else {
                0.5
            };
            progress(base + 0.5 * (done.0 as f32 / total).min(1.0));
        })
    }
}
