//! The Editor tab's own state: viewport, lane height, follow, bottom tab — and the mapping
//! from timeline gestures to commands.
//!
//! [`crate::model::AppModel`] is the pure function of events; this module holds what the
//! Editor tab decides on its own: which part of the project the timeline shows
//! ([`Viewport`]), how tall the lanes are, whether the view follows the playhead and which
//! tab of the bottom area is open — plus the headless twin of the timeline's gesture
//! events ([`Gesture`]) and the commands they ask for ([`EditorState::commands_for`]).
//!
//! Everything here is headless: the gesture mapping is tested without the `gui` feature,
//! and the views only read the state and hand their events over.

use std::sync::Arc;

use infamous_application::{Command, Event};
use infamous_domain::{LoopRegion, RegionId};
use infamous_dsp::{PEAK_BASE_FRAMES, PeakPyramid};
use infamous_ui_kit::timeline::{DragOutcome, PeakLevels, Viewport};
use infamous_units::FrameCount;

use crate::model::{AppModel, RegionView};

/// The waveform of one cache entry, as the timeline model reads it.
///
/// The ui-kit's [`PeakLevels`] trait is implemented over the app's own [`PeakPyramid`]:
/// the timeline takes frames, buckets and `(min, max)` pairs and never sees `CacheKey`,
/// `StemId` or `Region`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waveform(
    /// The peaks, shared with the views (`Arc` because they hand them to the drawing
    /// code and they are immutable once built).
    pub Arc<PeakPyramid>,
);

impl PeakLevels for Waveform {
    /// Frames of the source.
    fn frames(&self) -> u64 {
        self.0.frames()
    }

    /// Number of levels; the pyramid always has at least one.
    fn level_count(&self) -> usize {
        self.0.level_count()
    }

    /// Frames per bucket of `level`.
    fn bucket_frames(&self, level: usize) -> u64 {
        self.0.bucket_frames(level)
    }

    /// Buckets in `level`.
    fn level_len(&self, level: usize) -> usize {
        self.0.level(level).len()
    }

    /// `(min, max)` of bucket `index` of `level`; `(0, 0)` outside the level — a bucket
    /// the level does not have is silence, never a panic.
    fn pair(&self, level: usize, index: usize) -> (i16, i16) {
        self.0
            .level(level)
            .get(index)
            .map_or((0, 0), |pair| (pair.min, pair.max))
    }
}

/// How tall one lane of the waveform view is, in logical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LaneHeight {
    /// The compact height: as many lanes as fit.
    Compact,
    /// The default height.
    Normal,
    /// The tall height: one lane fills the view.
    Tall,
    /// A height the user dragged the lane's bottom edge to.
    Custom(f32),
}

impl LaneHeight {
    /// The height in pixels: `36` compact, `64` normal, `110` tall.
    ///
    /// A custom height is clamped to `24…240`; a custom height that is not a real number
    /// (arithmetic that went wrong somewhere upstream) falls back to the normal height
    /// rather than handing a `NaN` to the layout.
    pub fn px(self) -> f32 {
        match self {
            LaneHeight::Compact => 36.0,
            LaneHeight::Normal => 64.0,
            LaneHeight::Tall => 110.0,
            LaneHeight::Custom(px) if px.is_finite() => px.clamp(24.0, 240.0),
            LaneHeight::Custom(_) => 64.0,
        }
    }
}

/// Which tab of the bottom area is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomTab {
    /// The waveform editor.
    Editor,
    /// The effects rack of the selected stem (or the master).
    Rack,
}

/// A timeline gesture: the headless twin of the ui-kit's `TimelineEvent`.
///
/// The region bar and the ruler emit `TimelineEvent` (behind the `gui` feature); the
/// `TryFrom` conversion at the bottom of this module turns it into a `Gesture`, so the
/// mapping to commands is testable without a window.
#[derive(Debug, Clone, PartialEq)]
pub enum Gesture {
    /// A plain click on the ruler: put the playhead at this frame.
    Seek(u64),
    /// A loop drag was released over this frame range (ordered, `start <= end`).
    LoopSet {
        /// The earlier frame of the drag.
        start: u64,
        /// The later frame of the drag.
        end: u64,
    },
    /// A region drag started.
    Begin,
    /// The region drag's current request.
    Drag(DragOutcome),
    /// The region drag was released: the gesture is one undo step.
    End,
    /// Esc cancelled the region drag: the project goes back to where the gesture began
    /// and **no** undo step is recorded.
    Cancel,
    /// A region was clicked without being dragged.
    Clicked(u32),
    /// A region was double-clicked: loop it.
    Loop(u32),
}

/// What the Editor tab decides, headless.
///
/// The views read these fields and hand their events back as [`Gesture`]s; nothing here
/// talks to a port or sends a command by itself.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorState {
    /// Which part of the project the timeline shows.
    pub viewport: Viewport,
    /// How tall the lanes are.
    pub lane: LaneHeight,
    /// Whether the view pages along with the playhead while the transport plays.
    pub follow: bool,
    /// Which tab of the bottom area is open.
    pub tab: BottomTab,
    /// The region the open gesture created, once the application reported it.
    creating: Option<RegionId>,
    /// Whether a region gesture is open.
    in_gesture: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorState {
    /// The editor state of a fresh window: the editor tab, normal lanes, the view
    /// follows the playhead, and a viewport that holds one frame until the first
    /// [`EditorState::sync`].
    ///
    /// The finest peaks level is the closest zoom (spec section 4), so the viewport's
    /// minimum frames-per-pixel is [`PEAK_BASE_FRAMES`].
    pub fn new() -> Self {
        Self {
            viewport: Viewport::new(1, 1.0, f64::from(PEAK_BASE_FRAMES)),
            lane: LaneHeight::Normal,
            follow: true,
            tab: BottomTab::Editor,
            creating: None,
            in_gesture: false,
        }
    }

    /// Opens one tab of the bottom area (spec W5): the tab buttons ask for it.
    pub fn show(&mut self, tab: BottomTab) {
        self.tab = tab;
    }

    /// Picking a stem's effects in the mixer opens the Rack tab, whose chain is
    /// that stem's (spec W5, the `M ▾` control).
    pub fn stem_selected(&mut self) {
        self.tab = BottomTab::Rack;
    }

    /// Keeps the viewport in step with the model and the window.
    ///
    /// The timeline covers the whole project: the transport's length, or the end of the
    /// last region when a region reaches further (a legacy import places its regions
    /// before any audio is ready). A view that was showing everything keeps showing
    /// everything; while the transport plays and `follow` is on, the view pages along
    /// with the playhead.
    pub fn sync(&mut self, model: &AppModel, width_px: f32) {
        let regions_end = model
            .regions
            .iter()
            .map(|region| region.end.0)
            .max()
            .unwrap_or(0);
        let total = model.transport.length.0.max(regions_end).max(1);
        if self.viewport.total_frames() != total {
            let was_fitted = self.viewport.frames_per_px() * f64::from(self.viewport.width_px())
                >= self.viewport.total_frames() as f64;
            self.viewport.set_total(total);
            if was_fitted {
                self.viewport.fit();
            }
        }
        if (self.viewport.width_px() - width_px).abs() > 0.5 {
            self.viewport.set_width(width_px);
        }
        if self.follow && model.transport.playing {
            self.viewport.follow(model.transport.position.0);
        }
    }

    /// The commands one gesture asks for, in order.
    ///
    /// A drag is one undo step: `Begin` … `End`. [`Gesture::Cancel`] is
    /// [`Command::CancelGesture`], which restores the project as it was when the gesture
    /// began and records **no** undo step: the region a create drag added lives in that
    /// snapshot and disappears with it, which is why the gesture's own state is cleared
    /// the same way [`Gesture::End`] clears it.
    ///
    /// A click selects in the view (not a command) and then seeks to the region's start;
    /// a double-click loops the region.
    pub fn commands_for(&mut self, gesture: Gesture, model: &AppModel) -> Vec<Command> {
        match gesture {
            Gesture::Seek(frame) => vec![Command::Seek(FrameCount(frame))],
            Gesture::LoopSet { start, end } => loop_span(start, end)
                .map_or_else(Vec::new, |loop_region| {
                    vec![Command::SetLoop(Some(loop_region))]
                }),
            Gesture::Begin => {
                self.in_gesture = true;
                vec![Command::BeginGesture]
            }
            Gesture::Drag(outcome) => self.drag_commands(outcome),
            Gesture::End => {
                self.close_gesture();
                vec![Command::EndGesture]
            }
            Gesture::Cancel => {
                self.close_gesture();
                vec![Command::CancelGesture]
            }
            Gesture::Clicked(key) => region_of(model, key)
                .map_or_else(Vec::new, |region| vec![Command::Seek(region.start)]),
            Gesture::Loop(key) => region_of(model, key)
                .and_then(|region| loop_span(region.start.0, region.end.0))
                .map_or_else(Vec::new, |loop_region| {
                    vec![Command::SetLoop(Some(loop_region))]
                }),
        }
    }

    /// Notes what an event means for the open gesture.
    ///
    /// The region a create drag asked for only exists a moment later, reported as
    /// [`Event::RegionAdded`]; the editor remembers its id so the drags that follow
    /// resize *that* region instead of asking for another one. An event outside a
    /// gesture changes nothing. [`Event::ProjectClosed`] closes the gesture: the
    /// state belongs to the project that is gone.
    pub fn note_event(&mut self, event: &Event) {
        if let Event::ProjectClosed = event {
            // A project closed mid-drag takes the gesture state with it: `in_gesture`
            // and `creating` would survive into the next project, where a
            // `RegionAdded` from an unrelated source could be absorbed as "the region
            // this gesture created".
            self.close_gesture();
            return;
        }
        if let Event::RegionAdded(id) = event
            && self.in_gesture
        {
            self.creating = Some(*id);
        }
    }

    /// The commands of one drag step.
    ///
    /// The first `Create` of a gesture asks for a new region; once the application
    /// reported the region it created ([`EditorState::note_event`]), the drags that
    /// follow resize that region — one gesture, one undo step.
    fn drag_commands(&mut self, outcome: DragOutcome) -> Vec<Command> {
        match outcome {
            DragOutcome::Create { start, end } => match self.creating {
                Some(region) => vec![Command::ResizeRegion {
                    region,
                    start: FrameCount(start),
                    end: FrameCount(end),
                }],
                None => vec![Command::AddRegion {
                    start: FrameCount(start),
                    end: FrameCount(end),
                }],
            },
            DragOutcome::Move { key, start } => vec![Command::MoveRegion {
                region: RegionId(key),
                start: FrameCount(start),
            }],
            DragOutcome::Resize { key, start, end } => vec![Command::ResizeRegion {
                region: RegionId(key),
                start: FrameCount(start),
                end: FrameCount(end),
            }],
            DragOutcome::Nothing => Vec::new(),
        }
    }

    /// Closes the open gesture: it is over, and so is the region it created.
    fn close_gesture(&mut self) {
        self.in_gesture = false;
        self.creating = None;
    }
}

/// A loop over `[start, end)`, or `None` for a range that is not one.
///
/// The ruler orders its release (`start <= end`), but a drag that moved past the click
/// threshold and not past one frame releases a zero-frame range: that is no `LoopRegion`
/// at all, and the loop simply stays as it is.
fn loop_span(start: u64, end: u64) -> Option<LoopRegion> {
    LoopRegion::new(FrameCount(start), FrameCount(end)).ok()
}

/// The region the timeline's host key `key` names (the app uses the region id).
fn region_of(model: &AppModel, key: u32) -> Option<&RegionView> {
    model.regions.iter().find(|region| region.id.0 == key)
}

/// Converts one timeline event of the `gui` views into the headless [`Gesture`].
///
/// Everything maps one to one; the loop *preview* is `Err(())`: the ruler draws it
/// itself and it asks for no command.
#[cfg(feature = "gui")]
impl TryFrom<infamous_ui_kit::gui::TimelineEvent> for Gesture {
    type Error = ();

    fn try_from(event: infamous_ui_kit::gui::TimelineEvent) -> Result<Self, Self::Error> {
        use infamous_ui_kit::gui::TimelineEvent as Timeline;
        Ok(match event {
            Timeline::Seek(frame) => Gesture::Seek(frame),
            Timeline::LoopPreview { .. } => return Err(()),
            Timeline::LoopSet { start, end } => Gesture::LoopSet { start, end },
            Timeline::RegionGestureBegin => Gesture::Begin,
            Timeline::RegionDrag(outcome) => Gesture::Drag(outcome),
            Timeline::RegionGestureEnd => Gesture::End,
            Timeline::RegionGestureCancel => Gesture::Cancel,
            Timeline::RegionClicked(key) => Gesture::Clicked(key),
            Timeline::RegionLoop(key) => Gesture::Loop(key),
        })
    }
}

/// The labels the region bar draws, from the model.
///
/// The key is the region id — the same key the gestures come back with. `past_end`
/// marks a region that reaches past the project end (the bar draws it dimmed); a
/// project with no length has no end to pass, so nothing is past it then.
#[cfg(feature = "gui")]
pub fn region_labels(model: &AppModel) -> Vec<infamous_ui_kit::gui::RegionLabel> {
    let length = model.transport.length.0;
    model
        .regions
        .iter()
        .map(|region| infamous_ui_kit::gui::RegionLabel {
            key: region.id.0,
            start: region.start.0,
            end: region.end.0,
            name: region.name.clone(),
            colour: region.colour,
            selected: model.selected_region == Some(region.id),
            past_end: length > 0 && region.end.0 > length,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use infamous_application::{Command, Event};
    use infamous_domain::{AppSettings, LoopRegion, RegionId};
    use infamous_ui_kit::timeline::DragOutcome;
    use infamous_units::FrameCount;

    use super::*;
    use crate::model::{AppModel, RegionView};

    fn model_with_region() -> AppModel {
        let mut m = AppModel::new(AppSettings::default());
        m.transport.length = FrameCount(48_000 * 10);
        m.regions = vec![RegionView {
            id: RegionId(3),
            name: "Verse".into(),
            colour: 3,
            start: FrameCount(1_000),
            end: FrameCount(2_000),
            looping: false,
            stems: Default::default(),
        }];
        m
    }

    #[test]
    fn a_create_drag_adds_once_then_resizes_the_new_region() {
        let m = model_with_region();
        let mut e = EditorState::new();
        assert_eq!(
            e.commands_for(Gesture::Begin, &m),
            vec![Command::BeginGesture]
        );
        assert_eq!(
            e.commands_for(
                Gesture::Drag(DragOutcome::Create { start: 10, end: 20 }),
                &m
            ),
            vec![Command::AddRegion {
                start: FrameCount(10),
                end: FrameCount(20)
            }]
        );
        e.note_event(&Event::RegionAdded(RegionId(7)));
        assert_eq!(
            e.commands_for(
                Gesture::Drag(DragOutcome::Create { start: 10, end: 40 }),
                &m
            ),
            vec![Command::ResizeRegion {
                region: RegionId(7),
                start: FrameCount(10),
                end: FrameCount(40)
            }]
        );
        assert_eq!(e.commands_for(Gesture::End, &m), vec![Command::EndGesture]);
        // The next gesture starts fresh.
        e.commands_for(Gesture::Begin, &m);
        assert!(matches!(
            e.commands_for(Gesture::Drag(DragOutcome::Create { start: 1, end: 2 }), &m)
                .as_slice(),
            [Command::AddRegion { .. }]
        ));
    }

    /// Every gesture maps to exactly its own command (the round-10 review: the suite
    /// exercised `Create`, `Cancel`, `Clicked`, `Loop` and `LoopSet`, but never fed
    /// `Move`, `Resize`, `Nothing` or a bare `Seek` — a swapped start/end, a wrong
    /// region field, or a `Nothing` that returns a command would have passed).
    #[test]
    fn every_drag_outcome_and_a_seek_map_to_their_own_command() {
        let m = model_with_region();
        let mut e = EditorState::new();
        let cases = [
            (Gesture::Seek(42), vec![Command::Seek(FrameCount(42))]),
            (
                Gesture::Drag(DragOutcome::Create { start: 10, end: 20 }),
                vec![Command::AddRegion {
                    start: FrameCount(10),
                    end: FrameCount(20),
                }],
            ),
            (
                Gesture::Drag(DragOutcome::Move { key: 3, start: 7 }),
                vec![Command::MoveRegion {
                    region: RegionId(3),
                    start: FrameCount(7),
                }],
            ),
            (
                Gesture::Drag(DragOutcome::Resize {
                    key: 3,
                    start: 7,
                    end: 11,
                }),
                vec![Command::ResizeRegion {
                    region: RegionId(3),
                    start: FrameCount(7),
                    end: FrameCount(11),
                }],
            ),
            (Gesture::Drag(DragOutcome::Nothing), Vec::new()),
        ];
        for (gesture, expected) in cases {
            assert_eq!(
                e.commands_for(gesture.clone(), &m),
                expected,
                "{gesture:?} must ask for exactly its own command"
            );
        }
    }

    /// Esc mid-drag is a cancelled gesture: [`Command::CancelGesture`] restores the
    /// project to where the gesture began and records **no** undo step — the review note
    /// of round 4 named exactly this chain (`RegionGestureCancel` → `Cancel` →
    /// `CancelGesture`) as the one that keeps a cancelled drag out of the history.
    #[test]
    fn cancel_is_a_cancelled_gesture() {
        let m = model_with_region();
        let mut e = EditorState::new();
        e.commands_for(Gesture::Begin, &m);
        assert_eq!(
            e.commands_for(Gesture::Cancel, &m),
            vec![Command::CancelGesture]
        );
    }

    /// A cancelled create drag forgets the region it created: the next gesture adds a
    /// region again instead of resizing the one the cancelled snapshot took away.
    #[test]
    fn a_cancelled_create_drag_forgets_the_region_it_created() {
        let m = model_with_region();
        let mut e = EditorState::new();
        e.commands_for(Gesture::Begin, &m);
        e.commands_for(Gesture::Drag(DragOutcome::Create { start: 5, end: 9 }), &m);
        e.note_event(&Event::RegionAdded(RegionId(8)));
        assert_eq!(
            e.commands_for(Gesture::Cancel, &m),
            vec![Command::CancelGesture]
        );
        e.commands_for(Gesture::Begin, &m);
        // The cancelled gesture's region is not resized any more: the next create drag
        // adds a region.
        assert!(matches!(
            e.commands_for(Gesture::Drag(DragOutcome::Create { start: 1, end: 2 }), &m)
                .as_slice(),
            [Command::AddRegion { .. }]
        ));
    }

    #[test]
    fn a_click_seeks_to_the_region_and_a_double_click_loops_it() {
        let m = model_with_region();
        let mut e = EditorState::new();
        assert_eq!(
            e.commands_for(Gesture::Clicked(3), &m),
            vec![Command::Seek(FrameCount(1_000))]
        );
        assert_eq!(
            e.commands_for(Gesture::Loop(3), &m),
            vec![Command::SetLoop(Some(
                LoopRegion::new(FrameCount(1_000), FrameCount(2_000)).unwrap()
            ))]
        );
        assert!(
            e.commands_for(Gesture::Loop(99), &m).is_empty(),
            "an unknown key does nothing"
        );
        assert!(
            e.commands_for(Gesture::Clicked(99), &m).is_empty(),
            "an unknown key does nothing"
        );
    }

    /// A project closed mid-drag takes the gesture state with it: `in_gesture`/`creating`
    /// would otherwise survive into the next project, where a `RegionAdded` from an
    /// unrelated source could be absorbed as "the region this gesture created" (the
    /// round-10 review note).
    #[test]
    fn a_closed_project_forgets_the_open_gesture() {
        let m = model_with_region();
        let mut e = EditorState::new();
        e.commands_for(Gesture::Begin, &m);
        e.note_event(&Event::RegionAdded(RegionId(8)));
        e.note_event(&Event::ProjectClosed);
        // No gesture is open now: a RegionAdded from an unrelated source is not absorbed.
        e.note_event(&Event::RegionAdded(RegionId(9)));
        e.commands_for(Gesture::Begin, &m);
        // The new gesture's create drag adds a region again (its `creating` was cleared).
        assert!(matches!(
            e.commands_for(Gesture::Drag(DragOutcome::Create { start: 1, end: 2 }), &m)
                .as_slice(),
            [Command::AddRegion { .. }]
        ));
    }

    /// The ruler can release a loop drag that ends where it started (it moved past the
    /// click threshold but not past one frame): a span of zero frames is no `LoopRegion`
    /// at all, so the loop stays as it is. A real range sets the loop.
    #[test]
    fn an_empty_loop_drag_changes_nothing() {
        let m = model_with_region();
        let mut e = EditorState::new();
        assert!(
            e.commands_for(
                Gesture::LoopSet {
                    start: 1_000,
                    end: 1_000
                },
                &m
            )
            .is_empty()
        );
        assert_eq!(
            e.commands_for(
                Gesture::LoopSet {
                    start: 1_000,
                    end: 2_000
                },
                &m
            ),
            vec![Command::SetLoop(Some(
                LoopRegion::new(FrameCount(1_000), FrameCount(2_000)).unwrap()
            ))]
        );
    }

    #[test]
    fn the_viewport_covers_the_audio_and_every_region() {
        let mut m = model_with_region();
        m.regions[0].end = FrameCount(48_000 * 20);
        let mut e = EditorState::new();
        e.sync(&m, 1_000.0);
        assert_eq!(e.viewport.total_frames(), 48_000 * 20);
        assert_eq!(e.viewport.width_px(), 1_000.0);
    }

    #[test]
    fn follow_pages_only_while_playing() {
        let mut m = model_with_region();
        let mut e = EditorState::new();
        e.sync(&m, 100.0);
        e.viewport.zoom_at(0.0, 100.0);
        m.transport.position = FrameCount(48_000 * 9);
        e.sync(&m, 100.0);
        assert_eq!(e.viewport.start(), 0.0, "paused: the view stays");
        m.transport.playing = true;
        e.sync(&m, 100.0);
        assert!(e.viewport.start() > 0.0);
    }

    /// Picking a stem's effects opens the Rack tab, and the Editor tab can be shown
    /// again (spec W5: the bottom area has the two tabs, and opening a stem's effects
    /// — the `M ▾` control in the mixer — switches to the Rack tab).
    #[test]
    fn picking_a_stems_effects_shows_the_rack() {
        let mut e = EditorState::new();
        assert_eq!(e.tab, BottomTab::Editor, "the editor is the default tab");
        e.stem_selected();
        assert_eq!(e.tab, BottomTab::Rack);
        e.show(BottomTab::Editor);
        assert_eq!(e.tab, BottomTab::Editor);
    }

    #[test]
    fn lane_heights_are_clamped() {
        assert_eq!(LaneHeight::Custom(5.0).px(), 24.0);
        assert_eq!(LaneHeight::Custom(500.0).px(), 240.0);
        assert_eq!(LaneHeight::Normal.px(), 64.0);
        assert_eq!(LaneHeight::Compact.px(), 36.0);
        assert_eq!(LaneHeight::Tall.px(), 110.0);
        assert_eq!(
            LaneHeight::Custom(f32::NAN).px(),
            64.0,
            "a NaN height is not handed to the layout"
        );
    }

    #[test]
    fn a_waveform_answers_the_timeline_model() {
        let mut b = infamous_dsp::PeakBuilder::new(1);
        b.push(&[0.5; 1_000]);
        let w = Waveform(Arc::new(b.finish()));
        use infamous_ui_kit::timeline::PeakLevels;
        assert_eq!(
            (w.frames(), w.bucket_frames(0), w.level_len(0)),
            (1_000, 128, 8)
        );
        assert_eq!(w.pair(0, 0).1, infamous_dsp::to_peak_sample(0.5));
    }

    #[test]
    fn a_waveform_of_an_impossible_bucket_is_silence() {
        let mut b = infamous_dsp::PeakBuilder::new(1);
        b.push(&[0.5; 10]);
        let w = Waveform(Arc::new(b.finish()));
        use infamous_ui_kit::timeline::PeakLevels;
        assert_eq!(
            w.pair(0, 99),
            (0, 0),
            "a bucket outside the level is silence"
        );
        assert_eq!(
            w.pair(99, 0),
            (0, 0),
            "a level that does not exist is silence"
        );
    }

    /// The pieces the `gui` views hand over. They need no window: a `TimelineEvent` is
    /// converted and a label list is built, both as pure functions.
    #[cfg(feature = "gui")]
    mod gui {
        use infamous_ui_kit::gui::TimelineEvent;
        use infamous_ui_kit::timeline::DragOutcome;
        use infamous_units::FrameCount;

        use super::*;

        /// The chain the round-4 review note asks to keep visible: `RegionGestureCancel`
        /// becomes `Gesture::Cancel`, which `commands_for` maps to
        /// `Command::CancelGesture` (Task 6), so a cancelled drag records no undo step.
        #[test]
        fn the_timeline_events_map_to_gestures() {
            assert_eq!(
                Gesture::try_from(TimelineEvent::Seek(7)),
                Ok(Gesture::Seek(7))
            );
            assert_eq!(
                Gesture::try_from(TimelineEvent::LoopSet { start: 1, end: 2 }),
                Ok(Gesture::LoopSet { start: 1, end: 2 })
            );
            assert_eq!(
                Gesture::try_from(TimelineEvent::RegionGestureBegin),
                Ok(Gesture::Begin)
            );
            assert_eq!(
                Gesture::try_from(TimelineEvent::RegionDrag(DragOutcome::Create {
                    start: 3,
                    end: 4
                })),
                Ok(Gesture::Drag(DragOutcome::Create { start: 3, end: 4 }))
            );
            assert_eq!(
                Gesture::try_from(TimelineEvent::RegionGestureEnd),
                Ok(Gesture::End)
            );
            assert_eq!(
                Gesture::try_from(TimelineEvent::RegionGestureCancel),
                Ok(Gesture::Cancel),
                "Esc mid-drag: the gesture is cancelled, not ended"
            );
            assert_eq!(
                Gesture::try_from(TimelineEvent::RegionClicked(5)),
                Ok(Gesture::Clicked(5))
            );
            assert_eq!(
                Gesture::try_from(TimelineEvent::RegionLoop(6)),
                Ok(Gesture::Loop(6))
            );
            assert_eq!(
                Gesture::try_from(TimelineEvent::LoopPreview { start: 1, end: 2 }),
                Err(()),
                "the ruler draws the preview itself; there is no command for it"
            );
        }

        /// A cancelled gesture maps to `CancelGesture` end to end, and the whole mapping
        /// of the timeline events reaches the commands the undo history is built from.
        #[test]
        fn a_cancelled_timeline_event_becomes_a_cancelled_gesture_command() {
            let m = model_with_region();
            let mut e = EditorState::new();
            let commands: Vec<Command> = [
                TimelineEvent::RegionGestureBegin,
                TimelineEvent::RegionGestureCancel,
            ]
            .into_iter()
            .filter_map(|event| Gesture::try_from(event).ok())
            .flat_map(|gesture| e.commands_for(gesture, &m))
            .collect();
            assert_eq!(
                commands,
                vec![Command::BeginGesture, Command::CancelGesture]
            );
        }

        #[test]
        fn region_labels_carry_the_selection_and_the_reach_past_the_end() {
            let mut m = model_with_region();
            m.selected_region = Some(RegionId(3));
            let labels = region_labels(&m);
            assert_eq!(labels.len(), 1);
            let label = &labels[0];
            assert_eq!(
                (
                    label.key,
                    label.start,
                    label.end,
                    label.colour,
                    label.selected,
                    label.past_end
                ),
                (3, 1_000, 2_000, 3, true, false)
            );
            assert_eq!(label.name, "Verse");

            m.transport.length = FrameCount(1_500);
            assert!(
                region_labels(&m)[0].past_end,
                "the region reaches past the end"
            );
            m.transport.length = FrameCount(0);
            assert!(
                !region_labels(&m)[0].past_end,
                "without a length there is no end to pass"
            );
            m.transport.length = FrameCount(2_000);
            assert!(!region_labels(&m)[0].past_end, "the end itself is inside");
        }
    }
}
