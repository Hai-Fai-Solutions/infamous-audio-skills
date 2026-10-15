//! Offline render through the same core, without a device.

use std::sync::Arc;

use infamous_application::{
    CancelToken, OfflineRenderer, PortError, RenderRequest, RenderSink, SourceOpener,
};
use infamous_units::FrameCount;

use crate::compile::{CompileContext, build_master, build_voices};
use crate::core::RealtimeCore;
use crate::input::DirectInput;
use crate::registry::{CompileError, EffectRegistry};

const MAX_BLOCK: usize = 4_096;
const RAMP_FRAMES: u32 = 240;

/// Renders graphs offline; the safety limiter is not part of an export.
pub struct OfflineEngine {
    registry: EffectRegistry,
    opener: Arc<dyn SourceOpener>,
}

impl OfflineEngine {
    /// An engine resolving effects through `registry` and sources through `opener`.
    pub fn new(registry: EffectRegistry, opener: Arc<dyn SourceOpener>) -> Self {
        Self { registry, opener }
    }
}

impl OfflineRenderer for OfflineEngine {
    fn render(
        &self,
        request: &RenderRequest<'_>,
        sink: &mut dyn RenderSink,
        cancel: &CancelToken,
        progress: &mut dyn FnMut(FrameCount),
    ) -> Result<FrameCount, PortError> {
        let spec = request.spec;
        let ctx = CompileContext {
            registry: &self.registry,
            max_block: MAX_BLOCK,
            ramp_frames: RAMP_FRAMES,
        };
        let opener = &self.opener;
        let voices = build_voices(spec, &ctx, &mut |stem| {
            let reader = opener
                .open(&stem.source)
                .map_err(|e| CompileError::Source {
                    stem: stem.id,
                    message: e.0,
                })?;
            let info = reader.info();
            if info.channels != stem.channels {
                return Err(CompileError::Source {
                    stem: stem.id,
                    message: format!(
                        "source has {:?}, the stem says {:?}",
                        info.channels, stem.channels
                    ),
                });
            }
            Ok(Box::new(DirectInput::new(reader)))
        })
        .map_err(|e| PortError(e.to_string()))?;
        let master = build_master(spec, &ctx, false).map_err(|e| PortError(e.to_string()))?;
        let mut core = RealtimeCore::new(voices, master, MAX_BLOCK);
        for voice in &mut core.voices {
            voice.restart(request.start.0, None);
        }

        let latency = u64::from(core.latency());
        let total = request.end.0.saturating_sub(request.start.0);
        let block = (request.block_frames as usize).clamp(1, MAX_BLOCK);
        let mut out = vec![0.0_f32; block * 2];
        let mut to_drop = latency;
        let mut remaining = total + latency;
        let mut written = 0_u64;
        while remaining > 0 {
            if cancel.is_cancelled() {
                return Err(PortError("render cancelled".into()));
            }
            let frames = (remaining as usize).min(block);
            core.process_block(&mut out, frames);
            remaining -= frames as u64;
            let skip = (to_drop as usize).min(frames);
            to_drop -= skip as u64;
            if skip < frames {
                sink.write(&out[skip * 2..frames * 2])?;
                written += (frames - skip) as u64;
                progress(FrameCount(written));
            }
        }
        Ok(FrameCount(written))
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::*;
    use infamous_domain::{Channels, EffectKind, EffectSlot, SlotId};
    use infamous_units::Db;
    use std::collections::BTreeMap;

    fn lowpass_slot(id: u32) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind("lowpass".into()),
            bypassed: false,
            params: BTreeMap::from([("hz".to_owned(), 2_000.0), ("q".to_owned(), 0.7)]),
        }
    }

    fn gain_slot(id: u32, db: f32) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind("gain".into()),
            bypassed: false,
            params: BTreeMap::from([("db".to_owned(), db)]),
        }
    }

    #[test]
    fn a_centred_mono_stem_renders_to_both_channels_unchanged() {
        let x = sine(440.0, 0.5, 4_800);
        let spec = graph(vec![stem(1, "a", Channels::Mono, 4_800)]);
        let out = render_all(&spec, opener(vec![("a", Channels::Mono, x.clone())]), 256);
        assert_eq!(out.len(), 2 * 4_800);
        for (n, v) in x.iter().enumerate() {
            assert_eq!(out[2 * n], *v);
            assert_eq!(out[2 * n + 1], *v);
        }
    }

    #[test]
    fn mono_pan_uses_the_equal_power_law_with_compensation() {
        let x = vec![0.5_f32; 1_000];
        let mut s = stem(1, "a", Channels::Mono, 1_000);
        s.mix.pan = -1.0;
        let out = render_all(&graph(vec![s]), opener(vec![("a", Channels::Mono, x)]), 256);
        // pan -1: left gain cos(0)*sqrt2, right gain sin(0)*sqrt2.
        assert!((out[2_000 - 2] - 0.5 * std::f32::consts::SQRT_2).abs() < 1e-6);
        assert!(out[2_000 - 1].abs() < 1e-6);
    }

    #[test]
    fn stereo_balance_passes_the_centre_through_bit_exactly() {
        let l = sine(300.0, 0.4, 2_000);
        let r = sine(500.0, 0.3, 2_000);
        let inter: Vec<f32> = l.iter().zip(&r).flat_map(|(a, b)| [*a, *b]).collect();
        let spec = graph(vec![stem(1, "a", Channels::Stereo, 2_000)]);
        let out = render_all(
            &spec,
            opener(vec![("a", Channels::Stereo, inter.clone())]),
            128,
        );
        assert_eq!(out, inter);
    }

    #[test]
    fn trim_fader_and_polarity_apply_in_order() {
        let x = vec![0.8_f32; 500];
        let mut s = stem(1, "a", Channels::Mono, 500);
        s.mix.trim = Db(-6.0206);
        s.mix.fader = Db(-6.0206);
        s.mix.polarity_inverted = true;
        let out = render_all(&graph(vec![s]), opener(vec![("a", Channels::Mono, x)]), 256);
        assert!((out[2 * 499] + 0.2).abs() < 1e-3);
    }

    #[test]
    fn solo_overrides_mute_and_silences_the_others() {
        let a = vec![0.25_f32; 100];
        let b = vec![0.5_f32; 100];
        let mut sa = stem(1, "a", Channels::Mono, 100);
        sa.mix.mute = true;
        sa.mix.solo = true;
        let sb = stem(2, "b", Channels::Mono, 100);
        let spec = graph(vec![sa, sb]);
        let out = render_all(
            &spec,
            opener(vec![("a", Channels::Mono, a), ("b", Channels::Mono, b)]),
            64,
        );
        assert!((out[2 * 99] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn input_slots_and_inserts_run_in_order() {
        let x = vec![1.0_f32; 4_800];
        let mut s = stem(1, "a", Channels::Mono, 4_800);
        s.input_slots = vec![gain_slot(1, -6.0206)];
        s.insert_slots = vec![gain_slot(2, -6.0206)];
        let out = render_all(&graph(vec![s]), opener(vec![("a", Channels::Mono, x)]), 256);
        assert!((out[2 * 4_799] - 0.25).abs() < 1e-3);
    }

    #[test]
    fn a_stem_that_ends_early_plays_silence_afterwards() {
        let short = vec![0.5_f32; 100];
        let long = vec![0.25_f32; 400];
        let spec = graph(vec![
            stem(1, "s", Channels::Mono, 100),
            stem(2, "l", Channels::Mono, 400),
        ]);
        let out = render_all(
            &spec,
            opener(vec![
                ("s", Channels::Mono, short),
                ("l", Channels::Mono, long),
            ]),
            64,
        );
        assert_eq!(out.len(), 2 * 400);
        assert!((out[2 * 50] - 0.75).abs() < 1e-6);
        assert!((out[2 * 300] - 0.25).abs() < 1e-6);
    }

    #[test]
    fn output_is_identical_for_any_block_size() {
        let a = sine(220.0, 0.4, 20_000);
        let b = sine(330.0, 0.3, 20_000);
        let mut sa = stem(1, "a", Channels::Mono, 20_000);
        sa.mix.pan = -0.6;
        sa.input_slots = vec![gain_slot(1, -3.0)];
        sa.insert_slots = vec![lowpass_slot(2)];
        let mut sb = stem(2, "b", Channels::Mono, 20_000);
        sb.mix.pan = 0.35;
        let mut spec = graph(vec![sa, sb]);
        spec.master.slots = vec![lowpass_slot(3)];
        let render = |block: u32| {
            render_all(
                &spec,
                opener(vec![
                    ("a", Channels::Mono, a.clone()),
                    ("b", Channels::Mono, b.clone()),
                ]),
                block,
            )
        };
        let reference = render(64);
        for block in [128, 256, 1_000, 4_096] {
            assert_eq!(reference, render(block), "block size {block}");
        }
    }

    #[test]
    fn silent_sources_render_exact_zeros() {
        let spec = graph(vec![stem(1, "a", Channels::Stereo, 3_000)]);
        let out = render_all(
            &spec,
            opener(vec![("a", Channels::Stereo, vec![0.0; 6_000])]),
            256,
        );
        assert!(out.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn unknown_effects_and_mismatched_sources_are_compile_errors() {
        use crate::{EffectRegistry, OfflineEngine};
        use infamous_application::{CancelToken, OfflineRenderer, RenderRequest, RenderSink};
        use infamous_units::FrameCount;
        use std::sync::Arc;

        struct Null;
        impl RenderSink for Null {
            fn write(&mut self, _: &[f32]) -> Result<(), infamous_application::PortError> {
                Ok(())
            }
        }
        let mut s = stem(1, "a", Channels::Mono, 100);
        s.insert_slots = vec![EffectSlot {
            id: SlotId(1),
            kind: EffectKind("nope".into()),
            bypassed: false,
            params: BTreeMap::new(),
        }];
        let spec = graph(vec![s]);
        let engine = OfflineEngine::new(
            EffectRegistry::with_builtin(),
            Arc::new(opener(vec![("a", Channels::Mono, vec![0.0; 100])])),
        );
        let request = RenderRequest {
            spec: &spec,
            start: FrameCount(0),
            end: FrameCount(100),
            block_frames: 64,
        };
        let err = engine
            .render(&request, &mut Null, &CancelToken::new(), &mut |_| {})
            .unwrap_err();
        assert!(err.0.contains("nope"), "{}", err.0);

        // The spec says stereo, the prepared source is mono.
        let spec = graph(vec![stem(1, "a", Channels::Stereo, 100)]);
        let request = RenderRequest {
            spec: &spec,
            start: FrameCount(0),
            end: FrameCount(100),
            block_frames: 64,
        };
        let engine = OfflineEngine::new(
            EffectRegistry::with_builtin(),
            Arc::new(opener(vec![("a", Channels::Mono, vec![0.0; 100])])),
        );
        assert!(
            engine
                .render(&request, &mut Null, &CancelToken::new(), &mut |_| {})
                .is_err()
        );
    }
}
