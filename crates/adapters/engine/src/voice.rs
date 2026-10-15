//! One stem at run time: input, trim, chain, fader and pan, summed into the bus.

use infamous_domain::{StemId, StemMix, StemSpec};
use infamous_dsp::{Ramp, balance_gains, mono_gains};

use crate::chain::ChainRuntime;
use crate::input::StemInput;
use crate::planar::Planar;

pub(crate) struct Voice {
    pub id: StemId,
    /// Length of the source in frames (for transport end and underrun accounting).
    pub length: u64,
    /// Frames delivered by the input in the last block.
    pub last_delivered: usize,
    input: Box<dyn StemInput>,
    in_channels: usize,
    trim: Ramp,
    level: Ramp,
    pan: Ramp,
    compensate: bool,
    chain: Box<ChainRuntime>,
    scratch: Planar,
    interleaved: Vec<f32>,
    ramp_frames: u32,
}

fn trim_gain(mix: &StemMix) -> f32 {
    mix.trim.to_linear() * if mix.polarity_inverted { -1.0 } else { 1.0 }
}

fn level_gain(mix: &StemMix, audible: bool) -> f32 {
    if audible { mix.fader.to_linear() } else { 0.0 }
}

impl Voice {
    pub fn new(
        spec: &StemSpec,
        audible: bool,
        input: Box<dyn StemInput>,
        chain: ChainRuntime,
        compensate: bool,
        max_block: usize,
        ramp_frames: u32,
    ) -> Self {
        let in_channels = input.channels();
        Self {
            id: spec.id,
            length: spec.frames.0,
            last_delivered: 0,
            input,
            in_channels,
            trim: Ramp::new(trim_gain(&spec.mix)),
            level: Ramp::new(level_gain(&spec.mix, audible)),
            pan: Ramp::new(spec.mix.pan),
            compensate,
            chain: Box::new(chain),
            scratch: Planar::new(max_block),
            interleaved: vec![0.0; max_block * 2],
            ramp_frames,
        }
    }

    pub fn latency(&self) -> u32 {
        self.chain.total_latency()
    }

    pub fn set_mix(&mut self, mix: &StemMix, audible: bool) {
        self.trim.set_target(trim_gain(mix), self.ramp_frames);
        self.level
            .set_target(level_gain(mix, audible), self.ramp_frames);
        self.pan.set_target(mix.pan, self.ramp_frames);
    }

    pub fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>) {
        self.input.restart(start, loop_region);
        self.chain.reset();
    }

    pub fn ready(&mut self, min_frames: usize) -> bool {
        self.input.ready(min_frames)
    }

    /// Mixes `frames` frames into `bus` (which accumulates).
    pub fn process_block(&mut self, frames: usize, bus: &mut Planar) {
        let ch = self.in_channels;
        let got = self.input.pull(&mut self.interleaved, frames);
        self.last_delivered = got;
        self.interleaved[got * ch..frames * ch].fill(0.0);
        {
            let (l, r) = self.scratch.pair(frames);
            for i in 0..frames {
                let g = self.trim.next();
                l[i] = self.interleaved[i * ch] * g;
                if ch == 2 {
                    r[i] = self.interleaved[i * ch + 1] * g;
                }
            }
        }
        self.chain.process(&mut self.scratch, frames);
        let out_ch = self.chain.out_channels();
        let ramping = !self.pan.is_idle();
        let (sl, sr) = self.scratch.pair(frames);
        let (bl, br) = bus.pair(frames);
        let fixed_mono = mono_gains(self.pan.value(), self.compensate);
        let fixed_balance = balance_gains(self.pan.value());
        for i in 0..frames {
            let level = self.level.next();
            let pan = self.pan.next();
            if out_ch == 1 {
                let (gl, gr) = if ramping {
                    mono_gains(pan, self.compensate)
                } else {
                    fixed_mono
                };
                let x = sl[i] * level;
                bl[i] += x * gl;
                br[i] += x * gr;
            } else {
                let g = if ramping {
                    balance_gains(pan)
                } else {
                    fixed_balance
                };
                let (a, b) = (sl[i] * level, sr[i] * level);
                bl[i] += a * g.l_from_l + b * g.l_from_r;
                br[i] += b * g.r_from_r + a * g.r_from_l;
            }
        }
    }
}
