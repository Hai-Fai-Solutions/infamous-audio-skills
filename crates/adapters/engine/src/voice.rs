//! One stem at run time: input, trim, chain, fader and pan, summed into the bus.

use infamous_application::PortError;
use infamous_domain::{StemId, StemMix, StemSpec};
use infamous_dsp::{Crossfade, FadeShape, Ramp, balance_gains, mono_gains};

use crate::chain::{ChainRuntime, ChainTransition, Compensation};
use crate::input::StemInput;
use crate::planar::Planar;
use crate::retire::{Retired, Retirer};

/// A replacement source whose channel layout differs from the one the stem was built for.
///
/// A stem's layout is fixed by its graph declaration (mono or stereo): its chain is compiled for
/// that layout, so a different one needs a new voice, not a source swap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the source has {actual} channel(s) but the stem has {expected}")]
pub(crate) struct ChannelMismatch {
    pub expected: usize,
    pub actual: usize,
}

/// A source that is waiting to crossfade with the current one.
struct SourceSwap {
    input: Box<dyn StemInput>,
    length: u64,
    countdown: u64,
    fade: Option<Crossfade>,
    region: Option<(u64, u64)>,
}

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
    transition: ChainTransition,
    scratch: Planar,
    interleaved: Vec<f32>,
    interleaved_b: Vec<f32>,
    swap: Option<SourceSwap>,
    removing: bool,
    ramp_frames: u32,
    /// The stem was added while playing: its level ramp starts only once the input has
    /// buffered, so it does not fade in while silent and then enter at full level.
    fade_in_pending: bool,
    /// The mix's level gain, kept current while the fade-in ramp is parked at silence.
    level_target: f32,
    /// The peak of what this voice mixed since the last read (post-fader, pre-pan).
    block_peak: (f32, f32),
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
            transition: ChainTransition::new(max_block),
            scratch: Planar::new(max_block),
            interleaved: vec![0.0; max_block * 2],
            interleaved_b: vec![0.0; max_block * 2],
            swap: None,
            removing: false,
            ramp_frames,
            fade_in_pending: false,
            level_target: level_gain(&spec.mix, audible),
            block_peak: (0.0, 0.0),
        }
    }

    pub fn latency(&self) -> u32 {
        self.chain.total_latency()
    }

    /// Latency of the chain's effects alone, without the compensation delay.
    pub fn effect_latency(&self) -> u32 {
        self.chain.latency()
    }

    /// Arms the fade-in from silence to the mix level over `ramp_frames`, so a stem added
    /// while playing fades in instead of clicking. The ramp starts once the input has
    /// buffered [`Self::begin_fade_in_when_ready`]'s `min_frames`: a stream-backed stem
    /// added during playback must not fade in while its stream is still syncing (it would
    /// enter at full level when the first frames arrive).
    #[must_use]
    pub fn with_fade_in(mut self) -> Self {
        self.level = Ramp::new(0.0);
        self.fade_in_pending = true;
        self
    }

    /// Starts the pending fade-in once the input has buffered; true when the fade began.
    /// A stem removed before its fade-in started is swept instead.
    pub fn begin_fade_in_when_ready(&mut self, min_frames: usize) -> bool {
        if self.fade_in_pending && !self.removing && self.ready(min_frames) {
            self.fade_in_pending = false;
            self.level.set_target(self.level_target, self.ramp_frames);
            return true;
        }
        false
    }

    pub fn set_mix(&mut self, mix: &StemMix, audible: bool) {
        self.trim.set_target(trim_gain(mix), self.ramp_frames);
        self.level_target = level_gain(mix, audible);
        if !self.fade_in_pending {
            self.level.set_target(self.level_target, self.ramp_frames);
        }
        self.pan.set_target(mix.pan, self.ramp_frames);
    }

    /// Repositions the stem and clears its effect state (a transport seek).
    pub fn restart(&mut self, start: u64, loop_region: Option<(u64, u64)>) {
        self.reaim(start, loop_region);
        self.chain.reset();
    }

    /// Re-points the stem's input at the transport position with a new loop region; effect
    /// state is untouched, so tails continue.
    pub fn reaim(&mut self, position: u64, loop_region: Option<(u64, u64)>) {
        self.input.restart(position, loop_region);
    }

    pub fn ready(&mut self, min_frames: usize) -> bool {
        self.input.ready(min_frames)
    }

    pub fn set_compensation(&mut self, on: bool) {
        self.compensate = on;
    }

    /// Replaces the chain; the outgoing one is faded out over `frames` and then retired. A
    /// replacement during a running fade waits for it to finish.
    pub fn replace_chain(&mut self, chain: Box<ChainRuntime>, frames: u32, retire: &mut Retirer) {
        self.transition
            .replace(&mut self.chain, chain, frames, retire);
    }

    /// Hands queued parameter changes to the chain without processing a block.
    pub fn flush_params(&mut self) {
        self.transition.flush_params(&mut self.chain);
    }

    /// Changes the latency-compensation delay while keeping the chain's effect state.
    pub fn set_pdc(&mut self, compensation: Compensation, retire: &mut Retirer) {
        self.transition
            .retime(&mut self.chain, compensation, retire);
    }

    /// Hands back `input` if it has the stem's channel layout; otherwise retires it.
    fn accept_input(
        &self,
        input: Box<dyn StemInput>,
        retire: &mut Retirer,
    ) -> Result<Box<dyn StemInput>, ChannelMismatch> {
        let actual = input.channels();
        if actual == self.in_channels {
            return Ok(input);
        }
        retire.retire(Retired::Input(input));
        Err(ChannelMismatch {
            expected: self.in_channels,
            actual,
        })
    }

    /// Replaces the input immediately (nothing is playing, so there is no click to avoid).
    /// An input with another channel layout is rejected and the current one stays.
    pub fn replace_source_now(
        &mut self,
        input: Box<dyn StemInput>,
        length: u64,
        position: u64,
        region: Option<(u64, u64)>,
        retire: &mut Retirer,
    ) -> Result<(), ChannelMismatch> {
        let mut input = self.accept_input(input, retire)?;
        input.restart(position, region.filter(|(_, end)| position < *end));
        let old = std::mem::replace(&mut self.input, input);
        self.length = length;
        retire.retire(Retired::Input(old));
        if let Some(swap) = self.swap.take() {
            retire.retire(Retired::Input(swap.input));
        }
        Ok(())
    }

    /// Prepares a swap that happens `horizon` frames from now, at project position `switch_pos`.
    /// An input with another channel layout is rejected and the pending swap, if any, stays.
    pub fn begin_source_swap(
        &mut self,
        input: Box<dyn StemInput>,
        length: u64,
        switch_pos: u64,
        region: Option<(u64, u64)>,
        horizon: u64,
        retire: &mut Retirer,
    ) -> Result<(), ChannelMismatch> {
        let mut input = self.accept_input(input, retire)?;
        input.restart(switch_pos, region.filter(|(_, end)| switch_pos < *end));
        if let Some(previous) = self.swap.take() {
            retire.retire(Retired::Input(previous.input));
        }
        self.swap = Some(SourceSwap {
            input,
            length,
            countdown: horizon,
            fade: None,
            region,
        });
        Ok(())
    }

    /// Frames until the pending swap is due (only while it has not started fading).
    pub fn swap_countdown(&self) -> Option<u64> {
        self.swap
            .as_ref()
            .filter(|s| s.fade.is_none() && s.countdown > 0)
            .map(|s| s.countdown)
    }

    /// True when the pending swap's moment has come and it has not started fading yet.
    pub fn swap_due(&self) -> bool {
        self.swap
            .as_ref()
            .is_some_and(|s| s.fade.is_none() && s.countdown == 0)
    }

    pub fn swap_ready(&mut self, min_frames: usize) -> bool {
        self.swap
            .as_mut()
            .is_some_and(|s| s.input.ready(min_frames))
    }

    pub fn start_swap_fade(&mut self, frames: u32) {
        if let Some(swap) = self.swap.as_mut() {
            swap.fade = Some(Crossfade::new(FadeShape::EqualPower, frames));
        }
    }

    /// The new input was not ready in time: try again `horizon` frames later at `switch_pos`.
    pub fn postpone_swap(&mut self, switch_pos: u64, horizon: u64) {
        if let Some(swap) = self.swap.as_mut() {
            let region = swap.region.filter(|(_, end)| switch_pos < *end);
            swap.input.restart(switch_pos, region);
            swap.countdown = horizon;
        }
    }

    /// Re-bases a pending source swap after the transport moved: a swap that has not started
    /// fading switches `SWAP_HORIZON` frames after the new position; a crossfade already in
    /// progress restarts the incoming input at the new position so it stays transport-aligned
    /// while the fade finishes.
    pub fn rebase_pending_swap(
        &mut self,
        start: u64,
        switch_pos: u64,
        horizon: u64,
        region: Option<(u64, u64)>,
    ) {
        if let Some(swap) = self.swap.as_mut() {
            if swap.fade.is_some() {
                swap.input
                    .restart(start, region.filter(|(_, end)| start < *end));
            } else {
                // The loop bounds may have changed since the swap was queued.
                swap.region = region;
                self.postpone_swap(switch_pos, horizon);
            }
        }
    }

    /// Counts played frames down towards the swap.
    pub fn consume_swap_time(&mut self, frames: u64) {
        if let Some(swap) = self.swap.as_mut()
            && swap.fade.is_none()
        {
            swap.countdown = swap.countdown.saturating_sub(frames);
        }
    }

    /// Starts fading the stem out; it is removed once silent.
    pub fn mark_removed(&mut self) {
        self.removing = true;
        self.fade_in_pending = false;
        self.level.set_target(0.0, self.ramp_frames);
    }

    pub fn is_removed(&self) -> bool {
        self.removing && self.level.is_idle() && self.level.value() == 0.0
    }

    pub fn is_removing(&self) -> bool {
        self.removing
    }

    /// Whether the current source failed to read and stays silent until it is restarted.
    pub fn has_failed(&self) -> bool {
        self.input.has_failed()
    }

    /// Failed source reads (of the current and a pending source) since the last call.
    pub fn take_read_errors(&mut self) -> u64 {
        self.input.take_read_errors()
            + self
                .swap
                .as_mut()
                .map_or(0, |swap| swap.input.take_read_errors())
    }

    /// The first read error of the current source since the last call, if its input reports one.
    pub fn take_read_failure(&mut self) -> Option<PortError> {
        self.input.take_read_failure()
    }

    /// The peak of what this voice mixed since the last call (post-fader, pre-pan).
    pub fn take_block_peak(&mut self) -> (f32, f32) {
        std::mem::take(&mut self.block_peak)
    }

    /// Mixes `frames` frames into `bus` (which accumulates).
    pub fn process_block(&mut self, frames: usize, bus: &mut Planar, retire: &mut Retirer) {
        let ch = self.in_channels;
        let mut swap_finished = false;
        let got = match self.swap.as_mut() {
            Some(swap) if swap.fade.is_some() => {
                let a = self.input.pull(&mut self.interleaved, frames);
                self.interleaved[a * ch..frames * ch].fill(0.0);
                let b = swap.input.pull(&mut self.interleaved_b, frames);
                self.interleaved_b[b * ch..frames * ch].fill(0.0);
                if let Some(fade) = swap.fade.as_mut() {
                    for i in 0..frames {
                        let (old, new) = fade.next();
                        for c in 0..ch {
                            let k = i * ch + c;
                            self.interleaved[k] =
                                self.interleaved[k] * old + self.interleaved_b[k] * new;
                        }
                    }
                    swap_finished = fade.is_done();
                }
                a.max(b)
            }
            _ => self.input.pull(&mut self.interleaved, frames),
        };
        if swap_finished && let Some(swap) = self.swap.take() {
            let old = std::mem::replace(&mut self.input, swap.input);
            self.length = swap.length;
            retire.retire(Retired::Input(old));
        }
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
        self.transition
            .process(&mut self.chain, &mut self.scratch, frames, retire);
        let out_ch = self.chain.out_channels();
        let ramping = !self.pan.is_idle();
        let (sl, sr) = self.scratch.pair(frames);
        let (bl, br) = bus.pair(frames);
        let fixed_mono = mono_gains(self.pan.value(), self.compensate);
        let fixed_balance = balance_gains(self.pan.value());
        // The peak is taken after the fader and before the pan, so it is the level of the
        // stem itself and not of its place in the stereo image.
        let mut peak = self.block_peak;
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
                peak.0 = peak.0.max(x.abs());
                peak.1 = peak.0;
                bl[i] += x * gl;
                br[i] += x * gr;
            } else {
                let g = if ramping {
                    balance_gains(pan)
                } else {
                    fixed_balance
                };
                let (a, b) = (sl[i] * level, sr[i] * level);
                peak.0 = peak.0.max(a.abs());
                peak.1 = peak.1.max(b.abs());
                bl[i] += a * g.l_from_l + b * g.l_from_r;
                br[i] += b * g.r_from_r + a * g.r_from_l;
            }
        }
        self.block_peak = peak;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::EffectRegistry;
    use crate::input::DirectInput;
    use crate::testing::*;
    use infamous_application::SourceOpener;
    use infamous_domain::{CacheKey, Channels};

    const BLOCK: usize = 64;

    fn input(key: &str, channels: Channels, data: Vec<f32>) -> Box<dyn StemInput> {
        let reader = opener(vec![(key, channels, data)])
            .open(&CacheKey(key.to_owned()))
            .unwrap();
        Box::new(DirectInput::new(reader))
    }

    fn mono_voice(registry: &EffectRegistry, level: f32) -> Voice {
        let spec = stem(1, "a", Channels::Mono, 10_000);
        let chain = ChainRuntime::build(&[], 1, registry, RATE).unwrap();
        Voice::new(
            &spec,
            true,
            input("a", Channels::Mono, vec![level; 10_000]),
            chain,
            false,
            BLOCK,
            240,
        )
    }

    /// Centre pan of a mono stem without compensation: equal power, `cos(pi / 4)` per side.
    const CENTRE: f32 = std::f32::consts::FRAC_1_SQRT_2;

    fn mix_frames(voice: &mut Voice, frames: usize, retire: &mut Retirer) -> Vec<f32> {
        let mut bus = Planar::new(BLOCK);
        bus.clear(frames);
        voice.process_block(frames, &mut bus, retire);
        bus.pair(frames).0.to_vec()
    }

    fn mix(voice: &mut Voice, retire: &mut Retirer) -> Vec<f32> {
        mix_frames(voice, BLOCK, retire)
    }

    #[test]
    fn a_voice_reports_the_peak_of_what_it_mixed_and_resets_on_read() {
        let registry = EffectRegistry::with_builtin();
        let mut voice = mono_voice(&registry, 0.5);
        let mut retire = Retirer::none();
        mix(&mut voice, &mut retire);
        let (l, r) = voice.take_block_peak();
        assert!(l > 0.3 && l <= 0.6, "{l}");
        assert!(r > 0.3 && r <= 0.6, "{r}");
        assert_eq!(voice.take_block_peak(), (0.0, 0.0));
    }

    #[test]
    fn an_immediate_swap_to_another_channel_count_is_rejected() {
        let registry = EffectRegistry::with_builtin();
        let mut voice = mono_voice(&registry, 0.25);
        let mut retire = Retirer::none();
        let stereo = input("b", Channels::Stereo, vec![0.9; 20_000]);
        let result = voice.replace_source_now(stereo, 10_000, 0, None, &mut retire);
        assert_eq!(
            result,
            Err(ChannelMismatch {
                expected: 1,
                actual: 2
            })
        );
        let out = mix(&mut voice, &mut retire);
        assert!(
            out.iter().all(|v| (v - 0.25 * CENTRE).abs() < 1e-6),
            "source kept"
        );
    }

    #[test]
    fn a_crossfaded_swap_to_another_channel_count_is_rejected() {
        let registry = EffectRegistry::with_builtin();
        let mut voice = mono_voice(&registry, 0.25);
        let mut retire = Retirer::none();
        let stereo = input("b", Channels::Stereo, vec![0.9; 20_000]);
        let result = voice.begin_source_swap(stereo, 10_000, 0, None, 0, &mut retire);
        assert_eq!(
            result,
            Err(ChannelMismatch {
                expected: 1,
                actual: 2
            })
        );
        assert!(!voice.swap_due(), "no swap was queued");
    }

    #[test]
    fn a_swap_with_the_same_channel_count_is_accepted() {
        let registry = EffectRegistry::with_builtin();
        let mut voice = mono_voice(&registry, 0.25);
        let mut retire = Retirer::none();
        let mono = input("b", Channels::Mono, vec![0.5; 10_000]);
        assert_eq!(
            voice.replace_source_now(mono, 10_000, 0, None, &mut retire),
            Ok(())
        );
        let out = mix(&mut voice, &mut retire);
        assert!(out.iter().all(|v| (v - 0.5 * CENTRE).abs() < 1e-6));
    }

    fn gain_chain(registry: &EffectRegistry, db: f32) -> Box<ChainRuntime> {
        let slot = infamous_domain::EffectSlot {
            id: infamous_domain::SlotId(1),
            kind: infamous_domain::EffectKind("gain".into()),
            bypassed: false,
            state: None,
            params: std::collections::BTreeMap::from([("db".to_owned(), db)]),
        };
        Box::new(ChainRuntime::build(&[&slot], 1, registry, RATE).unwrap())
    }

    #[test]
    fn two_chain_replacements_one_millisecond_apart_do_not_click() {
        let registry = EffectRegistry::with_builtin();
        let mut voice = mono_voice(&registry, 0.4);
        let mut retire = Retirer::none();
        let mut out = Vec::new();
        for _ in 0..4 {
            out.extend(mix(&mut voice, &mut retire));
        }
        voice.replace_chain(gain_chain(&registry, -12.0), 240, &mut retire);
        out.extend(mix_frames(&mut voice, 48, &mut retire)); // 1 ms at 48 kHz
        voice.replace_chain(gain_chain(&registry, 6.0), 240, &mut retire);
        for _ in 0..12 {
            out.extend(mix(&mut voice, &mut retire));
        }
        let step = out
            .windows(2)
            .fold(0.0_f32, |m, w| m.max((w[1] - w[0]).abs()));
        // A linear 240-frame fade across a gain difference of 1.75 on a 0.4 signal slopes by at
        // most 0.4 * 1.75 / 240 = 0.0029 per sample; a cut fade jumps by more than 0.15.
        assert!(step < 0.004, "step {step}");
    }
}
