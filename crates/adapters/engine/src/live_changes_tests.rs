//! Structural and parameter changes while the engine is playing.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use assert_no_alloc::assert_no_alloc;
use infamous_application::SourceOpener;
use infamous_domain::{Channels, EffectKind, EffectSlot, GraphSpec, SlotId, StemId, StemMix};
use infamous_units::Db;
use rtrb::Consumer;

use crate::chain::{ChainRuntime, Compensation};
use crate::input::DirectInput;
use crate::live::{LiveCore, Message, Shared, build_live, message_ring};
use crate::prefetch::Prefetcher;
use crate::registry::EffectRegistry;
use crate::retire::{Retired, Retirer};
use crate::ring::queue;
use crate::testing::*;

struct Rig {
    core: LiveCore,
    tx: rtrb::Producer<Message>,
    retired: Consumer<Retired>,
    shared: Arc<Shared>,
    registry: Arc<EffectRegistry>,
    spec: GraphSpec,
    prefetcher: Prefetcher,
}

fn gain_slot(id: u32, db: f32) -> EffectSlot {
    EffectSlot {
        id: SlotId(id),
        kind: EffectKind("gain".into()),
        bypassed: false,
        state: None,
        params: std::collections::BTreeMap::from([("db".to_owned(), db)]),
    }
}

fn rig(stems: Vec<(&str, Channels, Vec<f32>)>) -> Rig {
    let specs: Vec<_> = stems
        .iter()
        .enumerate()
        .map(|(i, (k, c, d))| stem(i as u32 + 1, k, *c, (d.len() / c.count()) as u64))
        .collect();
    let spec = graph(specs);
    let opener: Arc<dyn SourceOpener> = Arc::new(opener(stems));
    let prefetcher = Prefetcher::new(2);
    let registry = Arc::new(EffectRegistry::with_builtin());
    let (tx, rx) = message_ring(64);
    let (retire_tx, retired) = queue::<Retired>(64);
    let shared = Arc::new(Shared::default());
    let core = build_live(
        &spec,
        &registry,
        &opener,
        &prefetcher,
        16_384,
        rx,
        Arc::clone(&shared),
    )
    .unwrap()
    .with_retirer(Retirer::new(retire_tx));
    Rig {
        core,
        tx,
        retired,
        shared,
        registry,
        spec,
        prefetcher,
    }
}

impl Rig {
    fn send(&mut self, m: Message) {
        assert!(self.tx.push(m).is_ok());
    }

    fn run(&mut self, blocks: usize) -> Vec<f32> {
        let mut all = Vec::new();
        let mut out = vec![0.0_f32; 512];
        for _ in 0..blocks {
            self.core.process(&mut out, 256);
            all.extend(out.iter().step_by(2));
        }
        all
    }

    fn start(&mut self) {
        self.send(Message::Play);
        assert!(wait_until(|| self.run(4).iter().any(|v| *v != 0.0)));
        self.run(8); // finish the fade-in
    }

    fn mix(&self, id: u32) -> StemMix {
        self.spec.stem(StemId(id)).unwrap().mix
    }
}

fn max_step(samples: &[f32]) -> f32 {
    samples
        .windows(2)
        .fold(0.0_f32, |m, w| m.max((w[1] - w[0]).abs()))
}

#[test]
fn a_fader_change_ramps_without_a_click() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.4; 200_000])]);
    r.start();
    let mut mix = r.mix(1);
    mix.fader = Db(-6.0206);
    r.send(Message::SetMix {
        stem: StemId(1),
        mix,
    });
    let out = r.run(8);
    assert!(max_step(&out) < 0.002, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 0.2).abs() < 1e-3);
}

#[test]
fn soloing_one_stem_silences_the_others() {
    let mut r = rig(vec![
        ("a", Channels::Mono, vec![0.1; 200_000]),
        ("b", Channels::Mono, vec![0.2; 200_000]),
    ]);
    r.start();
    let mut mix = r.mix(2);
    mix.solo = true;
    r.send(Message::SetMix {
        stem: StemId(2),
        mix,
    });
    let out = r.run(8);
    assert!((out[out.len() - 1] - 0.2).abs() < 1e-4);
    let mut back = r.mix(2);
    back.solo = false;
    r.send(Message::SetMix {
        stem: StemId(2),
        mix: back,
    });
    let out = r.run(8);
    assert!((out[out.len() - 1] - 0.3).abs() < 1e-4);
}

#[test]
fn replacing_a_chain_crossfades_and_retires_the_old_one() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.4; 200_000])]);
    r.start();
    let slots = [gain_slot(1, -6.0206)];
    let refs: Vec<&EffectSlot> = slots.iter().collect();
    let chain = ChainRuntime::build(&refs, 1, &r.registry, RATE).unwrap();
    r.send(Message::ReplaceChain {
        stem: StemId(1),
        chain: Box::new(chain),
    });
    let out = r.run(8);
    assert!(max_step(&out) < 0.002, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 0.2).abs() < 1e-3);
    assert!(matches!(r.retired.pop(), Ok(Retired::Chain(_))));
}

#[test]
fn replacing_a_source_switches_without_a_discontinuity() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 400_000])]);
    r.start();
    let replacement = opener(vec![("b", Channels::Mono, vec![0.3; 400_000])]);
    let reader = replacement
        .open(&infamous_domain::CacheKey("b".into()))
        .unwrap();
    let input = crate::prefetch::open_stream(&r.prefetcher, reader, 16_384);
    r.send(Message::ReplaceSource {
        stem: StemId(1),
        input: Box::new(input),
        length: 400_000,
    });
    let out = r.run(60);
    assert!(max_step(&out) < 0.01, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 0.3).abs() < 1e-4);
    assert!(matches!(r.retired.pop(), Ok(Retired::Input(_))));
}

#[test]
fn a_removed_stem_fades_out_and_is_retired() {
    let mut r = rig(vec![
        ("a", Channels::Mono, vec![0.1; 200_000]),
        ("b", Channels::Mono, vec![0.2; 200_000]),
    ]);
    r.start();
    r.send(Message::RemoveStem(StemId(2)));
    let out = r.run(8);
    assert!((out[out.len() - 1] - 0.1).abs() < 1e-4);
    assert!(max_step(&out) < 0.002);
    assert!(matches!(r.retired.pop(), Ok(Retired::Voice(_))));
}

#[test]
fn a_stem_added_while_playing_joins_the_mix() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000])]);
    r.start();
    let mut spec = stem(2, "b", Channels::Mono, 200_000);
    spec.mix = StemMix::default();
    let o = opener(vec![("b", Channels::Mono, vec![0.2; 200_000])]);
    let reader = o.open(&spec.source).unwrap();
    let chain = ChainRuntime::build(&[], 1, &r.registry, RATE).unwrap();
    let voice = crate::voice::Voice::new(
        &spec,
        true,
        Box::new(DirectInput::new(reader)),
        chain,
        true,
        512,
        240,
    )
    .with_fade_in();
    r.send(Message::AddStem {
        voice: Box::new(voice),
        mix: spec.mix,
    });
    let out = r.run(30);
    assert!(
        (out[out.len() - 1] - 0.3).abs() < 1e-4,
        "{}",
        out[out.len() - 1]
    );
}

#[test]
fn an_added_stem_fades_in_without_a_click() {
    // A non-constant signal exposes the click of a stem that starts at full level:
    // the first frame of the added stem jumps from 0 to its full value in one sample.
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000])]);
    r.start();
    let mut spec = stem(2, "b", Channels::Mono, 200_000);
    spec.mix = StemMix::default();
    // A ramp signal: every frame differs, so a full-level start would show a large step.
    let signal: Vec<f32> = (0..200_000)
        .map(|n| 0.2 * (n as f32 * 1e-4).sin())
        .collect();
    let o = opener(vec![("b", Channels::Mono, signal)]);
    let reader = o.open(&spec.source).unwrap();
    let chain = ChainRuntime::build(&[], 1, &r.registry, RATE).unwrap();
    // with_fade_in: the added stem's level ramps from 0 to full over 5 ms.
    let voice = crate::voice::Voice::new(
        &spec,
        true,
        Box::new(DirectInput::new(reader)),
        chain,
        true,
        512,
        240,
    )
    .with_fade_in();
    r.send(Message::AddStem {
        voice: Box::new(voice),
        mix: spec.mix,
    });
    let out = r.run(30);
    // No click: the largest single-frame step stays small (the 0.1 stem is constant, so any
    // large step comes from the added stem's level jumping).
    assert!(max_step(&out) < 0.02, "step {}", max_step(&out));
    // The added stem is audible on top of the constant 0.1 (its own value depends on the position).
    assert!(
        (out[out.len() - 1] - 0.1).abs() > 0.01,
        "{}",
        out[out.len() - 1]
    );
}

#[test]
fn the_safety_limiter_switch_ramps() {
    let mut r = rig(vec![("a", Channels::Mono, vec![1.5; 200_000])]);
    r.start();
    r.run(8);
    let limited = r.run(2);
    assert!(limited.iter().all(|v| *v <= 0.91), "{}", limited[0]);
    r.send(Message::SetSafetyLimiter(false));
    let out = r.run(8);
    assert!(max_step(&out) < 0.01, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 1.5).abs() < 1e-3);
}

#[test]
fn structural_changes_do_not_allocate_on_the_audio_thread() {
    let mut r = rig(vec![
        ("a", Channels::Mono, vec![0.1; 200_000]),
        ("b", Channels::Mono, vec![0.2; 200_000]),
    ]);
    r.start();
    let slots = [gain_slot(1, -3.0)];
    let refs: Vec<&EffectSlot> = slots.iter().collect();
    let chain = ChainRuntime::build(&refs, 1, &r.registry, RATE).unwrap();
    let mut mix = r.mix(1);
    mix.pan = 0.5;
    r.send(Message::SetMix {
        stem: StemId(1),
        mix,
    });
    r.send(Message::ReplaceChain {
        stem: StemId(1),
        chain: Box::new(chain),
    });
    r.send(Message::RemoveStem(StemId(2)));
    r.send(Message::SetSafetyLimiter(false));
    let mut out = vec![0.0_f32; 512];
    assert_no_alloc(|| {
        for _ in 0..20 {
            r.core.process(&mut out, 256);
        }
    });
    assert_eq!(r.shared.xruns.load(Ordering::Relaxed), 0);
}

#[test]
fn replacing_the_source_while_playing_does_not_allocate() {
    // The swap is applied on the audio thread, and it is guarded by a debug
    // assertion: the block that carries it must not allocate, not even in a
    // debug build (B7).
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 400_000])]);
    r.start();
    // The replacement has the stem's channel layout, so the swap succeeds and
    // the assertion passes: its message is never built.
    let b: Vec<f32> = (0..300_000).map(|n| 0.5 + n as f32 * 1e-6).collect();
    let replacement = opener(vec![("b", Channels::Mono, b)]);
    let reader = replacement
        .open(&infamous_domain::CacheKey("b".into()))
        .unwrap();
    let input = crate::prefetch::open_stream(&r.prefetcher, reader, 16_384);
    r.send(Message::ReplaceSource {
        stem: StemId(1),
        input: Box::new(input),
        length: 300_000,
    });
    let mut out = vec![0.0_f32; 512];
    assert_no_alloc(|| {
        // The first block applies the message: the assertion is reached.
        r.core.process(&mut out, 256);
    });
}

#[test]
fn seek_during_a_pending_source_swap_stays_aligned() {
    let mut r = rig(vec![("a", Channels::Mono, ramp_signal(400_000))]);
    r.start();
    // The replacement carries a 0.5 offset, so the frames of the swapped-in source stay
    // distinguishable from the first one.
    let b: Vec<f32> = (0..300_000).map(|n| 0.5 + n as f32 * 1e-6).collect();
    let replacement = opener(vec![("b", Channels::Mono, b)]);
    let reader = replacement
        .open(&infamous_domain::CacheKey("b".into()))
        .unwrap();
    let input = crate::prefetch::open_stream(&r.prefetcher, reader, 16_384);
    r.send(Message::ReplaceSource {
        stem: StemId(1),
        input: Box::new(input),
        length: 300_000,
    });
    r.run(5); // 1 280 frames into the 4 800-frame swap horizon
    r.send(Message::Seek(100_000));
    // Wait until the transport really runs again: `position` advancing past the target means
    // the restart was acknowledged and the seek fade-out completed (the block in which the
    // seek lands still reports `position == 100_000` while silent).
    assert!(wait_until(|| {
        let out = r.run(1);
        out.iter().any(|v| *v != 0.0) && r.shared.position.load(Ordering::Relaxed) > 100_000
    }));
    let out = r.run(60); // far past the (re-based) swap completion
    let tail = out[out.len() - 1];
    assert!(
        tail >= 0.5,
        "expected the swapped source at the tail, got {tail}"
    );
    let frame = ((tail - 0.5) * 1e6).round() as i64;
    let position = r.shared.position.load(Ordering::Relaxed) as i64;
    let latency = 48 + infamous_dsp::TRUE_PEAK_LATENCY as i64 - 1;
    let drift = frame - (position - latency);
    assert!(
        drift.abs() <= 1_000,
        "played frame {frame}, position {position} (expected {}), drift {drift}",
        position - latency
    );
}

#[test]
fn set_loop_within_a_pending_swap_updates_its_region() {
    let mut r = rig(vec![("a", Channels::Mono, ramp_signal(400_000))]);
    r.start();
    // The replacement encodes its frames the same way, so every played sample identifies the
    // source frame — including the wrap at the loop boundary.
    let replacement = opener(vec![("b", Channels::Mono, ramp_signal(400_000))]);
    let reader = replacement
        .open(&infamous_domain::CacheKey("b".into()))
        .unwrap();
    let input = crate::prefetch::open_stream(&r.prefetcher, reader, 16_384);
    r.send(Message::ReplaceSource {
        stem: StemId(1),
        input: Box::new(input),
        length: 400_000,
    });
    // A loop set while the swap is still counting down re-bases it: the swap input must pick
    // up the NEW bounds, not the (absent) ones it was queued with.
    let before = r.shared.position.load(Ordering::Relaxed);
    r.send(Message::SetLoop(Some((20_000, 22_000))));
    // The seek behind SetLoop restarts the streams: wait until the transport really runs
    // again (position past the restart point, audible) before counting the wraps.
    assert!(wait_until(|| {
        let out = r.run(1);
        out.iter().any(|v| *v != 0.0) && r.shared.position.load(Ordering::Relaxed) > before + 512
    }));
    let out = r.run(120);
    // The stem wraps at the new boundary: a jump from just below 22 000 back to 20 000
    // (−0.002 in sample values); every other step — ramp, fades, the swap crossfade — is
    // far smaller in magnitude.
    let mut wraps = 0;
    for pair in out.windows(2) {
        let step = pair[1] - pair[0];
        if step > -0.001 {
            continue;
        }
        assert!(
            (pair[0] - 21_999.0 * 1e-6).abs() < 2e-6,
            "unexpected jump {} -> {}",
            pair[0],
            pair[1]
        );
        assert!(
            (pair[1] - 20_000.0 * 1e-6).abs() < 2e-6,
            "unexpected jump {} -> {}",
            pair[0],
            pair[1]
        );
        wraps += 1;
    }
    assert!(wraps >= 2, "wraps {wraps}");
    // …and stays aligned with the transport across them.
    let tail = out[out.len() - 1];
    let frame = (tail * 1e6).round() as i64;
    let position = r.shared.position.load(Ordering::Relaxed) as i64;
    let latency = 48 + infamous_dsp::TRUE_PEAK_LATENCY as i64 - 1;
    let drift = frame - (position - latency);
    assert!(
        drift.abs() <= 1_000,
        "played frame {frame}, position {position} (expected {}), drift {drift}",
        position - latency
    );
}

#[test]
fn loading_a_longer_graph_after_an_empty_one_allows_play() {
    let mut r = rig(vec![]);
    let add = added_stem(&r.registry, 1, "a", vec![0.1; 20_000]);
    r.send(add);
    r.send(Message::Play);
    assert!(wait_until(|| r.run(4).iter().any(|v| *v != 0.0)));
}

#[test]
fn removing_the_longest_stem_shortens_the_project() {
    let mut r = rig(vec![
        ("a", Channels::Mono, vec![0.1; 10_000]),
        ("b", Channels::Mono, vec![0.2; 300_000]),
    ]);
    r.send(Message::RemoveStem(StemId(2)));
    r.send(Message::Seek(1_000_000));
    r.run(1);
    assert_eq!(r.shared.position.load(Ordering::Relaxed), 10_000);
}

#[test]
fn a_shorter_project_clamps_the_position() {
    let mut r = rig(vec![
        ("a", Channels::Mono, vec![0.1; 10_000]),
        ("b", Channels::Mono, vec![0.2; 300_000]),
    ]);
    r.send(Message::Seek(50_000));
    r.run(1);
    assert_eq!(r.shared.position.load(Ordering::Relaxed), 50_000);
    r.send(Message::RemoveStem(StemId(2)));
    r.run(1);
    assert_eq!(r.shared.position.load(Ordering::Relaxed), 10_000);
}

#[test]
fn changing_the_compensation_retires_the_old_delay_without_allocating() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000])]);
    r.start();
    let before = r.shared.latency.load(Ordering::Relaxed);
    r.send(Message::SetPdc {
        stem: StemId(1),
        compensation: Compensation::new(100),
    });
    let mut out = vec![0.0_f32; 512];
    assert_no_alloc(|| {
        for _ in 0..4 {
            r.core.process(&mut out, 256);
        }
    });
    assert_eq!(r.shared.latency.load(Ordering::Relaxed), before + 100);
    assert!(matches!(r.retired.pop(), Ok(Retired::Compensation(_))));
}

#[test]
fn replacing_the_master_chain_crossfades_and_retires_the_old_one() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.4; 200_000])]);
    r.start();
    let slots = [gain_slot(1, -6.0206)];
    let refs: Vec<&EffectSlot> = slots.iter().collect();
    let chain = ChainRuntime::build(&refs, 2, &r.registry, RATE).unwrap();
    r.send(Message::ReplaceMaster(Box::new(chain)));
    let out = r.run(8);
    assert!(max_step(&out) < 0.002, "step {}", max_step(&out));
    assert!((out[out.len() - 1] - 0.2).abs() < 1e-3);
    assert!(matches!(r.retired.pop(), Ok(Retired::Chain(_))));
}

#[test]
fn switching_the_pan_compensation_changes_a_centred_mono_stem_level() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.4; 200_000])]);
    r.start();
    // Compensated (the default) a centred mono stem plays at its own level on both sides.
    assert!((r.run(1)[255] - 0.4).abs() < 1e-4);
    r.send(Message::SetCompensation(false));
    let out = r.run(4);
    // Equal-power without compensation: cos(pi / 4) of the level.
    assert!(
        (out[out.len() - 1] - 0.4 * std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-4,
        "{}",
        out[out.len() - 1]
    );
}

#[test]
fn leaked_retired_objects_are_published_when_the_retire_queue_is_full() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 200_000])]);
    r.start();
    // Never drain the queue: every swap beyond its capacity must leak instead of dropping
    // (and so freeing) on the audio thread.
    for n in 0..80 {
        let chain = ChainRuntime::build(&[], 1, &r.registry, RATE).unwrap();
        r.send(Message::ReplaceChain {
            stem: StemId(1),
            chain: Box::new(chain),
        });
        r.run(2 + n % 2);
    }
    assert!(r.shared.leaked.load(Ordering::Relaxed) > 0);
}

#[test]
fn a_finished_source_swap_updates_the_project_length() {
    let mut r = rig(vec![("a", Channels::Mono, vec![0.1; 30_000])]);
    r.start();
    let replacement = opener(vec![("b", Channels::Mono, vec![0.3; 60_000])]);
    let reader = replacement
        .open(&infamous_domain::CacheKey("b".into()))
        .unwrap();
    let input = crate::prefetch::open_stream(&r.prefetcher, reader, 16_384);
    r.send(Message::ReplaceSource {
        stem: StemId(1),
        input: Box::new(input),
        length: 60_000,
    });
    // No further message: the length must follow the swap by itself, or playback would stop
    // at the end of the old, shorter source.
    r.run(150);
    assert!(r.shared.playing.load(Ordering::Relaxed));
    assert!(r.shared.position.load(Ordering::Relaxed) > 30_000);
}
