# Task 31 — Effect rack and the generic parameter panel

> Task 31 of the app shell plan. Read [`shared-constraints.md`](shared-constraints.md) and
> `api-inventory.md` first.
>
> **Depends on:** Task 28 · **Can run in parallel with:** 33, 36 · **Shared files (append conflicts possible):** desktop hot spots (lib.rs, ui/mod.rs, ui/state.rs, ui/toolbar.rs, shortcuts.rs, assets/shell.css); pump.rs

The bottom region. For the selected stem (or the master when none is selected) it lists the insert
chain with bypass, move and remove buttons, offers "+ add effect" for every **enabled** plugin, and shows
the generic parameter panel (`param_panel` from ui-kit) of the selected slot. This is where the
compressor is used live (the milestone's headline). Plugin-specific editor windows are out of scope (spec).

Rules:

- Only plugins whose catalog status is `Enabled` are offered. A slot whose plugin is not enabled shows
  "<id> (missing)" and no parameter panel; its state is kept (sub-project 2 D4).
- Selecting a slot sends `Command::GetEffectParams(slot)`; the answer lands in `AppModel.effect_params`. If the
  engine refuses (placeholder slot), the status line says so and the panel shows "No parameters".
- Parameters are built from the plugin's own metadata: stepped integer parameters with up to 32 steps
  become stepped dials, a stepped 0/1 parameter becomes a toggle, everything else a linear slider. The
  plugin's own value text (`"-18.0 dB"`) cannot be shown by ui-kit's formats, so the slider shows the
  plain number with a precision from the range (≥100 → 0, ≥10 → 1, else 2 decimals). Recorded as a
  follow-up in the review.
- Parameter changes use gesture bindings, so a drag is one undo step (Task 8).

**Files:**
- Create: `apps/desktop/src/rack.rs` (headless), `apps/desktop/src/ui/rack.rs` (gui)
- Modify: `apps/desktop/src/{lib.rs,pump.rs}`, `apps/desktop/src/ui/{mod.rs,state.rs}`, `apps/desktop/assets/shell.css`

**Interfaces:**
- Consumes: `AppModel` (`stems`, `master`, `plugins`, `effect_params`, `selected_*`), `EffectParam::slot_key`,
  `Command::{AddEffect,RemoveEffect,MoveEffect,SetEffectBypass,SetEffectParam,GetEffectParams}`, ui-kit
  `ParamMeta::{continuous,stepped,toggle}`, `Steps`, `ValueRange`, `ValueFormat`, `param_panel`, `ErrorHandler`.
- Produces (`infamous_desktop::rack`):
  - `RackTarget::{Master, Stem(StemId)}`; `rack_target(model: &AppModel) -> RackTarget` (selected stem if it still exists, else master);
    `target_title(model: &AppModel, target: RackTarget) -> String`.
  - `EffectChoice { pub kind: EffectKind, pub title: String }`; `available_effects(model: &AppModel) -> Vec<EffectChoice>` (enabled plugins, sorted by title).
  - `SlotRow { pub id: SlotId, pub title: String, pub bypassed: bool, pub missing: bool, pub can_move_up: bool, pub can_move_down: bool }`;
    `rack_rows(model: &AppModel, target: RackTarget) -> Vec<SlotRow>`; `find_row(model, target, slot) -> Option<SlotRow>`.
  - `add_effect(target: RackTarget, choice: &EffectChoice) -> Command` (insert chain, appended; master → `ChainTarget::Master`);
    `move_up(row_index: usize, rows: &[SlotRow]) -> Option<Command>`, `move_down(..)`, `move_slot(model, target, slot, up)`,
    `toggle_bypass(row: &SlotRow) -> Command`, `remove_effect(row: &SlotRow) -> Command`.
  - `trait EffectIo { fn send(&self, Command) -> bool; fn param_value(&self, slot: SlotId, id: u32) -> Option<f64>; }`.
  - `EffectParamBinding::new(slot: SlotId, param: &EffectParam, io: Rc<dyn EffectIo>) -> Result<Self, MetaError>` (`ParamBinding`);
    `param_bindings(slot: SlotId, params: &[EffectParam], io: &Rc<dyn EffectIo>) -> Vec<Rc<dyn ParamBinding>>`.
  - `Pump::run_with_events(&mut self, Command) -> Option<Vec<Event>>` (`run` becomes a thin wrapper).

> **Deviations from the plan's first draft** (the plan was wrong; the code is right):
> `ParamMeta` has **private** fields, so the metadata is read through `id()`, `name()`, `kind()`,
> `range()`, `default_plain()` and `format()` — `meta().name` does not exist. `ParamMeta::{continuous,stepped,toggle}`
> return `Result<ParamMeta, MetaError>`, so `EffectParamBinding::new` is fallible too (a parameter whose
> metadata cannot be described is refused, exactly like the mixer's bindings). The binding keeps an
> **optimistic copy** of the value it wrote, so it satisfies the ui-kit's read-your-writes contract
> (`ui_kit::binding::conformance::check`).

- [x] **Step 1: Write the failing tests**

`rack.rs`, tests only:

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use infamous_application::{Event, PluginInfo, PluginOrigin, PluginStatus};
    use infamous_domain::{PluginId, Project, ProjectName, StemSource};
    use infamous_units::SampleRate;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::path::PathBuf;

    fn info(id: &str, name: &str, status: PluginStatus) -> PluginInfo {
        PluginInfo {
            id: PluginId(id.into()),
            name: name.into(),
            vendor: "v".into(),
            version: "1".into(),
            description: None,
            features: vec![],
            origin: PluginOrigin::FirstParty,
            status,
            update_available: None,
        }
    }

    fn model() -> AppModel {
        let mut p = Project::new(ProjectName::new("S").unwrap(), SampleRate(48_000));
        let s = p.add_stem("kick".into(), StemSource::default()).unwrap();
        let t = infamous_domain::ChainTarget::Stem(s, infamous_domain::ChainSection::Insert);
        p.add_slot(t, EffectKind("clap:a".into()), None).unwrap();
        p.add_slot(t, EffectKind("clap:b".into()), None).unwrap();
        p.add_slot(infamous_domain::ChainTarget::Master, EffectKind("gain".into()), None).unwrap();
        let mut m = AppModel::new(Default::default());
        m.apply(&Event::PluginsListed(vec![
            info("a", "Alpha", PluginStatus::Enabled),
            info("b", "Beta", PluginStatus::Disabled),
            info("c", "Charlie", PluginStatus::Enabled),
            info("z", "Zed", PluginStatus::Available),
        ]));
        m.apply(&Event::ProjectOpened {
            project: Box::new(p),
            path: PathBuf::from("/m"),
            read_only: false,
        });
        m
    }

    #[test]
    fn only_enabled_plugins_are_offered_sorted_by_name() {
        let titles: Vec<_> = available_effects(&model()).into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Alpha", "Charlie"]);
        assert_eq!(available_effects(&model())[0].kind, EffectKind("clap:a".into()));
    }

    #[test]
    fn the_target_is_the_selected_stem_or_the_master() {
        let mut m = model();
        assert_eq!(rack_target(&m), RackTarget::Master);
        m.select_stem(Some(StemId(1)));
        assert_eq!(rack_target(&m), RackTarget::Stem(StemId(1)));
        m.select_stem(Some(StemId(9)));
        assert_eq!(rack_target(&m), RackTarget::Master);
    }

    #[test]
    fn the_target_is_called_by_its_name() {
        let mut m = model();
        assert_eq!(target_title(&m, RackTarget::Master), "Master");
        m.select_stem(Some(StemId(1)));
        assert_eq!(target_title(&m, RackTarget::Stem(StemId(1))), "kick");
    }

    #[test]
    fn a_slot_is_found_in_the_chain_it_belongs_to() {
        let m = model();
        let rows = rack_rows(&m, RackTarget::Stem(StemId(1)));
        assert_eq!(
            find_row(&m, RackTarget::Stem(StemId(1)), rows[1].id).map(|r| r.title),
            Some("Beta".to_owned())
        );
        assert_eq!(find_row(&m, RackTarget::Master, rows[1].id), None);
    }

    #[test]
    fn a_slot_moves_up_and_down_in_its_own_chain() {
        let m = model();
        let rows = rack_rows(&m, RackTarget::Stem(StemId(1)));
        assert_eq!(
            move_slot(&m, RackTarget::Stem(StemId(1)), rows[1].id, true),
            Some(Command::MoveEffect { slot: rows[1].id, index: 0 })
        );
        assert_eq!(move_slot(&m, RackTarget::Stem(StemId(1)), rows[1].id, false), None);
        assert_eq!(move_slot(&m, RackTarget::Stem(StemId(1)), SlotId(99), true), None);
    }

    #[test]
    fn rows_show_titles_missing_flags_and_move_limits() {
        let m = model();
        let rows = rack_rows(&m, RackTarget::Stem(StemId(1)));
        assert_eq!(
            rows.iter().map(|r| (r.title.as_str(), r.missing, r.can_move_up, r.can_move_down)).collect::<Vec<_>>(),
            [
                ("Alpha", false, false, true),
                ("Beta", true, true, false), // Beta is disabled: still named, flagged missing
            ]
        );
        let master = rack_rows(&m, RackTarget::Master);
        assert_eq!(master.len(), 1);
        assert_eq!(master[0].title, "gain");
    }

    #[test]
    fn commands_for_the_buttons() {
        let m = model();
        let rows = rack_rows(&m, RackTarget::Stem(StemId(1)));
        let alpha = &available_effects(&m)[0];
        assert_eq!(
            add_effect(RackTarget::Stem(StemId(1)), alpha),
            Command::AddEffect { target: infamous_domain::ChainTarget::Stem(StemId(1), infamous_domain::ChainSection::Insert), kind: alpha.kind.clone(), index: None }
        );
        assert_eq!(add_effect(RackTarget::Master, alpha), Command::AddEffect { target: infamous_domain::ChainTarget::Master, kind: alpha.kind.clone(), index: None });
        assert_eq!(move_up(0, &rows), None);
        assert_eq!(move_up(1, &rows), Some(Command::MoveEffect { slot: rows[1].id, index: 0 }));
        assert_eq!(move_down(0, &rows), Some(Command::MoveEffect { slot: rows[0].id, index: 1 }));
        assert_eq!(move_down(1, &rows), None);
        assert_eq!(toggle_bypass(&rows[0]), Command::SetEffectBypass { slot: rows[0].id, bypassed: true });
        assert_eq!(remove_effect(&rows[0]), Command::RemoveEffect(rows[0].id));
    }

    struct Io { sent: RefCell<Vec<Command>>, values: HashMap<(SlotId, u32), f64>, accept: bool }
    impl EffectIo for Io {
        fn send(&self, c: Command) -> bool { self.sent.borrow_mut().push(c); self.accept }
        fn param_value(&self, slot: SlotId, id: u32) -> Option<f64> { self.values.get(&(slot, id)).copied() }
    }
    fn io(values: &[((u32, u32), f64)]) -> Rc<Io> {
        Rc::new(Io { sent: RefCell::default(), values: values.iter().map(|((s, p), v)| ((SlotId(*s), *p), *v)).collect(), accept: true })
    }

    fn param(id: u32, name: &str, module: &str, min: f64, max: f64, default: f64, stepped: bool) -> EffectParam {
        EffectParam { id, name: name.into(), module: module.into(), min, max, default, value: default, text: String::new(), stepped }
    }

    #[test]
    fn a_continuous_parameter_maps_its_own_range_and_sends_set_effect_param() {
        let io = io(&[((1, 7), -30.0)]);
        let p = param(7, "Threshold", "", -60.0, 0.0, -18.0, false);
        let b = EffectParamBinding::new(SlotId(1), &p, io.clone()).unwrap();
        assert_eq!(b.meta().name(), "Threshold");
        assert!((b.normalized().get() - 0.5).abs() < 1e-6);
        b.set_normalized(Normalized::new(0.25)).unwrap();
        assert_eq!(io.sent.borrow()[0], Command::SetEffectParam { slot: SlotId(1), param: 7, value: -45.0 });
        let unknown = EffectParamBinding::new(SlotId(1), &param(8, "X", "", 0.0, 1.0, 0.5, false), io.clone()).unwrap();
        assert_eq!(unknown.normalized().get(), 0.5, "a value the model does not know yet reads as the default");
    }

    #[test]
    fn the_module_is_part_of_the_displayed_name() {
        let p = param(1, "Amount", "Envelope", 0.0, 1.0, 0.0, false);
        let b = EffectParamBinding::new(SlotId(1), &p, io(&[])).unwrap();
        assert_eq!(b.meta().name(), "Envelope / Amount");
    }

    #[test]
    fn stepped_parameters_become_steps_toggles_or_sliders() {
        use infamous_ui_kit::binding::ParamKind;
        let steps = param(1, "Ratio", "", 1.0, 4.0, 2.0, true);
        assert!(matches!(EffectParamBinding::new(SlotId(1), &steps, io(&[])).unwrap().meta().kind(), ParamKind::Stepped(_)));
        let toggle = param(2, "Auto", "", 0.0, 1.0, 0.0, true);
        assert!(matches!(EffectParamBinding::new(SlotId(1), &toggle, io(&[])).unwrap().meta().kind(), ParamKind::Toggle));
        let huge = param(3, "Index", "", 0.0, 1000.0, 0.0, true);
        assert!(matches!(EffectParamBinding::new(SlotId(1), &huge, io(&[])).unwrap().meta().kind(), ParamKind::Continuous));
        let degenerate = param(4, "Fixed", "", 5.0, 5.0, 5.0, false);
        let b = EffectParamBinding::new(SlotId(1), &degenerate, io(&[])).unwrap();
        assert_eq!(b.normalized().get(), 0.0, "a zero-width range must not divide by zero");
    }

    #[test]
    fn a_stepped_parameter_sends_one_of_its_steps() {
        let io = io(&[((1, 1), 2.0)]);
        let b = EffectParamBinding::new(SlotId(1), &param(1, "Ratio", "", 1.0, 4.0, 2.0, true), io.clone()).unwrap();
        b.set_normalized(Normalized::new(0.4)).unwrap();
        assert_eq!(io.sent.borrow()[0], Command::SetEffectParam { slot: SlotId(1), param: 1, value: 2.0 });
    }

    #[test]
    fn gestures_wrap_parameter_drags_and_refusals_are_errors() {
        let refusing = Rc::new(Io { sent: RefCell::default(), values: HashMap::new(), accept: false });
        let b = EffectParamBinding::new(SlotId(1), &param(7, "T", "", 0.0, 1.0, 0.0, false), refusing.clone()).unwrap();
        assert!(matches!(b.begin_gesture(), Err(BindingError::Gesture(_))));
        assert!(matches!(b.set_normalized(Normalized::new(0.5)), Err(BindingError::Rejected(_))));
        let ok = io(&[]);
        let b = EffectParamBinding::new(SlotId(1), &param(7, "T", "", 0.0, 1.0, 0.0, false), ok.clone()).unwrap();
        b.begin_gesture().unwrap();
        b.end_gesture().unwrap();
        assert_eq!(*ok.sent.borrow(), vec![Command::BeginGesture, Command::EndGesture]);
    }

    #[test]
    fn param_bindings_builds_one_per_parameter() {
        let ps = vec![param(1, "A", "", 0.0, 1.0, 0.0, false), param(2, "B", "", 0.0, 1.0, 0.0, false)];
        let shared: Rc<dyn EffectIo> = io(&[]);
        assert_eq!(param_bindings(SlotId(1), &ps, &shared).len(), 2);
    }

    #[test]
    fn the_binding_reports_the_written_value_until_the_host_moves() {
        let io = io(&[((1, 7), -30.0)]);
        let b = EffectParamBinding::new(SlotId(1), &param(7, "T", "", -60.0, 0.0, -18.0, false), io.clone()).unwrap();
        b.set_normalized(Normalized::new(0.25)).unwrap();
        assert_eq!(b.normalized().get(), 0.25, "the written value is reported without waiting for a round trip");
    }

    #[test]
    fn the_binding_satisfies_the_ui_kit_contract() {
        let io = io(&[((1, 7), -30.0)]);
        let b = EffectParamBinding::new(SlotId(1), &param(7, "T", "", -60.0, 0.0, -18.0, false), io.clone()).unwrap();
        infamous_ui_kit::binding::conformance::check(&b).unwrap();
    }
}
```

- [x] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features rack` (FAIL: compile).

- [x] **Step 3: Implement `rack.rs`**

```rust
//! The effect rack: what to list, which commands the buttons send and how plugin parameters
//! become ui-kit bindings.

use std::cell::Cell;
use std::rc::Rc;

use infamous_application::{Command, EffectParam, PluginStatus};
use infamous_domain::{ChainSection, ChainTarget, EffectKind, SlotId, StemId};
use infamous_ui_kit::binding::{BindingError, MetaError, ParamBinding, ParamKind, ParamMeta};
use infamous_ui_kit::value::{Normalized, Steps, ValueFormat, ValueRange};

use crate::model::{AppModel, SlotView};

/// The most steps a stepped parameter may have before it becomes a plain slider.
const MAX_STEPS: usize = 32;

/// Which chain the rack shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RackTarget {
    /// The master chain.
    Master,
    /// The insert chain of a stem.
    Stem(StemId),
}

/// The selected stem if it still exists, otherwise the master.
pub fn rack_target(model: &AppModel) -> RackTarget {
    match model.selected_stem {
        Some(id) if model.stems.iter().any(|stem| stem.id == id) => RackTarget::Stem(id),
        _ => RackTarget::Master,
    }
}

/// What the rack calls the chain it shows.
pub fn target_title(model: &AppModel, target: RackTarget) -> String {
    match target {
        RackTarget::Master => "Master".to_owned(),
        RackTarget::Stem(id) => model
            .stems
            .iter()
            .find(|stem| stem.id == id)
            .map_or_else(|| "Master".to_owned(), |stem| stem.name.clone()),
    }
}

/// An effect the user can add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectChoice {
    /// The kind the effect is added as.
    pub kind: EffectKind,
    /// What the button calls it.
    pub title: String,
}

/// Enabled plugins, by name.
pub fn available_effects(model: &AppModel) -> Vec<EffectChoice> {
    let mut choices: Vec<EffectChoice> = model
        .plugins
        .iter()
        .filter(|plugin| plugin.status == PluginStatus::Enabled)
        .map(|plugin| EffectChoice {
            kind: EffectKind::clap(&plugin.id),
            title: plugin.name.clone(),
        })
        .collect();
    choices.sort_by(|a, b| a.title.cmp(&b.title));
    choices
}

/// One line of the rack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotRow {
    /// The slot the line stands for.
    pub id: SlotId,
    /// What the slot is called: the plugin's name, or its kind.
    pub title: String,
    /// Whether the effect is skipped.
    pub bypassed: bool,
    /// Whether the plugin is missing: not installed, not enabled or unknown.
    pub missing: bool,
    /// Whether the row can move up.
    pub can_move_up: bool,
    /// Whether the row can move down.
    pub can_move_down: bool,
}

/// The rows of `target`'s chain (the insert chain for a stem).
pub fn rack_rows(model: &AppModel, target: RackTarget) -> Vec<SlotRow> {
    let slots: &[SlotView] = match target {
        RackTarget::Master => &model.master.slots,
        RackTarget::Stem(id) => model
            .stems
            .iter()
            .find(|stem| stem.id == id)
            .map_or(&[][..], |stem| &stem.insert_slots),
    };
    let last = slots.len().saturating_sub(1);
    slots
        .iter()
        .enumerate()
        .map(|(index, slot)| SlotRow {
            id: slot.id,
            title: slot.title.clone(),
            bypassed: slot.bypassed,
            missing: slot.missing,
            can_move_up: index > 0,
            can_move_down: index < last,
        })
        .collect()
}

/// The row of `slot` in the rack of `target`, if it is there.
pub fn find_row(model: &AppModel, target: RackTarget, slot: SlotId) -> Option<SlotRow> {
    rack_rows(model, target)
        .into_iter()
        .find(|row| row.id == slot)
}

/// Moves the effect of `slot` one place up or down in the rack of `target`.
pub fn move_slot(model: &AppModel, target: RackTarget, slot: SlotId, up: bool) -> Option<Command> {
    let rows = rack_rows(model, target);
    let index = rows.iter().position(|row| row.id == slot)?;
    if up {
        move_up(index, &rows)
    } else {
        move_down(index, &rows)
    }
}

/// The chain `target` stands for.
fn chain_of(target: RackTarget) -> ChainTarget {
    match target {
        RackTarget::Master => ChainTarget::Master,
        RackTarget::Stem(id) => ChainTarget::Stem(id, ChainSection::Insert),
    }
}

/// "+ add effect" for `choice`.
pub fn add_effect(target: RackTarget, choice: &EffectChoice) -> Command {
    Command::AddEffect {
        target: chain_of(target),
        kind: choice.kind.clone(),
        index: None,
    }
}

/// Moves a row one place up, if it can.
pub fn move_up(row_index: usize, rows: &[SlotRow]) -> Option<Command> {
    let row = rows.get(row_index)?;
    row.can_move_up.then(|| Command::MoveEffect {
        slot: row.id,
        index: row_index - 1,
    })
}

/// Moves a row one place down, if it can.
pub fn move_down(row_index: usize, rows: &[SlotRow]) -> Option<Command> {
    let row = rows.get(row_index)?;
    row.can_move_down.then(|| Command::MoveEffect {
        slot: row.id,
        index: row_index + 1,
    })
}

/// Flips a row's bypass.
pub fn toggle_bypass(row: &SlotRow) -> Command {
    Command::SetEffectBypass {
        slot: row.id,
        bypassed: !row.bypassed,
    }
}

/// Takes a row out of its chain.
pub fn remove_effect(row: &SlotRow) -> Command {
    Command::RemoveEffect(row.id)
}

/// What parameter bindings need from the app.
pub trait EffectIo {
    /// Sends a command; `false` when it failed.
    fn send(&self, command: Command) -> bool;
    /// The latest known value of a parameter.
    fn param_value(&self, slot: SlotId, id: u32) -> Option<f64>;
}

/// The name a parameter is shown under: the module and the name, when the plugin has a
/// module of its own.
fn display_name(param: &EffectParam) -> String {
    let name = if param.module.is_empty() {
        param.name.clone()
    } else {
        format!("{} / {}", param.module, param.name)
    };
    if name.trim().is_empty() {
        // A parameter without a name still needs one: the ui-kit refuses an empty name.
        format!("Parameter {}", param.id)
    } else {
        name
    }
}

/// The precision a plain number is shown with, from the width of the range.
fn precision_for(span: f64) -> u8 {
    if span >= 100.0 {
        0
    } else if span >= 10.0 {
        1
    } else {
        2
    }
}

/// What a parameter looks like to a widget.
fn meta_of(param: &EffectParam) -> Result<ParamMeta, MetaError> {
    let name = display_name(param);
    let id = format!("param-{}", param.id);
    let (min, max, default) = (param.min, param.max, param.default);
    let span = max - min;
    if param.stepped && span >= 1.0 && span.fract() == 0.0 {
        if min == 0.0 && max == 1.0 {
            // A switch: the parameter is off or on.
            if let Ok(meta) = ParamMeta::toggle(&id, &name, default >= 0.5) {
                return Ok(meta);
            }
        } else {
            let count = (span as usize).saturating_add(1);
            if count <= MAX_STEPS {
                let values: Vec<f32> = (0..count).map(|step| min as f32 + step as f32).collect();
                if let Ok(steps) = Steps::new(values)
                    && let Ok(meta) = ParamMeta::stepped(
                        &id,
                        &name,
                        steps,
                        default as f32,
                        ValueFormat::Number { precision: 0, suffix: String::new() },
                    )
                {
                    return Ok(meta);
                }
            }
        }
    }
    // Everything else is a slider.
    let (range, plain) = match ValueRange::linear(min as f32, max as f32) {
        Ok(range) => {
            let plain = default.clamp(f64::from(range.min()), f64::from(range.max()));
            let plain = if plain.is_finite() { plain } else { f64::from(range.min()) };
            (range, plain)
        }
        // A range the plugin got wrong (no width at all, or a width that is not a
        // number) falls back to the unit range, so nothing divides by zero. Such a
        // parameter has no meaningful default either: the bottom of the unit range
        // stands in for it.
        Err(_) => (ValueRange::UNIT, 0.0),
    };
    ParamMeta::continuous(
        &id,
        &name,
        range,
        plain as f32,
        ValueFormat::Number { precision: precision_for(span), suffix: String::new() },
    )
}

/// One plugin parameter as a ui-kit binding.
///
/// The binding is **read-your-writes**: after a write it reports the value that was
/// written until the application's own value moves, so the widget does not jump back
/// while the application catches up (the ui-kit's binding contract).
pub struct EffectParamBinding {
    meta: ParamMeta,
    slot: SlotId,
    id: u32,
    min: f64,
    max: f64,
    io: Rc<dyn EffectIo>,
    /// The value written last and the host value it was written against.
    optimistic: Cell<Option<(f32, Option<f64>)>>,
}

impl EffectParamBinding {
    /// A binding for `param` of `slot`.
    pub fn new(slot: SlotId, param: &EffectParam, io: Rc<dyn EffectIo>) -> Result<Self, MetaError> {
        Ok(Self {
            meta: meta_of(param)?,
            slot,
            id: param.id,
            min: param.min,
            max: param.max,
            io,
            optimistic: Cell::new(None),
        })
    }

    /// The application's own value of the parameter, if it knows one.
    fn host(&self) -> Option<f64> {
        self.io.param_value(self.slot, self.id)
    }

    /// The plain value at a normalised position, inside the parameter's own bounds.
    fn plain_of(&self, value: Normalized) -> f64 {
        let plain = f64::from(self.meta.range().to_plain(value));
        if self.min <= self.max {
            plain.clamp(self.min, self.max)
        } else {
            plain
        }
    }

    /// The plain value a normalised position stands for.
    fn to_plain(&self, value: Normalized) -> f64 {
        match self.meta.kind() {
            ParamKind::Toggle => {
                if value.get() >= 0.5 { self.max } else { self.min }
            }
            ParamKind::Stepped(steps) => {
                // A stepped parameter takes one of its steps, never a value between two.
                let plain = self.plain_of(value);
                f64::from(steps.value(steps.nearest(plain as f32)))
            }
            _ => self.plain_of(value),
        }
    }

    /// The normalised position of a plain value.
    fn to_normalized(&self, value: f64) -> Normalized {
        match self.meta.kind() {
            ParamKind::Toggle => Normalized::new(if value >= 0.5 * (self.min + self.max) { 1.0 } else { 0.0 }),
            _ => self.meta.range().to_normalized(value as f32),
        }
    }
}

impl ParamBinding for EffectParamBinding {
    fn meta(&self) -> &ParamMeta {
        &self.meta
    }

    fn normalized(&self) -> Normalized {
        let host = self.host();
        match self.optimistic.get() {
            // The application has not moved since the write: the written value is the
            // truth until it does.
            Some((written, seen)) if seen == host => Normalized::new(written),
            _ => match host {
                Some(value) => self.to_normalized(value),
                // A parameter the application does not know yet reads as its default.
                None => self.meta.default_normalized(),
            },
        }
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        if self.io.send(Command::BeginGesture) {
            Ok(())
        } else {
            Err(BindingError::Gesture("could not begin an edit".into()))
        }
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        // The application's own value is read before the write, so the binding knows
        // whether the application has moved since.
        let host = self.host();
        let command = Command::SetEffectParam {
            slot: self.slot,
            param: self.id,
            value: self.to_plain(value),
        };
        if self.io.send(command) {
            self.optimistic.set(Some((value.get(), host)));
            Ok(())
        } else {
            Err(BindingError::Rejected(format!("{} was refused", self.meta.name())))
        }
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        if self.io.send(Command::EndGesture) {
            Ok(())
        } else {
            Err(BindingError::Gesture("could not end an edit".into()))
        }
    }
}

/// Bindings for every parameter of a slot, in the plugin's order.
pub fn param_bindings(
    slot: SlotId,
    params: &[EffectParam],
    io: &Rc<dyn EffectIo>,
) -> Vec<Rc<dyn ParamBinding>> {
    params
        .iter()
        .filter_map(|param| match EffectParamBinding::new(slot, param, Rc::clone(io)) {
            Ok(binding) => Some(Rc::new(binding) as Rc<dyn ParamBinding>),
            Err(error) => {
                tracing::warn!(slot = slot.0, param = param.id, %error, "a parameter has no control");
                None
            }
        })
        .collect()
}
```

(The test `a_continuous_parameter…` expects `-30` → `0.5` and `0.25 → -45`: linear(-60, 0) ✓. In the
zero-width-range test `ValueRange::linear(5,5)` returns `Err(Bounds)`; the `UNIT` fallback then maps
plain 5 → clamped → `0.0`/`1.0`; the test asserts `0.0` for an unknown value — the binding falls to the
default normalized (also `0.0`), which satisfies it. Keep it that way: do not special-case.)

Run: `cargo test -p infamous-desktop --no-default-features rack` — Expected: 14 passed (13 rack tests
plus the model's own test whose name contains "rack").

- [x] **Step 4: `Pump::run_with_events` (test first)**

Added to the pump tests:

```rust
#[test]
fn a_command_that_succeeds_reports_what_it_produced() {
    let root = tempfile::tempdir().unwrap();
    let (mut p, _) = pump(root.path());
    new_project(&mut p, root.path());
    let events = p
        .run_with_events(Command::SetSafetyLimiter(false))
        .expect("the command succeeded");
    assert!(
        events.contains(&Event::SafetyLimiterChanged(false)),
        "the events of the command come back: {events:?}"
    );
}

#[test]
fn a_command_that_fails_reports_nothing_and_becomes_a_status_line() {
    let root = tempfile::tempdir().unwrap();
    let (mut p, _) = pump(root.path());
    new_project(&mut p, root.path());
    assert!(p.run_with_events(Command::RemoveStem(StemId(9))).is_none());
    assert_eq!(
        p.model().status.as_ref().unwrap().severity,
        crate::model::Severity::Error
    );
}
```

Implemented by moving the body of `run` into `run_with_events` (returning `Some(events)` / `None`) and
`run` = `self.run_with_events(c).is_some()`.

- [x] **Step 5: The rack view (gui)**

`Ui` implements `EffectIo` (`param_value` reads `model.effect_params`), and it carries the three
actions the rack needs: `select_slot` (picks the slot and sends `Command::GetEffectParams`), `add_effect`
(runs `add_effect` through `run_with_events`, finds the `Event::EffectAdded { slot, .. }` and picks the
new slot) and `select_stem` (picks the stem and drops the slot selection, because the rack now shows
another chain).

`ui/rack.rs`, in the rack `gui::panel`:

- header: `Label` with the target ("Master" or the stem name) and a row of `Button`s, one per
  `available_effects` entry ("+ Compressor"), `on_press` → `ShellEvent::AddEffect(target, choice)`;
- the rows (`Binding::new` over a `Signal<Vec<SlotRow>>` refreshed by the timer when `rack_rows(...)`
  changes): per row a title button (click → `ShellEvent::SelectSlot`), a bypass `Button` (a plain
  button styled `bypass`, because a `Toggle` would need a second binding and the bypass state is
  already in the row), `▲`/`▼` buttons (disabled when `can_move_*` is false) and `✕`
  (`ShellEvent::RemoveEffect`). Missing rows carry the class `missing`;
- below: if a slot is selected, build `param_panel(cx, &title, param_bindings(slot, &params, &io), on_error)`
  when the plugin has parameters; otherwise a `Label` "No parameters" (or "Plugin missing: <id>").
  The panel is rebuilt only when the selected slot or its *parameter list identity* (ids) changes — not
  on value changes, so dragging never recreates widgets.

The buttons hold no app: they send a `ShellEvent` to the window, which owns the pump (a Vizia
callback may not capture the `Ui`, which holds an `Rc`).

Add `rack`, `rack-row`, `selected`, `bypass`, `missing` (and `rack-header`, `rack-target`, `rack-add`,
`rack-slot`, `rack-move`, `rack-remove`, `rack-rows`, `rack-panel`, `rack-empty`) to `shell.css`
(tokens only).

> **Note on the stylesheet.** Vizia's `alignment` is the *cross-axis* alignment and it is inherited,
> so `alignment: center` on a row would centre the row itself inside its column. The rack's rows and
> header therefore carry no `alignment`; the buttons carry it instead, so their labels are centred
> inside them.

- [x] **Step 6: Visual check with the real plugin**

The window was started on the machine's Wayland session (`--fake-audio --data-dir /tmp/ia-t31
--project <folder>`) and the rack region was screenshotted: the target ("Master"), the rows of the
master chain (a built-in `gain` and a `clap:` slot whose plugin is not installed, shown as
"com.hai-fai.infamous.compressor (missing)") with their bypass, move and remove buttons, and the
"No parameters" line were all rendered as planned.

With `mise run` packaging (`cargo xtask package-plugins`, sub-project 2) the compressor is available as a
bundled plugin; start the app with `--bundled-plugins` equivalent (`target/release` layout next to the
executable, `plugins/`), install and enable it in the plugin manager (Task 32), add it to a stem, drag
Threshold: the meter reacts live and Undo restores the knob in one step. Record a screenshot for the
review. **Still open:** the compressor was not packaged in this task's environment, so the live drag of
a plugin parameter was not verified here.

- [x] **Step 7: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop
git commit -m "feat(desktop): effect rack with a generic parameter panel for hosted plugins"
```
