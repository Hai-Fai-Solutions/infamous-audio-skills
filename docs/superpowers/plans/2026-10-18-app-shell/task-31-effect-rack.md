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
- Selecting a slot sends `GetEffectParams(slot)`; the answer lands in `AppModel.effect_params`. If the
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
  - `RackTarget::{Master, Stem(StemId)}`; `rack_target(model: &AppModel) -> RackTarget` (selected stem if it still exists, else master).
  - `EffectChoice { pub kind: EffectKind, pub title: String }`; `available_effects(model: &AppModel) -> Vec<EffectChoice>` (enabled plugins, sorted by title).
  - `SlotRow { pub id: SlotId, pub title: String, pub bypassed: bool, pub missing: bool, pub can_move_up: bool, pub can_move_down: bool }`;
    `rack_rows(model: &AppModel, target: RackTarget) -> Vec<SlotRow>`.
  - `add_effect(target: RackTarget, choice: &EffectChoice) -> Command` (insert chain, appended; master → `ChainTarget::Master`);
    `move_up(row_index: usize, rows: &[SlotRow]) -> Option<Command>`, `move_down(..)`, `toggle_bypass(row: &SlotRow) -> Command`.
  - `trait EffectIo { fn send(&self, Command) -> bool; fn param_value(&self, slot: SlotId, id: u32) -> Option<f64>; }`.
  - `EffectParamBinding::new(slot: SlotId, param: &EffectParam, io: Rc<dyn EffectIo>) -> Self` (`ParamBinding`);
    `param_bindings(slot: SlotId, params: &[EffectParam], io: &Rc<dyn EffectIo>) -> Vec<Rc<dyn ParamBinding>>`.
  - `Pump::run_with_events(&mut self, Command) -> Option<Vec<Event>>` (`run` becomes a thin wrapper).

- [ ] **Step 1: Write the failing tests**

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
        PluginInfo { id: PluginId(id.into()), name: name.into(), vendor: "v".into(), version: "1".into(), description: None, features: vec![], origin: PluginOrigin::FirstParty, status, update_available: None }
    }

    fn model() -> AppModel {
        let mut p = Project::new(ProjectName::new("S").unwrap(), SampleRate(48_000));
        let s = p.add_stem("kick".into(), StemSource::default()).unwrap();
        let t = infamous_domain::ChainTarget::Stem(s, infamous_domain::ChainSection::Insert);
        p.add_slot(t, EffectKind("clap:a".into()), None).unwrap();
        p.add_slot(t, EffectKind("clap:b".into()), None).unwrap();
        p.add_slot(infamous_domain::ChainTarget::Master, EffectKind("gain".into()), None).unwrap();
        let mut m = AppModel::new(Default::default());
        m.apply(&Event::PluginsListed(vec![info("a", "Alpha", PluginStatus::Enabled), info("b", "Beta", PluginStatus::Disabled), info("c", "Charlie", PluginStatus::Enabled), info("z", "Zed", PluginStatus::Available)]));
        m.apply(&Event::ProjectOpened { project: Box::new(p), path: PathBuf::from("/m"), read_only: false });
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
    fn rows_show_titles_missing_flags_and_move_limits() {
        let m = model();
        let rows = rack_rows(&m, RackTarget::Stem(StemId(1)));
        assert_eq!(rows.iter().map(|r| (r.title.as_str(), r.missing, r.can_move_up, r.can_move_down)).collect::<Vec<_>>(), [
            ("Alpha", false, false, true),
            ("Beta", true, true, false), // Beta is disabled: still named, flagged missing
        ]);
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
        let b = EffectParamBinding::new(SlotId(1), &p, io.clone());
        assert_eq!(b.meta().name, "Threshold");
        assert!((b.normalized().get() - 0.5).abs() < 1e-6);
        b.set_normalized(Normalized::new(0.25)).unwrap();
        assert_eq!(io.sent.borrow()[0], Command::SetEffectParam { slot: SlotId(1), param: 7, value: -45.0 });
        let unknown = EffectParamBinding::new(SlotId(1), &param(8, "X", "", 0.0, 1.0, 0.5, false), io.clone());
        assert_eq!(unknown.normalized().get(), 0.5, "a value the model does not know yet reads as the default");
    }

    #[test]
    fn the_module_is_part_of_the_displayed_name() {
        let p = param(1, "Amount", "Envelope", 0.0, 1.0, 0.0, false);
        assert_eq!(EffectParamBinding::new(SlotId(1), &p, io(&[])).meta().name, "Envelope / Amount");
    }

    #[test]
    fn stepped_parameters_become_steps_toggles_or_sliders() {
        use infamous_ui_kit::binding::ParamKind;
        let steps = param(1, "Ratio", "", 1.0, 4.0, 2.0, true);
        assert!(matches!(EffectParamBinding::new(SlotId(1), &steps, io(&[])).meta().kind, ParamKind::Stepped(_)));
        let toggle = param(2, "Auto", "", 0.0, 1.0, 0.0, true);
        assert!(matches!(EffectParamBinding::new(SlotId(1), &toggle, io(&[])).meta().kind, ParamKind::Toggle));
        let huge = param(3, "Index", "", 0.0, 1000.0, 0.0, true);
        assert!(matches!(EffectParamBinding::new(SlotId(1), &huge, io(&[])).meta().kind, ParamKind::Continuous));
        let degenerate = param(4, "Fixed", "", 5.0, 5.0, 5.0, false);
        let b = EffectParamBinding::new(SlotId(1), &degenerate, io(&[]));
        assert_eq!(b.normalized().get(), 0.0, "a zero-width range must not divide by zero");
    }

    #[test]
    fn gestures_wrap_parameter_drags_and_refusals_are_errors() {
        let refusing = Rc::new(Io { sent: RefCell::default(), values: HashMap::new(), accept: false });
        let b = EffectParamBinding::new(SlotId(1), &param(7, "T", "", 0.0, 1.0, 0.0, false), refusing.clone());
        assert!(matches!(b.begin_gesture(), Err(BindingError::Gesture(_))));
        assert!(matches!(b.set_normalized(Normalized::new(0.5)), Err(BindingError::Rejected(_))));
        let ok = io(&[]);
        let b = EffectParamBinding::new(SlotId(1), &param(7, "T", "", 0.0, 1.0, 0.0, false), ok.clone());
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
}
```

- [ ] **Step 2: Run to verify it fails** — `cargo test -p infamous-desktop --no-default-features rack` (FAIL: compile).

- [ ] **Step 3: Implement `rack.rs`**

```rust
//! The effect rack: what to list, which commands the buttons send and how plugin parameters become
//! ui-kit bindings.

use std::rc::Rc;

use infamous_application::{Command, EffectParam, PluginStatus};
use infamous_domain::{ChainSection, ChainTarget, EffectKind, SlotId, StemId};
use infamous_ui_kit::binding::{BindingError, ParamBinding, ParamKind, ParamMeta};
use infamous_ui_kit::value::{Normalized, Steps, ValueFormat, ValueRange};

use crate::model::{AppModel, SlotView};

const MAX_STEPS: usize = 32;

/// Which chain the rack shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RackTarget { Master, Stem(StemId) }

/// The selected stem if it still exists, otherwise the master.
pub fn rack_target(model: &AppModel) -> RackTarget {
    match model.selected_stem {
        Some(id) if model.stems.iter().any(|s| s.id == id) => RackTarget::Stem(id),
        _ => RackTarget::Master,
    }
}

/// An effect the user can add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectChoice { pub kind: EffectKind, pub title: String }

/// Enabled plugins, by name.
pub fn available_effects(model: &AppModel) -> Vec<EffectChoice> {
    let mut choices: Vec<EffectChoice> = model
        .plugins
        .iter()
        .filter(|p| p.status == PluginStatus::Enabled)
        .map(|p| EffectChoice { kind: EffectKind::clap(&p.id), title: p.name.clone() })
        .collect();
    choices.sort_by(|a, b| a.title.cmp(&b.title));
    choices
}

/// One line of the rack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotRow {
    pub id: SlotId,
    pub title: String,
    pub bypassed: bool,
    pub missing: bool,
    pub can_move_up: bool,
    pub can_move_down: bool,
}

/// The rows of `target`'s chain (insert chain for a stem).
pub fn rack_rows(model: &AppModel, target: RackTarget) -> Vec<SlotRow> {
    let slots: &[SlotView] = match target {
        RackTarget::Master => &model.master.slots,
        RackTarget::Stem(id) => model.stems.iter().find(|s| s.id == id).map_or(&[][..], |s| &s.insert_slots),
    };
    let last = slots.len().saturating_sub(1);
    slots
        .iter()
        .enumerate()
        .map(|(i, s)| SlotRow { id: s.id, title: s.title.clone(), bypassed: s.bypassed, missing: s.missing, can_move_up: i > 0, can_move_down: i < last })
        .collect()
}

fn chain_of(target: RackTarget) -> ChainTarget {
    match target {
        RackTarget::Master => ChainTarget::Master,
        RackTarget::Stem(id) => ChainTarget::Stem(id, ChainSection::Insert),
    }
}

/// "+ add effect" for `choice`.
pub fn add_effect(target: RackTarget, choice: &EffectChoice) -> Command {
    Command::AddEffect { target: chain_of(target), kind: choice.kind.clone(), index: None }
}

/// Moves a row one place up, if it can.
pub fn move_up(row_index: usize, rows: &[SlotRow]) -> Option<Command> {
    let row = rows.get(row_index)?;
    row.can_move_up.then(|| Command::MoveEffect { slot: row.id, index: row_index - 1 })
}

/// Moves a row one place down, if it can.
pub fn move_down(row_index: usize, rows: &[SlotRow]) -> Option<Command> {
    let row = rows.get(row_index)?;
    row.can_move_down.then(|| Command::MoveEffect { slot: row.id, index: row_index + 1 })
}

/// Flips a row's bypass.
pub fn toggle_bypass(row: &SlotRow) -> Command {
    Command::SetEffectBypass { slot: row.id, bypassed: !row.bypassed }
}

/// What parameter bindings need from the app.
pub trait EffectIo {
    /// Sends a command; `false` when it failed.
    fn send(&self, command: Command) -> bool;
    /// The latest known value of a parameter.
    fn param_value(&self, slot: SlotId, id: u32) -> Option<f64>;
}

/// One plugin parameter as a ui-kit binding.
pub struct EffectParamBinding {
    meta: ParamMeta,
    slot: SlotId,
    id: u32,
    min: f64,
    max: f64,
    io: Rc<dyn EffectIo>,
}

fn precision_for(span: f64) -> u8 {
    if span >= 100.0 { 0 } else if span >= 10.0 { 1 } else { 2 }
}

fn meta_of(param: &EffectParam) -> ParamMeta {
    let name = if param.module.is_empty() { param.name.clone() } else { format!("{} / {}", param.module, param.name) };
    let id = format!("param-{}", param.id);
    let (min, max, default) = (param.min as f32, param.max as f32, param.default as f32);
    let span = param.max - param.min;
    if param.stepped && span >= 1.0 && span.fract() == 0.0 {
        if span == 1.0 {
            return ParamMeta::toggle(&id, &name, default >= 0.5 * (min + max));
        }
        let count = span as usize + 1;
        if count <= MAX_STEPS {
            let values: Vec<f32> = (0..count).map(|i| min + i as f32).collect();
            if let Ok(steps) = Steps::new(values)
                && let Ok(meta) = ParamMeta::stepped(&id, &name, steps, default, ValueFormat::Number { precision: 0, suffix: String::new() })
            {
                return meta;
            }
        }
    }
    let range = ValueRange::linear(min, max).unwrap_or(ValueRange::UNIT);
    ParamMeta::continuous(&id, &name, range, default, ValueFormat::Number { precision: precision_for(span), suffix: String::new() })
}

impl EffectParamBinding {
    /// A binding for `param` of `slot`.
    pub fn new(slot: SlotId, param: &EffectParam, io: Rc<dyn EffectIo>) -> Self {
        Self { meta: meta_of(param), slot, id: param.id, min: param.min, max: param.max, io }
    }

    fn to_plain(&self, value: Normalized) -> f64 {
        match &self.meta.kind {
            ParamKind::Toggle => if value.get() >= 0.5 { self.max } else { self.min },
            _ => f64::from(self.meta.range.to_plain(value)),
        }
    }
}

impl ParamBinding for EffectParamBinding {
    fn meta(&self) -> &ParamMeta { &self.meta }

    fn normalized(&self) -> Normalized {
        let Some(value) = self.io.param_value(self.slot, self.id) else {
            return self.meta.default_normalized();
        };
        match &self.meta.kind {
            ParamKind::Toggle => Normalized::new(if value >= 0.5 * (self.min + self.max) { 1.0 } else { 0.0 }),
            _ => self.meta.range.to_normalized(value as f32),
        }
    }

    fn begin_gesture(&self) -> Result<(), BindingError> {
        if self.io.send(Command::BeginGesture) { Ok(()) } else { Err(BindingError::Gesture("could not begin an edit".into())) }
    }

    fn set_normalized(&self, value: Normalized) -> Result<(), BindingError> {
        let command = Command::SetEffectParam { slot: self.slot, param: self.id, value: self.to_plain(value) };
        if self.io.send(command) { Ok(()) } else { Err(BindingError::Rejected(format!("{} was refused", self.meta.name))) }
    }

    fn end_gesture(&self) -> Result<(), BindingError> {
        if self.io.send(Command::EndGesture) { Ok(()) } else { Err(BindingError::Gesture("could not end an edit".into())) }
    }
}

/// Bindings for every parameter of a slot, in the plugin's order.
pub fn param_bindings(slot: SlotId, params: &[EffectParam], io: &Rc<dyn EffectIo>) -> Vec<Rc<dyn ParamBinding>> {
    params.iter().map(|p| Rc::new(EffectParamBinding::new(slot, p, Rc::clone(io))) as Rc<dyn ParamBinding>).collect()
}
```

(The test `a_continuous_parameter…` expects `-30` → `0.5` and `0.25 → -45`: linear(-60, 0) ✓. In the
zero-width-range test `ValueRange::linear(5,5)` returns `Err(Bounds)`; the `UNIT` fallback then maps
plain 5 → clamped → `0.0`/`1.0`; the test asserts `0.0` for an unknown value — the binding falls to the
default normalized (also `0.0`), which satisfies it. Keep it that way: do not special-case.)

Run: `cargo test -p infamous-desktop --no-default-features rack` — Expected: 9 passed.

- [ ] **Step 4: `Pump::run_with_events` (test first)**

Add to the pump tests: `run_with_events(Command::SetSafetyLimiter(false))` returns `Some(events)` that
include `Event::SafetyLimiterChanged(false)`, and a failing command returns `None` and sets an error
status. Implement by moving the body of `run` into `run_with_events` (returning `Some(events)` /
`None`) and `run` = `self.run_with_events(c).is_some()`.

- [ ] **Step 5: The rack view (gui)**

`Ui` implements `EffectIo` (`param_value` reads `model.effect_params`). `ui/rack.rs`, in the rack
`gui::panel`:

- header: `Label` with the target ("Master" or the stem name) and a row of `Button`s, one per
  `available_effects` entry ("+ Compressor"), `on_press` → `run_with_events(add_effect(...))`; on success
  find the `Event::EffectAdded { slot, .. }`, `select_slot(Some(slot))` and send
  `Command::GetEffectParams(slot)`;
- the rows (`Binding::new` over a `Signal<Vec<SlotRow>>` refreshed by the timer when `rack_rows(...)`
  changes): per row a title button (click → select slot + `GetEffectParams`), a bypass `Toggle` (a tiny
  `ParamBinding` over `toggle_bypass`, or a plain `Button` styled `bypass`), `▲`/`▼` buttons (disabled
  when `can_move_*` is false) and `✕` (`Command::RemoveEffect`). Missing rows have class `missing`;
- below: if a slot is selected and its parameters are in `model.effect_params`, build
  `param_panel(cx, &title, param_bindings(slot, &params, &io), on_error)`; otherwise a `Label` "No
  parameters" (or "Plugin missing: <id>"). Rebuild the panel only when the selected slot or its
  *parameter list identity* (ids) changes — not on value changes, so dragging never recreates widgets.

Add `rack`, `rack-row`, `selected`, `bypass`, `missing` to `shell.css` (tokens only).

- [ ] **Step 6: Visual check with the real plugin**

With `mise run` packaging (`cargo xtask package-plugins`, sub-project 2) the compressor is available as a
bundled plugin; start the app with `--bundled-plugins` equivalent (`target/release` layout next to the
executable, `plugins/`), install and enable it in the plugin manager (Task 32), add it to a stem, drag
Threshold: the meter reacts live and Undo restores the knob in one step. Record a screenshot for the
review.

- [ ] **Step 7: Gate and commit**

```bash
mise run rs-check
git add -A apps/desktop
git commit -m "feat(desktop): effect rack with a generic parameter panel for hosted plugins"
```
