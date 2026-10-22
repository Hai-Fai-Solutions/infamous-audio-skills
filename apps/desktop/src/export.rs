//! The offline exporter: its own engine, built on the job's thread.
//!
//! An export runs on a worker thread and must not touch the live engine: CLAP wants every
//! plugin instance to live and die on the thread that created it. The exporter therefore
//! builds its own [`OfflineEngine`] inside the job, with its own resolver and its own
//! source cache over the job's `cache/` folder.

use std::path::Path;
use std::sync::Arc;

use infamous_adapter_audio_files::{FileSourceCache, WavFileFactory};
use infamous_adapter_engine::{ClapEffectResolver, EffectRegistry, OfflineEngine};
use infamous_application::{
    CancelToken, ExportJob, MixExporter, PluginLocator, PortError, RenderError, RenderMix,
    RenderMixRequest, RenderOutcome, RenderPhase, SourceOpener,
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

impl OfflineMixExporter {
    /// Claims the final file's name exclusively.
    ///
    /// `ProjectRepository::export_path` only holds a name free at hand-out time: a file
    /// can appear at the path before the render publishes its result, and the publish
    /// rename would silently clobber it. Claiming the name with `create_new` makes that
    /// race fail the export naming the path instead (round-2 review note).
    fn claim(path: &Path) -> Result<(), RenderError> {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map(|_claim| ())
            .map_err(|error| {
                RenderError::Port(PortError(format!(
                    "cannot claim the export file {}: {error}",
                    path.display()
                )))
            })
    }

    /// Releases a claim after a failed or cancelled render: the empty file at the name
    /// is ours, and a partial export must not be left behind.
    fn release(path: &Path) {
        if let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(path = %path.display(), %error, "could not release an export file");
        }
    }

    fn render(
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

impl MixExporter for OfflineMixExporter {
    fn export(
        &self,
        job: &ExportJob,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(f32),
    ) -> Result<RenderOutcome, RenderError> {
        if job.create_exclusive {
            Self::claim(&job.path)?;
        }
        let outcome = self.render(job, cancel, progress);
        if outcome.is_err() && job.create_exclusive {
            // The claim was this job's own: a failed or cancelled render leaves nothing
            // at the name.
            Self::release(&job.path);
        }
        outcome
    }

    fn discard(&self, path: &Path) {
        if let Err(error) = std::fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(path = %path.display(), %error, "could not remove a partial export");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{
        CancelToken, ExportJob, LocateError, OutputFormat, PluginLocation, PluginLocator,
    };
    use infamous_domain::{GraphSpec, PluginId};
    use infamous_dsp::FinalizeMode;
    use infamous_units::{FrameCount, SampleRate};
    use std::fs;

    /// A catalog with no plugins: the test graphs hold no effects to resolve.
    struct NoPlugins;

    impl PluginLocator for NoPlugins {
        fn locate(&self, id: &PluginId) -> Result<PluginLocation, LocateError> {
            Err(LocateError::NotInstalled(id.clone()))
        }
    }

    /// A job over an empty graph (no stems): the render is pure silence and touches no
    /// cache file.
    fn job(path: &Path, cache_dir: &Path, exclusive: bool) -> ExportJob {
        ExportJob {
            spec: GraphSpec::new(SampleRate(48_000)),
            cache_dir: cache_dir.to_path_buf(),
            start: FrameCount(0),
            end: FrameCount(64),
            path: path.to_path_buf(),
            format: OutputFormat::Float32,
            mode: FinalizeMode::Unity,
            target_lufs: -14.0,
            ceiling_db: -1.0,
            block_frames: 64,
            loop_region: None,
            create_exclusive: exclusive,
        }
    }

    fn exporter() -> OfflineMixExporter {
        OfflineMixExporter::new(Arc::new(NoPlugins))
    }

    /// A region export must never overwrite: `export_path` only holds the name free at
    /// hand-out time, so a file that appeared at the path since (another export, a copy
    /// from elsewhere) fails the export naming the path instead of being clobbered by
    /// the publish rename (round-2 review note).
    #[test]
    fn a_file_that_appeared_at_an_exclusive_export_path_is_not_clobbered() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("region.wav");
        fs::write(&path, b"another export got here first").unwrap();
        let result = exporter().export(
            &job(&path, dir.path(), true),
            &CancelToken::new(),
            &mut |_| {},
        );
        assert!(result.is_err(), "a taken name fails the export");
        assert_eq!(
            fs::read(&path).unwrap(),
            b"another export got here first",
            "the file that took the name is left alone"
        );
    }

    /// The ordinary mix export still overwrites the path the user chose.
    #[test]
    fn a_mix_export_still_overwrites_the_chosen_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mix.wav");
        fs::write(&path, b"old mix").unwrap();
        exporter()
            .export(
                &job(&path, dir.path(), false),
                &CancelToken::new(),
                &mut |_| {},
            )
            .unwrap();
        assert!(
            hound::WavReader::open(&path).is_ok(),
            "the old file is replaced"
        );
    }

    /// A successful exclusive export claims the path and leaves no other file behind.
    #[test]
    fn an_exclusive_export_writes_only_the_file_it_claimed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("region.wav");
        exporter()
            .export(
                &job(&path, dir.path(), true),
                &CancelToken::new(),
                &mut |_| {},
            )
            .unwrap();
        assert!(hound::WavReader::open(&path).is_ok());
        let names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "no .part file is left behind");
    }

    /// A cancelled export removes its claim: no partial file is left at the name.
    #[test]
    fn a_cancelled_exclusive_export_leaves_nothing_behind() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("region.wav");
        let cancel = CancelToken::new();
        cancel.cancel();
        let result = exporter().export(&job(&path, dir.path(), true), &cancel, &mut |_| {});
        assert!(result.is_err());
        assert_eq!(
            fs::read_dir(dir.path()).unwrap().count(),
            0,
            "the claimed name is released again"
        );
    }

    /// `discard` removes a file of its own after a later file of the same job failed.
    #[test]
    fn discard_removes_the_file_it_is_given() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("stem.wav");
        fs::write(&path, b"written by an earlier file of the job").unwrap();
        exporter().discard(&path);
        assert!(!path.exists());
    }
}
