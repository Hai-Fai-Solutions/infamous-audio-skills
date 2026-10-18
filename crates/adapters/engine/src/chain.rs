//! A compiled effect chain with channel handling and latency compensation.

use infamous_domain::EffectSlot;
use infamous_dsp::{AudioEffect, ChannelSupport, Crossfade, DelayLine, FadeShape};
use infamous_units::SampleRate;

use crate::effect_control::ControlSink;
use crate::planar::Planar;
use crate::registry::{CompileError, EffectRegistry};
use crate::retire::{Retired, Retirer};

struct Stage {
    copies: Vec<Box<dyn AudioEffect>>,
    widen_before: bool,
    channels: usize,
}

/// The delay that lines a chain up with the stem of the longest latency, built off the audio
/// thread so that it can be swapped in while playing.
pub(crate) struct Compensation(Vec<DelayLine>);

impl Compensation {
    /// A delay of `frames` for each channel of a stereo chain (a mono chain uses the first).
    pub fn new(frames: u32) -> Self {
        if frames == 0 {
            return Self(Vec::new());
        }
        Self((0..2).map(|_| DelayLine::new(frames as usize)).collect())
    }

    fn frames(&self) -> u32 {
        self.0.first().map_or(0, |line| line.delay() as u32)
    }

    fn continue_from(&mut self, previous: &Self) {
        for (line, earlier) in self.0.iter_mut().zip(&previous.0) {
            line.continue_from(earlier);
        }
    }

    fn reset(&mut self) {
        for line in &mut self.0 {
            line.reset();
        }
    }
}

/// The effects of one chain, ready to run on the audio thread.
pub(crate) struct ChainRuntime {
    stages: Vec<Stage>,
    out_channels: usize,
    latency: u32,
    delay: Compensation,
}

impl ChainRuntime {
    /// Instantiates the non-bypassed slots for a signal with `in_channels` channels; the
    /// controls of plugin effects are dropped.
    #[cfg(test)]
    pub fn build(
        slots: &[&EffectSlot],
        in_channels: usize,
        registry: &EffectRegistry,
        rate: SampleRate,
    ) -> Result<Self, CompileError> {
        Self::build_collecting(slots, in_channels, registry, rate, &ControlSink::default())
    }

    /// Like [`ChainRuntime::build`], and hands the main-thread controls of plugin effects to
    /// `controls`.
    pub fn build_collecting(
        slots: &[&EffectSlot],
        in_channels: usize,
        registry: &EffectRegistry,
        rate: SampleRate,
        controls: &ControlSink,
    ) -> Result<Self, CompileError> {
        let mut channels = in_channels;
        let mut latency = 0;
        let mut stages = Vec::new();
        for slot in slots.iter().filter(|s| !s.bypassed) {
            let created = registry.create(slot, rate, channels)?;
            let first = created.effect;
            if let Some(control) = created.control {
                controls.push(slot.id, control);
            }
            let support = first.channel_support();
            latency += first.latency();
            let (copies, widen_before) = match support {
                ChannelSupport::Either => (vec![first], false),
                ChannelSupport::StereoOnly => {
                    let widen = channels == 1;
                    channels = 2;
                    (vec![first], widen)
                }
                ChannelSupport::MonoOnly if channels == 1 => (vec![first], false),
                ChannelSupport::MonoOnly => {
                    let second = registry.create(slot, rate, channels)?;
                    if let Some(control) = second.control {
                        controls.push(slot.id, control);
                    }
                    (vec![first, second.effect], false)
                }
            };
            stages.push(Stage {
                copies,
                widen_before,
                channels,
            });
        }
        Ok(Self {
            stages,
            out_channels: channels,
            latency,
            delay: Compensation::new(0),
        })
    }

    /// Adds a fixed delay after the chain so that stems with less latency stay aligned.
    pub fn set_pdc(&mut self, frames: u32) {
        self.delay = Compensation::new(frames);
    }

    /// Swaps in a new compensation delay that carries on the delayed signal, keeping the
    /// effects' state; returns the previous one to be dropped off the audio thread.
    pub fn swap_compensation(&mut self, mut next: Compensation) -> Compensation {
        next.continue_from(&self.delay);
        std::mem::replace(&mut self.delay, next)
    }

    /// Latency of the effects.
    pub fn latency(&self) -> u32 {
        self.latency
    }

    /// Effects latency plus compensation delay.
    pub fn total_latency(&self) -> u32 {
        self.latency + self.delay.frames()
    }

    /// Channel count after the chain.
    pub fn out_channels(&self) -> usize {
        self.out_channels
    }

    /// Clears the state of every effect and delay.
    pub fn reset(&mut self) {
        for stage in &mut self.stages {
            for effect in &mut stage.copies {
                effect.reset();
            }
        }
        self.delay.reset();
    }

    /// Hands queued parameter changes to every effect copy without running a block.
    pub fn flush_params(&mut self) {
        for stage in &mut self.stages {
            for effect in &mut stage.copies {
                effect.flush_params();
            }
        }
    }

    /// Runs the chain in place on the first `frames` frames of `buf`.
    pub fn process(&mut self, buf: &mut Planar, frames: usize) {
        for stage in &mut self.stages {
            let (a, b) = buf.pair(frames);
            if stage.widen_before {
                b.copy_from_slice(a);
            }
            match stage.copies.as_mut_slice() {
                [one] if stage.channels == 2 => one.process(&mut [&mut *a, &mut *b]),
                [one] => one.process(&mut [&mut *a]),
                [first, second] => {
                    first.process(&mut [&mut *a]);
                    second.process(&mut [&mut *b]);
                }
                _ => {}
            }
        }
        if let [left, right] = self.delay.0.as_mut_slice() {
            let (a, b) = buf.pair(frames);
            left.process(a);
            if self.out_channels == 2 {
                right.process(b);
            }
        }
    }
}

/// An outgoing chain that is faded out while its replacement fades in.
pub(crate) struct ChainFade {
    pub old: Box<ChainRuntime>,
    fade: Crossfade,
}

impl ChainFade {
    pub fn new(old: Box<ChainRuntime>, frames: u32) -> Self {
        Self {
            old,
            fade: Crossfade::new(FadeShape::Linear, frames),
        }
    }

    /// Blends `old_out` (output of the outgoing chain) and `new_out` into `new_out`.
    pub fn blend(
        &mut self,
        old_out: &mut Planar,
        new_out: &mut Planar,
        new_channels: usize,
        frames: usize,
    ) {
        let old_channels = self.old.out_channels();
        let (ol, or) = old_out.pair(frames);
        let (nl, nr) = new_out.pair(frames);
        if old_channels == 1 {
            or.copy_from_slice(ol);
        }
        if new_channels == 1 {
            nr.copy_from_slice(nl);
        }
        for i in 0..frames {
            let (go, gn) = self.fade.next();
            nl[i] = ol[i] * go + nl[i] * gn;
            nr[i] = or[i] * go + nr[i] * gn;
        }
    }

    pub fn is_done(&self) -> bool {
        self.fade.is_done()
    }
}

/// Runs a chain and, while one is being replaced, the outgoing chain faded against it.
///
/// A fade is never cut: a replacement that arrives while one is in flight waits (a newer one
/// supersedes an older waiting one, which was never audible) and fades in once the running fade
/// has finished, so the output stays continuous however fast chains are replaced.
pub(crate) struct ChainTransition {
    fading: Option<ChainFade>,
    queued: Option<(Box<ChainRuntime>, u32)>,
    fade_buf: Planar,
}

impl ChainTransition {
    pub fn new(max_block: usize) -> Self {
        Self {
            fading: None,
            queued: None,
            fade_buf: Planar::new(max_block),
        }
    }

    /// Makes `chain` the current one, fading the outgoing chain out over `frames`.
    pub fn replace(
        &mut self,
        current: &mut Box<ChainRuntime>,
        chain: Box<ChainRuntime>,
        frames: u32,
        retire: &mut Retirer,
    ) {
        if self.fading.is_some() {
            if let Some((superseded, _)) = self.queued.replace((chain, frames)) {
                retire.retire(Retired::Chain(superseded));
            }
        } else {
            let old = std::mem::replace(current, chain);
            self.fading = Some(ChainFade::new(old, frames));
        }
    }

    /// Gives the chain that is, or is about to be, current a new compensation delay and retires
    /// the old one. A chain waiting for the running fade to end gets it, since it replaces
    /// `current` shortly.
    pub fn retime(
        &mut self,
        current: &mut Box<ChainRuntime>,
        compensation: Compensation,
        retire: &mut Retirer,
    ) {
        let target = match self.queued.as_mut() {
            Some((queued, _)) => queued,
            None => current,
        };
        retire.retire(Retired::Compensation(
            target.swap_compensation(compensation),
        ));
    }

    /// Hands queued changes to the current chain and, while one is being replaced, also to
    /// the outgoing chain — exactly the two chains `process` runs.
    pub fn flush_params(&mut self, current: &mut Box<ChainRuntime>) {
        current.flush_params();
        if let Some(fade) = self.fading.as_mut() {
            fade.old.flush_params();
        }
    }

    /// Runs `current` (and the outgoing chain while fading) in place on `frames` frames of `buf`.
    pub fn process(
        &mut self,
        current: &mut Box<ChainRuntime>,
        buf: &mut Planar,
        frames: usize,
        retire: &mut Retirer,
    ) {
        let Some(fade) = self.fading.as_mut() else {
            current.process(buf, frames);
            return;
        };
        self.fade_buf.copy_from(buf, frames);
        fade.old.process(&mut self.fade_buf, frames);
        current.process(buf, frames);
        fade.blend(&mut self.fade_buf, buf, current.out_channels(), frames);
        if fade.is_done()
            && let Some(done) = self.fading.take()
        {
            // The outgoing chain's gain is zero now.
            retire.retire(Retired::Chain(done.old));
            if let Some((next, frames)) = self.queued.take() {
                self.replace(current, next, frames, retire);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_domain::{EffectKind, SlotId};
    use infamous_dsp::{AudioEffect, ChannelSupport};
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Latent(u32, infamous_dsp::DelayLine);
    impl AudioEffect for Latent {
        fn channel_support(&self) -> ChannelSupport {
            ChannelSupport::Either
        }
        fn latency(&self) -> u32 {
            self.0
        }
        fn reset(&mut self) {
            self.1.reset();
        }
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            for c in channels.iter_mut() {
                self.1.process(c);
            }
        }
    }

    struct Negate;
    impl AudioEffect for Negate {
        fn channel_support(&self) -> ChannelSupport {
            ChannelSupport::StereoOnly
        }
        fn reset(&mut self) {}
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            // Right becomes the inverted left: obviously stereo.
            let (l, r) = channels.split_at_mut(1);
            for (a, b) in l[0].iter().zip(r[0].iter_mut()) {
                *b = -*a;
            }
        }
    }

    struct MonoCounter(Arc<AtomicUsize>);
    impl AudioEffect for MonoCounter {
        fn channel_support(&self) -> ChannelSupport {
            ChannelSupport::MonoOnly
        }
        fn reset(&mut self) {}
        fn process(&mut self, channels: &mut [&mut [f32]]) {
            assert_eq!(channels.len(), 1);
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn slot(id: u32, kind: &str) -> EffectSlot {
        EffectSlot {
            id: SlotId(id),
            kind: EffectKind(kind.into()),
            bypassed: false,
            state: None,
            params: BTreeMap::new(),
        }
    }

    fn registry(counter: Arc<AtomicUsize>) -> EffectRegistry {
        let mut r = EffectRegistry::with_builtin();
        r.register(
            "latent10",
            Box::new(|_, _| Ok(Box::new(Latent(10, infamous_dsp::DelayLine::new(10))))),
        );
        r.register("negate", Box::new(|_, _| Ok(Box::new(Negate))));
        r.register(
            "monocount",
            Box::new(move |_, _| Ok(Box::new(MonoCounter(Arc::clone(&counter))))),
        );
        r
    }

    const RATE: SampleRate = SampleRate(48_000);

    #[test]
    fn latency_adds_up_and_pdc_delays_the_signal() {
        let reg = registry(Arc::default());
        let slots = [slot(1, "latent10"), slot(2, "latent10")];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        let mut chain = ChainRuntime::build(&refs, 1, &reg, RATE).unwrap();
        assert_eq!(chain.latency(), 20);
        chain.set_pdc(5);
        assert_eq!(chain.total_latency(), 25);
        let mut buf = Planar::new(64);
        buf.pair(64).0[0] = 1.0;
        chain.process(&mut buf, 64);
        let (l, _) = buf.pair(64);
        assert_eq!(l.iter().position(|v| *v == 1.0), Some(25));
    }

    fn compensated(reg: &EffectRegistry, frames: u32) -> Box<ChainRuntime> {
        let mut chain = ChainRuntime::build(&[], 1, reg, RATE).unwrap();
        chain.set_pdc(frames);
        Box::new(chain)
    }

    #[test]
    fn a_compensation_change_reaches_the_chain_that_is_about_to_replace_the_current_one() {
        let reg = registry(Arc::default());
        let mut retirer = Retirer::none();
        let mut current = compensated(&reg, 0);
        let mut transition = ChainTransition::new(64);
        // One fade is running and a second chain waits behind it.
        transition.replace(&mut current, compensated(&reg, 0), 64, &mut retirer);
        transition.replace(&mut current, compensated(&reg, 0), 64, &mut retirer);

        transition.retime(&mut current, Compensation::new(7), &mut retirer);
        assert_eq!(
            current.total_latency(),
            0,
            "the running chain is on its way out"
        );

        let mut buf = Planar::new(64);
        for _ in 0..4 {
            transition.process(&mut current, &mut buf, 64, &mut retirer);
        }
        assert_eq!(current.total_latency(), 7);
    }

    #[test]
    fn a_compensation_change_without_a_waiting_chain_applies_to_the_current_one() {
        let reg = registry(Arc::default());
        let mut retirer = Retirer::none();
        let mut current = compensated(&reg, 3);
        let mut transition = ChainTransition::new(64);
        transition.retime(&mut current, Compensation::new(9), &mut retirer);
        assert_eq!(current.total_latency(), 9);
    }

    #[test]
    fn stereo_only_effects_widen_a_mono_chain() {
        let reg = registry(Arc::default());
        let slots = [slot(1, "negate")];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        let mut chain = ChainRuntime::build(&refs, 1, &reg, RATE).unwrap();
        assert_eq!(chain.out_channels(), 2);
        let mut buf = Planar::new(8);
        buf.pair(8).0.fill(0.5);
        chain.process(&mut buf, 8);
        let (l, r) = buf.pair(8);
        assert_eq!((l[3], r[3]), (0.5, -0.5));
    }

    #[test]
    fn mono_only_effects_run_once_per_channel_on_stereo() {
        let counter = Arc::new(AtomicUsize::new(0));
        let reg = registry(Arc::clone(&counter));
        let slots = [slot(1, "monocount")];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        let mut chain = ChainRuntime::build(&refs, 2, &reg, RATE).unwrap();
        let mut buf = Planar::new(16);
        chain.process(&mut buf, 16);
        assert_eq!(counter.load(Ordering::Relaxed), 2);
        assert_eq!(chain.out_channels(), 2);
    }

    #[test]
    fn bypassed_slots_are_skipped_and_unknown_kinds_fail() {
        let reg = registry(Arc::default());
        let mut bypassed = slot(1, "latent10");
        bypassed.bypassed = true;
        let slots = [bypassed];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        let chain = ChainRuntime::build(&refs, 1, &reg, RATE).unwrap();
        assert_eq!(chain.latency(), 0);

        let slots = [slot(2, "missing")];
        let refs: Vec<&EffectSlot> = slots.iter().collect();
        assert!(matches!(
            ChainRuntime::build(&refs, 1, &reg, RATE),
            Err(CompileError::UnknownEffect(kind)) if kind == "missing"
        ));
    }

    struct Resolver;

    struct NoControl;

    impl crate::effect_control::EffectControl for NoControl {
        fn available(&self) -> bool {
            true
        }
        fn name(&self) -> String {
            "stub".into()
        }
        fn latency(&self) -> u32 {
            0
        }
        fn params(&mut self) -> Vec<infamous_application::EffectParam> {
            Vec::new()
        }
        fn check_param(
            &mut self,
            _id: u32,
            _value: f64,
        ) -> Result<(), crate::effect_control::ControlError> {
            Err(crate::effect_control::ControlError("no params".into()))
        }
        fn set_param(
            &mut self,
            _id: u32,
            _value: f64,
        ) -> Result<infamous_application::EffectParam, crate::effect_control::ControlError>
        {
            Err(crate::effect_control::ControlError("no params".into()))
        }
        fn save_state(&mut self) -> Result<Vec<u8>, crate::effect_control::ControlError> {
            Ok(Vec::new())
        }
        fn poll(&mut self) -> Vec<crate::effect_control::ControlEvent> {
            Vec::new()
        }
    }

    impl crate::registry::EffectResolver for Resolver {
        fn create(
            &self,
            _request: &crate::registry::CreateRequest<'_>,
        ) -> Result<crate::registry::CreatedEffect, String> {
            Ok(crate::registry::CreatedEffect {
                effect: Box::new(infamous_dsp::GainEffect::new(infamous_units::Db(0.0))),
                control: Some(Box::new(NoControl)),
            })
        }
    }

    #[test]
    fn building_a_chain_collects_the_controls_by_slot() {
        let mut reg = EffectRegistry::with_builtin();
        reg.register_resolver("clap:", std::sync::Arc::new(Resolver));
        let plugin = slot(7, "clap:x");
        let builtin = slot(8, "gain");
        let sink = ControlSink::default();
        let refs = [&plugin, &builtin];
        ChainRuntime::build_collecting(&refs, 1, &reg, RATE, &sink).unwrap();
        let controls = sink.take();
        assert_eq!(controls.len(), 1);
        assert!(controls.contains_key(&infamous_domain::SlotId(7)));
    }
}
