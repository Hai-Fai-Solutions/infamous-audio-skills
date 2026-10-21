//! Effect chains: adding, removing, moving, bypassing and tuning effects.

use infamous_domain::{Project, ProjectError, SlotId};

use super::{SessionHandler, port};
use crate::command::Command;
use crate::engine_ports::{AudioEngine, EffectParam};
use crate::error::AppError;
use crate::event::Event;

/// Whether a value can live in the project: the project holds `f32` values, and a value
/// that is not a finite number (or that overflows an `f32`) would be refused.
fn storable(value: f64) -> bool {
    value.is_finite() && (value as f32).is_finite()
}

impl<E: AudioEngine> SessionHandler<E> {
    /// Edits the chains on a copy, brings the engine along with `load`, then commits and records.
    ///
    /// The edit runs on a copy of the project: when it is refused, or when the engine refuses
    /// the new graph, the project, the history and the dirty flag are all left as they were.
    fn edit_chains(
        &mut self,
        edit: impl FnOnce(&mut Project) -> Result<Vec<Event>, ProjectError>,
    ) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let mut next = self.project.clone().ok_or(AppError::NoProject)?;
        let mut events = edit(&mut next)?;
        self.apply_project(next)?;
        events.extend(self.project_changed());
        Ok(self.commit_edit(before, events))
    }

    /// The whole project as an event, for the UI to rebuild from.
    pub(super) fn project_changed(&self) -> Option<Event> {
        self.project
            .clone()
            .map(|p| Event::ProjectChanged(Box::new(p)))
    }

    /// Handles the commands that edit an effect chain.
    pub(super) fn handle_effect(&mut self, command: &Command) -> Result<Vec<Event>, AppError> {
        match command {
            Command::AddEffect {
                target,
                kind,
                index,
            } => {
                let (target, kind, index) = (*target, kind.clone(), *index);
                self.edit_chains(|p| {
                    let slot = p.add_slot(target, kind, index)?;
                    let at = p.slot_index(slot).unwrap_or(0);
                    Ok(vec![Event::EffectAdded {
                        slot,
                        target,
                        index: at,
                    }])
                })
            }
            Command::RemoveEffect(slot) => {
                let slot = *slot;
                // The state the plugin wrote last must survive the removal: an undo of the
                // removal brings the effect back, and it comes back with that state. The
                // engine is asked before the project is copied, so the snapshot the undo
                // restores holds it.
                self.capture_slot_state(slot);
                self.edit_chains(|p| {
                    p.remove_slot(slot)?;
                    Ok(vec![Event::EffectRemoved(slot)])
                })
            }
            Command::MoveEffect { slot, index } => {
                let (slot, index) = (*slot, *index);
                self.edit_chains(|p| {
                    p.move_slot(slot, index)?;
                    Ok(vec![Event::EffectMoved { slot, index }])
                })
            }
            Command::SetEffectBypass { slot, bypassed } => {
                let (slot, bypassed) = (*slot, *bypassed);
                self.edit_chains(|p| {
                    p.set_slot_bypass(slot, bypassed)?;
                    Ok(vec![Event::EffectBypassChanged { slot, bypassed }])
                })
            }
            Command::SetEffectParam { slot, param, value } => {
                self.set_effect_param(*slot, *param, *value)
            }
            Command::GetEffectParams(slot) => {
                if self.project.is_none() {
                    return Err(AppError::NoProject);
                }
                let params = self.engine.effect_params(*slot).map_err(port)?;
                Ok(vec![Event::EffectParamsReported {
                    slot: *slot,
                    params,
                }])
            }
            other => Err(AppError::Port {
                port: "SessionHandler",
                message: format!("not an effect command: {}", other.kind()),
            }),
        }
    }

    /// Changes one parameter of a plugin effect: the live plugin first, then the project.
    ///
    /// The value is checked before the plugin is told about it, and the project is edited on
    /// a copy: a command that fails leaves the plugin, the project and the history as they
    /// were.
    fn set_effect_param(
        &mut self,
        slot: SlotId,
        param: u32,
        value: f64,
    ) -> Result<Vec<Event>, AppError> {
        let before = self.snapshot();
        let project = self.project.clone().ok_or(AppError::NoProject)?;
        if project.slot(slot).is_none() {
            return Err(ProjectError::UnknownSlot(slot).into());
        }
        if !storable(value) {
            // The project could not hold the value, so the plugin is not told about it.
            return Err(ProjectError::NonFiniteValue.into());
        }
        let changed = self
            .engine
            .set_effect_param(slot, param, value)
            .map_err(port)?;
        if !storable(changed.value) {
            // The plugin reported a value the project cannot hold (a plugin that reports
            // something else): the plugin is put back where it was, and the project keeps
            // the value it had.
            self.restore_effect_param(slot, &changed, &project);
            return Err(ProjectError::NonFiniteValue.into());
        }
        let mut next = project;
        next.set_slot_param(slot, changed.slot_key(), changed.value as f32)?;
        self.project = Some(next);
        Ok(self.commit_edit(
            before,
            vec![Event::EffectParamChanged {
                slot,
                param: changed,
            }],
        ))
    }

    /// Puts a plugin's parameter back to the value the project holds, after the plugin
    /// reported a value the project cannot hold.
    fn restore_effect_param(&mut self, slot: SlotId, changed: &EffectParam, project: &Project) {
        let key = changed.slot_key();
        let value = project
            .slot(slot)
            .and_then(|s| s.params.get(&key))
            .map_or(changed.default, |v| f64::from(*v));
        if let Err(error) = self.engine.set_effect_param(slot, changed.id, value) {
            tracing::warn!(slot = slot.0, param = changed.id, %error, "could not restore a parameter");
        }
    }

    /// Copies the live state of every plugin effect into `project`; a slot the engine cannot
    /// answer for keeps the state it has (a missing plugin's state must survive).
    ///
    /// The state is the live one, so it is taken before the load: a chain that is rebuilt
    /// starts from the state the plugin really has.
    pub(super) fn capture_states(&mut self, project: &mut Project) {
        let plugin_slots: Vec<SlotId> = project
            .graph()
            .slots()
            .filter(|s| s.kind.plugin_id().is_some())
            .map(|s| s.id)
            .collect();
        for slot in plugin_slots {
            if let Ok(state) = self.engine.effect_state(slot) {
                // the slot exists: it came from this very project
                let _ = project.set_slot_state(slot, Some(state));
            }
        }
    }

    /// Copies the live state of one plugin effect into the open project.
    ///
    /// A plugin that is about to be removed must not lose the state it wrote last: an undo
    /// of the removal brings it back, and it comes back with that state.
    fn capture_slot_state(&mut self, slot: SlotId) {
        let Some(project) = self.project.as_mut() else {
            return;
        };
        if project.slot(slot).is_none() {
            return;
        }
        if let Ok(state) = self.engine.effect_state(slot) {
            let _ = project.set_slot_state(slot, Some(state));
        }
    }

    /// After a `load` that kept a plugin instance alive, makes its live parameters match `next`
    /// wherever `old` and `next` differ (undo and redo of parameter edits). A key `next` does
    /// not have goes back to the plugin's default. Failures are logged, not fatal.
    pub(super) fn sync_params(&mut self, old: &Project, next: &Project) {
        for slot in next
            .graph()
            .slots()
            .filter(|s| s.kind.plugin_id().is_some())
        {
            let Some(before) = old.slot(slot.id).filter(|b| b.kind == slot.kind) else {
                continue;
            };
            if before.params == slot.params {
                continue;
            }
            let params = match self.engine.effect_params(slot.id) {
                Ok(params) => params,
                Err(error) => {
                    tracing::warn!(slot = slot.id.0, %error, "could not read the parameters of an effect");
                    continue;
                }
            };
            for param in params {
                let key = param.slot_key();
                let (was, wanted) = (before.params.get(&key), slot.params.get(&key));
                if was == wanted {
                    continue;
                }
                let value = wanted.map_or(param.default, |v| f64::from(*v));
                if let Err(error) = self.engine.set_effect_param(slot.id, param.id, value) {
                    tracing::warn!(slot = slot.id.0, param = param.id, %error, "could not restore a parameter");
                }
            }
        }
    }
}
