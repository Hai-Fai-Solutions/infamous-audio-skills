//! Offline render through the same core, without a device.

use std::sync::Arc;

use infamous_application::{
    CancelToken, OfflineRenderer, PortError, RenderRequest, RenderSink, SourceOpener,
};
use infamous_units::FrameCount;

use crate::compile::{CompileContext, build_master, build_voices};
use crate::core::RealtimeCore;
use crate::effect_control::ControlSink;
use crate::input::DirectInput;
use crate::registry::{CompileError, EffectRegistry};
use crate::retire::Retirer;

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
            controls: ControlSink::default(),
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
            if info.sample_rate != spec.sample_rate {
                return Err(CompileError::Source {
                    stem: stem.id,
                    message: format!(
                        "source is at {}, the project is at {}",
                        info.sample_rate.0, spec.sample_rate.0
                    ),
                });
            }
            Ok(Box::new(DirectInput::new(reader)))
        })
        .map_err(|e| PortError(e.to_string()))?;
        let master = build_master(spec, &ctx, false).map_err(|e| PortError(e.to_string()))?;
        let mut core = RealtimeCore::new(voices, master, MAX_BLOCK);
        let looped = request.loop_region.map(|l| (l.start().0, l.end().0));
        for voice in &mut core.voices {
            voice.restart(request.start.0, looped);
        }

        let latency = u64::from(core.latency());
        let total = request.end.0.saturating_sub(request.start.0);
        let block = (request.block_frames as usize).clamp(1, MAX_BLOCK);
        let mut out = vec![0.0_f32; block * 2];
        let mut retirer = Retirer::none();
        let mut to_drop = latency;
        let mut remaining = total + latency;
        let mut written = 0_u64;
        while remaining > 0 {
            if cancel.is_cancelled() {
                return Err(PortError("render cancelled".into()));
            }
            let frames = (remaining as usize).min(block);
            core.process_block(&mut out, frames, &mut retirer);
            if let Some((stem, error)) = core.take_read_failure() {
                return Err(PortError(format!(
                    "stem {}: a source could not be read, so the render would have a gap: {}",
                    stem.0, error.0
                )));
            }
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
    use crate::{EffectRegistry, MemorySourceOpener, OfflineEngine};
    use infamous_application::{
        CancelToken, OfflineRenderer, PortError, RenderRequest, RenderSink,
    };
    use infamous_domain::{
        CacheKey, Channels, EffectKind, EffectSlot, GraphSpec, LoopRegion, SlotId,
    };
    use infamous_dsp::{AudioEffect, ChannelSupport, DelayLine};
    use infamous_units::{Db, FrameCount, SampleRate};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn lowpass_slot(id: u32) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind("lowpass".into()),
            bypassed: false,
            state: None,
            params: BTreeMap::from([("hz".to_owned(), 2_000.0), ("q".to_owned(), 0.7)]),
        }
    }

    fn gain_slot(id: u32, db: f32) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind("gain".into()),
            bypassed: false,
            state: None,
            params: BTreeMap::from([("db".to_owned(), db)]),
        }
    }

    struct Sink(Vec<f32>);

    impl RenderSink for Sink {
        fn write(&mut self, block: &[f32]) -> Result<(), PortError> {
            self.0.extend_from_slice(block);
            Ok(())
        }
    }

    /// Right becomes the inverted left: a stateless `StereoOnly` effect.
    struct Negate;

    impl AudioEffect for Negate {
        fn channel_support(&self) -> ChannelSupport {
            ChannelSupport::StereoOnly
        }
        fn reset(&mut self) {}
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            let (l, r) = channels.split_at_mut(1);
            for (a, b) in l[0].iter().zip(r[0].iter_mut()) {
                *b = -*a;
            }
        }
    }

    /// A 10-frame latency effect, like the chain tests' `Latent` but with per-channel state
    /// (the master chain runs it on both channels).
    struct Latent10([DelayLine; 2]);

    impl AudioEffect for Latent10 {
        fn channel_support(&self) -> ChannelSupport {
            ChannelSupport::Either
        }
        fn latency(&self) -> u32 {
            10
        }
        fn reset(&mut self) {
            for line in &mut self.0 {
                line.reset();
            }
        }
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            for (c, line) in channels.iter_mut().zip(&mut self.0) {
                line.process(c);
            }
        }
    }

    /// Like `testing::render_all`, but with an explicit registry.
    fn render_with(
        registry: EffectRegistry,
        spec: &GraphSpec,
        sources: Vec<(&str, Channels, Vec<f32>)>,
        block: u32,
    ) -> Vec<f32> {
        let engine = OfflineEngine::new(registry, Arc::new(opener(sources)));
        let mut sink = Sink(Vec::new());
        let request = RenderRequest {
            spec,
            start: FrameCount(0),
            end: spec.length(),
            block_frames: block,
            loop_region: None,
        };
        engine
            .render(&request, &mut sink, &CancelToken::new(), &mut |_| {})
            .unwrap();
        sink.0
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
            state: None,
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
            loop_region: None,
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
            loop_region: None,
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

    #[test]
    fn widening_chain_output_is_identical_for_any_block_size() {
        let x = sine(440.0, 0.5, 2_000);
        let mut s = stem(1, "a", Channels::Mono, 2_000);
        s.insert_slots = vec![EffectSlot {
            id: SlotId(9),
            kind: EffectKind("negate".into()),
            bypassed: false,
            state: None,
            params: BTreeMap::new(),
        }];
        let spec = graph(vec![s]);
        let registry = || {
            let mut r = EffectRegistry::with_builtin();
            r.register("negate", Box::new(|_, _| Ok(Box::new(Negate))));
            r
        };
        let reference = render_with(registry(), &spec, vec![("a", Channels::Mono, x.clone())], 7);
        for block in [64, 500] {
            let out = render_with(
                registry(),
                &spec,
                vec![("a", Channels::Mono, x.clone())],
                block,
            );
            assert_eq!(reference, out, "block size {block}");
        }
        // The widening StereoOnly stage inverts the right channel of every frame.
        assert!(
            reference
                .as_chunks::<2>()
                .0
                .iter()
                .all(|fr| fr[1] == -fr[0])
        );
    }

    #[test]
    fn latent_stems_and_master_are_aligned_after_the_latency_drop() {
        let frames = 500;
        let a = ramp_signal(frames);
        let mut b = ramp_signal(frames);
        b.reverse();
        let mut sa = stem(1, "a", Channels::Mono, frames as u64);
        sa.insert_slots = vec![EffectSlot {
            id: SlotId(9),
            kind: EffectKind("latent10".into()),
            bypassed: false,
            state: None,
            params: BTreeMap::new(),
        }];
        let sb = stem(2, "b", Channels::Mono, frames as u64);
        let mut spec = graph(vec![sa, sb]);
        spec.master.slots = vec![EffectSlot {
            id: SlotId(10),
            kind: EffectKind("latent10".into()),
            bypassed: false,
            state: None,
            params: BTreeMap::new(),
        }];
        let mut registry = EffectRegistry::with_builtin();
        registry.register(
            "latent10",
            Box::new(|_, _| Ok(Box::new(Latent10([DelayLine::new(10), DelayLine::new(10)])))),
        );
        let out = render_with(
            registry,
            &spec,
            vec![
                ("a", Channels::Mono, a.clone()),
                ("b", Channels::Mono, b.clone()),
            ],
            64,
        );
        assert_eq!(out.len(), 2 * frames);
        for k in 0..frames {
            assert_eq!(out[2 * k], a[k] + b[k], "frame {k}");
            assert_eq!(out[2 * k + 1], a[k] + b[k], "frame {k}");
        }
    }

    #[test]
    fn a_source_at_a_different_rate_is_a_compile_error() {
        let mut o = MemorySourceOpener::new();
        o.insert(
            CacheKey("a".to_owned()),
            Channels::Mono,
            SampleRate(44_100),
            vec![0.5; 100],
        );
        let spec = graph(vec![stem(1, "a", Channels::Mono, 100)]);
        let engine = OfflineEngine::new(EffectRegistry::with_builtin(), Arc::new(o));
        let request = RenderRequest {
            spec: &spec,
            start: FrameCount(0),
            end: FrameCount(100),
            block_frames: 64,
            loop_region: None,
        };
        let err = engine
            .render(
                &request,
                &mut Sink(Vec::new()),
                &CancelToken::new(),
                &mut |_| {},
            )
            .unwrap_err();
        assert!(err.0.contains("project is at"), "{}", err.0);
    }

    #[test]
    fn a_failing_source_read_fails_the_render_instead_of_leaving_a_hole() {
        let spec = graph(vec![stem(1, "a", Channels::Mono, 20_000)]);
        let inner = opener(vec![("a", Channels::Mono, ramp_signal(20_000))]);
        let engine = OfflineEngine::new(
            EffectRegistry::with_builtin(),
            Arc::new(FailingOpener {
                inner,
                fail_from: 5_000,
            }),
        );
        let request = RenderRequest {
            spec: &spec,
            start: FrameCount(0),
            end: spec.length(),
            block_frames: 512,
            loop_region: None,
        };
        let mut sink = Vec::new();
        struct Collect<'a>(&'a mut Vec<f32>);
        impl RenderSink for Collect<'_> {
            fn write(&mut self, block: &[f32]) -> Result<(), PortError> {
                self.0.extend_from_slice(block);
                Ok(())
            }
        }
        let err = engine
            .render(
                &request,
                &mut Collect(&mut sink),
                &CancelToken::new(),
                &mut |_| {},
            )
            .unwrap_err();
        assert!(err.0.contains("read"), "{}", err.0);
        assert!(err.0.contains("stem 1"), "{}", err.0);
        assert!(err.0.contains("injected read failure"), "{}", err.0);
    }

    /// Renders `[start, end)` with the voices looping over `looped`.
    fn render_looped(
        spec: &GraphSpec,
        sources: Vec<(&str, Channels, Vec<f32>)>,
        start: u64,
        end: u64,
        looped: (u64, u64),
    ) -> Vec<f32> {
        let engine = OfflineEngine::new(EffectRegistry::with_builtin(), Arc::new(opener(sources)));
        let mut sink = Sink(Vec::new());
        let request = RenderRequest {
            spec,
            start: FrameCount(start),
            end: FrameCount(end),
            block_frames: 64,
            loop_region: Some(LoopRegion::new(FrameCount(looped.0), FrameCount(looped.1)).unwrap()),
        };
        engine
            .render(&request, &mut sink, &CancelToken::new(), &mut |_| {})
            .unwrap();
        sink.0
    }

    #[test]
    fn a_looped_render_repeats_the_range_sample_exactly() {
        let x = ramp_signal(1_000);
        let spec = graph(vec![stem(1, "a", Channels::Mono, 1_000)]);
        let out = render_looped(
            &spec,
            vec![("a", Channels::Mono, x.clone())],
            100,
            250,
            (100, 150),
        );
        assert_eq!(out.len(), 2 * 150);
        for n in 0..150 {
            let expected = x[100 + n % 50];
            assert_eq!(out[2 * n], expected, "frame {n}");
        }
    }

    #[test]
    fn a_looped_render_keeps_the_effect_tails_across_the_join() {
        let x = sine(997.0, 0.5, 4_800);
        let mut s = stem(1, "a", Channels::Mono, 4_800);
        s.insert_slots = vec![lowpass_slot(1)];
        let spec = graph(vec![s]);
        let looped = render_looped(
            &spec,
            vec![("a", Channels::Mono, x.clone())],
            1_000,
            3_000,
            (1_000, 2_000),
        );
        let fresh = render_looped(
            &spec,
            vec![("a", Channels::Mono, x)],
            1_000,
            2_000,
            (1_000, 2_000),
        );
        // The second pass starts with the filter's state from the first pass, not from rest.
        assert_ne!(
            looped[2 * 1_000],
            fresh[0],
            "the filter was not reset at the join"
        );
    }
}
