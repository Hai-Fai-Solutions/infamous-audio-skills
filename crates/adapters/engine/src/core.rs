//! The mixing core shared by live playback and offline render.

use infamous_dsp::TruePeakLimiter;

use crate::chain::{ChainFade, ChainRuntime};
use crate::planar::Planar;
use crate::retire::{Retired, Retirer};
use crate::voice::Voice;

/// Master chain and the optional safety limiter.
pub(crate) struct MasterRuntime {
    pub chain: Box<ChainRuntime>,
    pub limiter: Option<TruePeakLimiter>,
    pub fading: Option<ChainFade>,
    pub fade_buf: Planar,
}

impl MasterRuntime {
    pub fn latency(&self) -> u32 {
        self.chain.total_latency() + self.limiter.as_ref().map_or(0, TruePeakLimiter::latency)
    }

    /// Replaces the master chain; the outgoing one fades out and is then retired.
    pub fn replace_chain(&mut self, chain: Box<ChainRuntime>, frames: u32, retire: &mut Retirer) {
        let old = std::mem::replace(&mut self.chain, chain);
        if let Some(previous) = self.fading.take() {
            retire.retire(Retired::Chain(previous.old));
        }
        self.fading = Some(ChainFade::new(old, frames));
    }

    /// Ramps the safety limiter's gain reduction in or out; its delay stays constant.
    pub fn set_safety_limiter(&mut self, enabled: bool) {
        if let Some(limiter) = self.limiter.as_mut() {
            limiter.set_enabled(enabled);
        }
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

    /// Renders `frames` (≤ the maximum block) of interleaved stereo into `out`.
    pub fn process_block(&mut self, out: &mut [f32], frames: usize, retire: &mut Retirer) {
        debug_assert!(frames <= self.max_block);
        self.bus.clear(frames);
        for voice in &mut self.voices {
            voice.process_block(frames, &mut self.bus, retire);
        }
        if let Some(fade) = self.master.fading.as_mut() {
            self.master.fade_buf.copy_from(&self.bus, frames);
            fade.old.process(&mut self.master.fade_buf, frames);
            self.master.chain.process(&mut self.bus, frames);
            fade.blend(&mut self.master.fade_buf, &mut self.bus, 2, frames);
            if fade.is_done()
                && let Some(done) = self.master.fading.take()
            {
                retire.retire(Retired::Chain(done.old));
            }
        } else {
            self.master.chain.process(&mut self.bus, frames);
        }
        let (l, r) = self.bus.pair(frames);
        if let Some(limiter) = self.master.limiter.as_mut() {
            limiter.process(&mut [&mut *l, &mut *r]);
        }
        for i in 0..frames {
            out[2 * i] = l[i];
            out[2 * i + 1] = r[i];
        }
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
}
