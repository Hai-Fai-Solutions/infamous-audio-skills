//! A new project must not inherit the plugin instances of the project it replaces.
//!
//! The slot and stem ids are per-project counters, so two projects collide: both have a
//! `SlotId(1)`. A plugin slot is identified by its id, its kind and its bypass flag — the
//! values it carries belong to the instance that runs. Without being told that a different
//! graph is coming, the engine keeps the running instance of the previous project, and the
//! new project plays with the previous project's parameter values.
//!
//! The CLAP parameters are normalised (0…1), so the values below are positions on the
//! plugin's own scale, not decibels.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use infamous_adapter_engine::{FakeBackend, NativeEngine};
use infamous_application::{Command, CommandHandler, CommandId, Event, SessionHandler};
use infamous_domain::{Channels, SlotId, StemSpec};
use support::{FIXTURE_ID, engine, graph, mono_stem, plugin_slot};

/// The gain of the test fixture, at `value` on its normalised scale.
const A_GAIN: f64 = 0.25;
/// The gain of the second project's fixture.
const B_GAIN: f64 = 0.75;

/// The value of the parameter called `name` in `slot`, as the engine reports it.
fn param_value(
    h: &mut SessionHandler<NativeEngine<FakeBackend>>,
    slot: SlotId,
    name: &str,
) -> (u32, f64) {
    let events = h
        .handle(CommandId(1), &Command::GetEffectParams(slot))
        .expect("the engine answers for the slot");
    let params = events
        .iter()
        .find_map(|event| match event {
            Event::EffectParamsReported { params, .. } => Some(params.clone()),
            _ => None,
        })
        .expect("the engine reported the parameters of the slot");
    let found = params
        .iter()
        .find(|param| param.name == name)
        .unwrap_or_else(|| panic!("the plugin has no parameter called {name}"));
    (found.id, found.value)
}

/// A stem with the test fixture in slot 1, whose gain is `gain`.
fn stem_with_fixture(gain: f64) -> StemSpec {
    let mut stem = mono_stem(1, "a", 10_000, 0.0);
    let mut slot = plugin_slot(1, FIXTURE_ID);
    slot.params.insert("Gain".to_owned(), gain as f32);
    stem.insert_slots = vec![slot];
    stem
}

/// The session opens project A, the user turns the gain down, and project B is opened in
/// its place: B's plugin must be a new instance, built with B's own values.
#[test]
fn a_new_project_does_not_inherit_the_previous_projects_plugin_instance() {
    let backend = FakeBackend::new(vec![48_000], 48_000);
    let engine = engine(vec![("a", Channels::Mono, vec![0.2; 10_000])], &backend);
    let mut h = SessionHandler::new(engine);

    // Project A: the fixture in slot 1.
    h.handle(
        CommandId(1),
        &Command::LoadGraph(graph(vec![stem_with_fixture(B_GAIN)])),
    )
    .expect("the first graph is loaded");

    // The user turns the gain down: the live plugin owns the value from now on.
    let (gain, _) = param_value(&mut h, SlotId(1), "Gain");
    h.handle(
        CommandId(2),
        &Command::SetEffectParam {
            slot: SlotId(1),
            param: gain,
            value: A_GAIN,
        },
    )
    .expect("the parameter is changed");
    backend.drive(64);
    let (_, value) = param_value(&mut h, SlotId(1), "Gain");
    assert_eq!(value, A_GAIN, "the live plugin did not take the value");

    // Project B: the same slot id and the same plugin, but its own gain.
    h.handle(
        CommandId(3),
        &Command::LoadGraph(graph(vec![stem_with_fixture(B_GAIN)])),
    )
    .expect("the second graph is loaded");

    let (_, value) = param_value(&mut h, SlotId(1), "Gain");
    assert_eq!(
        value, B_GAIN,
        "the new project kept the plugin instance of the previous one"
    );
}

/// The plugin instance of the previous project is destroyed, not detached: the engine does
/// not answer for its slot any more, because no instance runs in it.
#[test]
fn the_plugin_of_the_previous_project_is_gone_after_the_switch() {
    let backend = FakeBackend::new(vec![48_000], 48_000);
    let engine = engine(vec![("a", Channels::Mono, vec![0.2; 10_000])], &backend);
    let mut h = SessionHandler::new(engine);

    h.handle(
        CommandId(1),
        &Command::LoadGraph(graph(vec![stem_with_fixture(B_GAIN)])),
    )
    .expect("the first graph is loaded");
    let (gain, _) = param_value(&mut h, SlotId(1), "Gain");
    h.handle(
        CommandId(2),
        &Command::SetEffectParam {
            slot: SlotId(1),
            param: gain,
            value: A_GAIN,
        },
    )
    .expect("the parameter is changed");

    // The new project's graph has no plugin in slot 1 at all.
    let mut stem = mono_stem(1, "a", 10_000, 0.0);
    stem.insert_slots = vec![];
    h.handle(CommandId(3), &Command::LoadGraph(graph(vec![stem])))
        .expect("the second graph is loaded");

    assert!(
        h.handle(CommandId(4), &Command::GetEffectParams(SlotId(1)))
            .is_err(),
        "the engine still answers for the slot of the previous project"
    );
}

/// The parameter of the plugin is reported with the value the new project holds, not with
/// the one the previous project set.
#[test]
fn the_reported_parameters_are_the_new_projects_own() {
    let backend = FakeBackend::new(vec![48_000], 48_000);
    let engine = engine(vec![("a", Channels::Mono, vec![0.2; 10_000])], &backend);
    let mut h = SessionHandler::new(engine);

    h.handle(
        CommandId(1),
        &Command::LoadGraph(graph(vec![stem_with_fixture(B_GAIN)])),
    )
    .expect("the first graph is loaded");
    let (gain, value) = param_value(&mut h, SlotId(1), "Gain");
    assert_eq!(
        value, B_GAIN,
        "the first project did not build its own plugin"
    );

    h.handle(
        CommandId(2),
        &Command::SetEffectParam {
            slot: SlotId(1),
            param: gain,
            value: A_GAIN,
        },
    )
    .expect("the parameter is changed");

    h.handle(
        CommandId(3),
        &Command::LoadGraph(graph(vec![stem_with_fixture(B_GAIN)])),
    )
    .expect("the second graph is loaded");
    let (_, value) = param_value(&mut h, SlotId(1), "Gain");
    assert_eq!(
        value, B_GAIN,
        "the new project kept the value the previous project set"
    );
}
