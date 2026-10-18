//! Turns a `GraphSpec` into voices and a master.

use infamous_domain::{EffectSlot, GraphSpec, StemSpec};
use infamous_dsp::TruePeakLimiter;

use crate::chain::{ChainRuntime, ChainTransition};
use crate::core::MasterRuntime;
use crate::effect_control::ControlSink;
use crate::input::StemInput;
use crate::registry::{CompileError, EffectRegistry};
use crate::voice::Voice;

/// Limiter settings of the safety stage.
pub(crate) const LIMITER_LOOKAHEAD_MS: f32 = 1.0;
pub(crate) const LIMITER_RELEASE_MS: f32 = 100.0;

pub(crate) struct CompileContext<'a> {
    pub registry: &'a EffectRegistry,
    pub max_block: usize,
    pub ramp_frames: u32,
    /// Receives the main-thread controls of the plugin effects that get created.
    pub controls: ControlSink,
}

/// Effects chain of a stem: input slots followed by insert slots.
pub(crate) fn stem_chain(
    stem: &StemSpec,
    ctx: &CompileContext<'_>,
    rate: infamous_units::SampleRate,
) -> Result<ChainRuntime, CompileError> {
    let slots: Vec<&EffectSlot> = stem
        .input_slots
        .iter()
        .chain(stem.insert_slots.iter())
        .collect();
    ChainRuntime::build_collecting(
        &slots,
        stem.channels.count(),
        ctx.registry,
        rate,
        &ctx.controls,
    )
}

/// Opens the input of one stem (a stream for live playback, a direct reader for offline render).
pub(crate) type MakeInput<'a> =
    dyn FnMut(&StemSpec) -> Result<Box<dyn StemInput>, CompileError> + 'a;

/// Builds every voice; latency compensation is applied so all stems stay aligned.
#[allow(clippy::vec_box)] // boxed on purpose, see `RealtimeCore::voices`
pub(crate) fn build_voices(
    spec: &GraphSpec,
    ctx: &CompileContext<'_>,
    make_input: &mut MakeInput<'_>,
) -> Result<Vec<Box<Voice>>, CompileError> {
    spec.validate()?;
    let any_solo = spec.any_solo();
    let mut chains = Vec::with_capacity(spec.stems.len());
    for stem in &spec.stems {
        chains.push(stem_chain(stem, ctx, spec.sample_rate)?);
    }
    let longest = chains.iter().map(ChainRuntime::latency).max().unwrap_or(0);
    let mut voices = Vec::with_capacity(spec.stems.len());
    for (stem, mut chain) in spec.stems.iter().zip(chains) {
        chain.set_pdc(longest - chain.latency());
        let input = make_input(stem)?;
        voices.push(Box::new(Voice::new(
            stem,
            stem.mix.audible(any_solo),
            input,
            chain,
            spec.mono_pan_compensation,
            ctx.max_block,
            ctx.ramp_frames,
        )));
    }
    Ok(voices)
}

/// Builds the master chain and, for live playback, the safety limiter.
pub(crate) fn build_master(
    spec: &GraphSpec,
    ctx: &CompileContext<'_>,
    with_limiter: bool,
) -> Result<MasterRuntime, CompileError> {
    let slots: Vec<&EffectSlot> = spec.master.slots.iter().collect();
    let chain =
        ChainRuntime::build_collecting(&slots, 2, ctx.registry, spec.sample_rate, &ctx.controls)?;
    let limiter = with_limiter.then(|| {
        let mut limiter = TruePeakLimiter::new(
            spec.sample_rate,
            2,
            spec.master.ceiling,
            LIMITER_LOOKAHEAD_MS,
            LIMITER_RELEASE_MS,
        );
        limiter.set_enabled(spec.master.safety_limiter);
        limiter
    });
    Ok(MasterRuntime {
        chain: Box::new(chain),
        limiter,
        transition: ChainTransition::new(ctx.max_block),
    })
}
