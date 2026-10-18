//! The mixing core shared by live playback and offline render.

use infamous_application::PortError;
use infamous_domain::StemId;
use infamous_dsp::TruePeakLimiter;

use crate::chain::{ChainRuntime, ChainTransition};
use crate::planar::Planar;
use crate::retire::Retirer;
use crate::voice::Voice;

/// Master chain and the optional safety limiter.
pub(crate) struct MasterRuntime {
    pub chain: Box<ChainRuntime>,
    pub limiter: Option<TruePeakLimiter>,
    pub transition: ChainTransition,
}

impl MasterRuntime {
    pub fn latency(&self) -> u32 {
        self.chain.total_latency() + self.limiter.as_ref().map_or(0, TruePeakLimiter::latency)
    }

    /// Replaces the master chain; the outgoing one fades out and is then retired. A replacement
    /// during a running fade waits for it to finish.
    pub fn replace_chain(&mut self, chain: Box<ChainRuntime>, frames: u32, retire: &mut Retirer) {
        self.transition
            .replace(&mut self.chain, chain, frames, retire);
    }

    /// Ramps the safety limiter's gain reduction in or out; its delay stays constant.
    pub fn set_safety_limiter(&mut self, enabled: bool) {
        if let Some(limiter) = self.limiter.as_mut() {
            limiter.set_enabled(enabled);
        }
    }

    /// Hands queued parameter changes to the master chain without processing a block.
    pub fn flush_params(&mut self) {
        self.transition.flush_params(&mut self.chain);
    }
}

/// Voices, master and the bus. `process_block` is the only real-time entry point.
// `Vec<Box<Voice>>` on purpose: a voice added or retired on the audio thread moves as a pointer;
// an unboxed `Vec<Voice>` would have to box a removed voice there, which allocates.
#[allow(clippy::vec_box)]
pub(crate) struct RealtimeCore {
    /// Boxed so that voices can be handed over and retired without moving large structs.
    pub voices: Vec<Box<Voice>>,
    pub master: MasterRuntime,
    bus: Planar,
    max_block: usize,
}

impl RealtimeCore {
    #[allow(clippy::vec_box)] // see the struct
    pub fn new(voices: Vec<Box<Voice>>, master: MasterRuntime, max_block: usize) -> Self {
        Self {
            voices,
            master,
            bus: Planar::new(max_block),
            max_block,
        }
    }

    /// Total latency from source frame to output frame.
    pub fn latency(&self) -> u32 {
        self.voices.iter().map(|v| v.latency()).max().unwrap_or(0) + self.master.latency()
    }

    /// The effect latency of every stem, without latency compensation.
    pub fn effect_latencies(&self) -> impl Iterator<Item = (StemId, u32)> + '_ {
        self.voices.iter().map(|v| (v.id, v.effect_latency()))
    }

    /// Failed source reads of all voices since the last call.
    pub fn take_read_errors(&mut self) -> u64 {
        self.voices
            .iter_mut()
            .map(|voice| voice.take_read_errors())
            .sum()
    }

    /// The first source read error of any voice since the last call, with the stem it came from.
    pub fn take_read_failure(&mut self) -> Option<(StemId, PortError)> {
        self.voices
            .iter_mut()
            .find_map(|voice| voice.take_read_failure().map(|error| (voice.id, error)))
    }

    /// Renders `frames` (≤ the maximum block) of interleaved stereo into `out`.
    pub fn process_block(&mut self, out: &mut [f32], frames: usize, retire: &mut Retirer) {
        debug_assert!(frames <= self.max_block);
        self.bus.clear(frames);
        for voice in &mut self.voices {
            voice.process_block(frames, &mut self.bus, retire);
        }
        self.master
            .transition
            .process(&mut self.master.chain, &mut self.bus, frames, retire);
        let (l, r) = self.bus.pair(frames);
        if let Some(limiter) = self.master.limiter.as_mut() {
            limiter.process(&mut [&mut *l, &mut *r]);
        }
        for i in 0..frames {
            out[2 * i] = l[i];
            out[2 * i + 1] = r[i];
        }
    }

    /// Hands queued control changes to every effect without running a block.
    pub fn flush_params(&mut self) {
        for voice in &mut self.voices {
            voice.flush_params();
        }
        self.master.flush_params();
    }
}

#[cfg(test)]
mod tests {
    use crate::testing::*;
    use assert_no_alloc::assert_no_alloc;
    use infamous_domain::Channels;

    #[test]
    fn process_block_never_allocates() {
        use crate::EffectRegistry;
        use crate::compile::{CompileContext, build_master, build_voices};
        use crate::core::RealtimeCore;
        use crate::effect_control::ControlSink;
        use crate::input::DirectInput;
        use crate::retire::Retirer;
        use infamous_application::SourceOpener;

        let mut spec = graph(vec![
            stem(1, "a", Channels::Mono, 20_000),
            stem(2, "b", Channels::Stereo, 20_000),
        ]);
        spec.master.safety_limiter = true;
        let o = opener(vec![
            ("a", Channels::Mono, sine(220.0, 0.3, 20_000)),
            ("b", Channels::Stereo, sine(330.0, 0.3, 40_000)),
        ]);
        let registry = EffectRegistry::with_builtin();
        let ctx = CompileContext {
            registry: &registry,
            max_block: 512,
            ramp_frames: 240,
            controls: ControlSink::default(),
        };
        let voices = build_voices(&spec, &ctx, &mut |s| {
            let reader = o.open(&s.source).map_err(|e| crate::CompileError::Source {
                stem: s.id,
                message: e.0,
            })?;
            Ok(Box::new(DirectInput::new(reader)))
        })
        .unwrap();
        let master = build_master(&spec, &ctx, true).unwrap();
        let mut core = RealtimeCore::new(voices, master, 512);
        let mut out = vec![0.0_f32; 2 * 256];
        assert_no_alloc(|| {
            for _ in 0..20 {
                core.process_block(&mut out, 256, &mut Retirer::none());
            }
        });
        assert!(out.iter().any(|v| *v != 0.0));
    }

    #[test]
    fn two_master_chain_replacements_one_millisecond_apart_do_not_click() {
        use crate::EffectRegistry;
        use crate::chain::ChainRuntime;
        use crate::compile::{CompileContext, build_master, build_voices};
        use crate::core::RealtimeCore;
        use crate::effect_control::ControlSink;
        use crate::input::DirectInput;
        use crate::retire::Retirer;
        use infamous_application::SourceOpener;
        use infamous_domain::{EffectKind, EffectSlot, SlotId};

        let spec = graph(vec![stem(1, "a", Channels::Mono, 20_000)]);
        let o = opener(vec![("a", Channels::Mono, vec![0.4; 20_000])]);
        let registry = EffectRegistry::with_builtin();
        let ctx = CompileContext {
            registry: &registry,
            max_block: 512,
            ramp_frames: 240,
            controls: ControlSink::default(),
        };
        let voices = build_voices(&spec, &ctx, &mut |s| {
            let reader = o.open(&s.source).map_err(|e| crate::CompileError::Source {
                stem: s.id,
                message: e.0,
            })?;
            Ok(Box::new(DirectInput::new(reader)))
        })
        .unwrap();
        let master = build_master(&spec, &ctx, false).unwrap();
        let mut core = RealtimeCore::new(voices, master, 512);
        let gain = |db: f32| {
            let slot = EffectSlot {
                id: SlotId(1),
                kind: EffectKind("gain".into()),
                bypassed: false,
                state: None,
                params: std::collections::BTreeMap::from([("db".to_owned(), db)]),
            };
            Box::new(ChainRuntime::build(&[&slot], 2, &registry, RATE).unwrap())
        };
        let mut retire = Retirer::none();
        let mut out = vec![0.0_f32; 2 * 512];
        let mut left = Vec::new();
        let mut run = |core: &mut RealtimeCore, frames: usize, retire: &mut Retirer| {
            core.process_block(&mut out[..2 * frames], frames, retire);
            left.extend(out[..2 * frames].iter().step_by(2).copied());
        };
        run(&mut core, 64, &mut retire);
        core.master.replace_chain(gain(-12.0), 240, &mut retire);
        run(&mut core, 48, &mut retire); // 1 ms at 48 kHz
        core.master.replace_chain(gain(6.0), 240, &mut retire);
        for _ in 0..8 {
            run(&mut core, 64, &mut retire);
        }
        let step = left
            .windows(2)
            .fold(0.0_f32, |m, w| m.max((w[1] - w[0]).abs()));
        // A linear 240-frame fade across a gain difference of 1.75 on a 0.4 signal slopes by at
        // most 0.4 * 1.75 / 240 = 0.0029 per sample; a cut fade jumps by more than 0.15.
        assert!(step < 0.004, "step {step}");
    }
}
