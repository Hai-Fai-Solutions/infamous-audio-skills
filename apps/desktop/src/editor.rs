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
use infamous_domain::{LoopRegion, RegionId, StemId};
use infamous_dsp::{PEAK_BASE_FRAMES, PeakPyramid};
use infamous_ui_kit::timeline::{DragOutcome, PeakLevels, Viewport};
use infamous_units::FrameCount;

use crate::model::{AppModel, RegionView, StemView};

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

/// What a wheel notch does in the editor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WheelAction {
    /// Scroll the timeline by this many logical pixels.
    ScrollX(f32),
    /// Zoom around a pixel.
    Zoom {
        /// Where the pointer is.
        at_px: f32,
        /// Above 1 zooms in.
        factor: f64,
    },
    /// Not the timeline's: the lanes scroll vertically.
    PassOn,
}

/// Logical pixels one wheel notch scrolls.
pub const NOTCH_PX: f32 = 60.0;
/// The zoom of one notch.
const NOTCH_ZOOM: f64 = 1.25;

/// The action of a wheel event (`dy` > 0 is "up", one unit per notch; Vizia hands the
/// wheel through in lines, and a sideways wheel scrolls too).
pub fn wheel_action(dx: f32, dy: f32, ctrl_or_cmd: bool, shift: bool, at_px: f32) -> WheelAction {
    if shift {
        return WheelAction::PassOn;
    }
    if ctrl_or_cmd {
        let factor = if dy > 0.0 {
            NOTCH_ZOOM
        } else {
            1.0 / NOTCH_ZOOM
        };
        return WheelAction::Zoom { at_px, factor };
    }
    let amount = if dx.abs() > dy.abs() { dx } else { -dy };
    WheelAction::ScrollX(amount * NOTCH_PX)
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
    /// The width the timeline last reported (the waveform column's logical width, as
    /// the lanes area lays it out); the ruler, the region bar and the playhead share it.
    width_px: f32,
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
            width_px: 1.0,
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
            let was_fitted = self.fitted();
            self.viewport.set_total(total);
            if was_fitted {
                self.viewport.fit();
            }
        }
        if (self.viewport.width_px() - width_px).abs() > 0.5 {
            let was_fitted = self.fitted();
            self.viewport.set_width(width_px);
            // A view that was showing everything keeps showing everything: without the
            // re-fit the zoom stays where it was and a narrower window cuts the
            // project in half (round-10 review note: `was_fitted` was only ever
            // evaluated when the project's length changed).
            if was_fitted {
                self.viewport.fit();
            }
        }
        if self.follow && model.transport.playing {
            self.viewport.follow(model.transport.position.0);
        }
    }

    /// Whether the view currently shows the whole project.
    fn fitted(&self) -> bool {
        self.viewport.frames_per_px() * f64::from(self.viewport.width_px())
            >= self.viewport.total_frames() as f64
    }

    /// Notes the width the lanes area really laid out (the waveform column's logical
    /// width); the next [`EditorState::sync`] applies it to the viewport.
    pub fn note_width(&mut self, width_px: f32) {
        self.width_px = width_px;
    }

    /// The width the timeline last reported.
    pub fn width_px(&self) -> f32 {
        self.width_px
    }

    /// Zooms by `factor` around the middle of the view — the toolbar's `−` and `+`
    /// (the wheel zooms around the pointer instead, through
    /// [`EditorState::apply_wheel`]).
    pub fn zoom_centre(&mut self, factor: f64) {
        let centre = self.viewport.width_px() / 2.0;
        self.viewport.zoom_at(centre, factor);
    }

    /// Follow on ↔ off (the toolbar's Follow).
    pub fn toggle_follow(&mut self) {
        self.follow = !self.follow;
    }

    /// Applies a wheel action the view routed to the timeline.
    ///
    /// [`WheelAction::PassOn`] changes nothing: it is the lanes' own scroll, which the
    /// view passes on to the scrolling lanes area.
    pub fn apply_wheel(&mut self, action: WheelAction) {
        match action {
            WheelAction::ScrollX(px) => self.viewport.scroll_px(px),
            WheelAction::Zoom { at_px, factor } => self.viewport.zoom_at(at_px, factor),
            WheelAction::PassOn => {}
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

/// One lane of the editor: a stem's name, whether it is heard, and its waveform's state.
#[derive(Debug, Clone, PartialEq)]
pub struct LaneView {
    /// The stem the lane belongs to.
    pub stem: StemId,
    /// The stem's name, shown on the left of the lane.
    pub name: String,
    /// Whether the stem is heard: with no solo anywhere, everything but a muted stem;
    /// with a solo, only the soloed stems (spec: "lane headers dim when the stem is not
    /// audible").
    pub audible: bool,
    /// The waveform the lane draws.
    pub wave: LaneWave,
}

/// The headless twin of the ui-kit's `WaveState`.
///
/// The view turns this into a `WaveState` for the drawing code; the timeline itself
/// only reads frames, buckets and `(min, max)` pairs through [`Waveform`].
#[derive(Debug, Clone)]
pub enum LaneWave {
    /// The peaks job for the lane has not finished yet.
    Preparing,
    /// The peaks are here; the lane draws them.
    Ready(Arc<PeakPyramid>),
    /// There is no waveform to draw (no peaks and no job).
    Failed,
}

/// Two waveforms are the same picture when they hold the very same peaks.
///
/// The heartbeat compares the lanes thirty times a second, so the peaks compare by
/// identity (`Arc::ptr_eq`) and never by value: a deep compare would walk every bucket
/// of every stem on every tick, and a replaced pyramid is a new picture either way
/// (the same rule the drawing view uses for its redraw key).
impl PartialEq for LaneWave {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (LaneWave::Preparing, LaneWave::Preparing) => true,
            (LaneWave::Failed, LaneWave::Failed) => true,
            (LaneWave::Ready(one), LaneWave::Ready(other)) => Arc::ptr_eq(one, other),
            _ => false,
        }
    }
}

/// One lane per stem, in the project's order (spec W12).
///
/// A lane is `Ready` when [`AppModel::waveforms`] holds its cache entry — the key the
/// peaks job reported, so an undo that brings a stem back finds its waveform at once —
/// `Failed` when that key's job failed or when the stem claims to be ready while no
/// cache entry exists (nothing will arrive for it), and `Preparing` otherwise.
pub fn lane_views(model: &AppModel) -> Vec<LaneView> {
    let any_solo = model.stems.iter().any(|stem| stem.mix.solo);
    model
        .stems
        .iter()
        .map(|stem| LaneView {
            stem: stem.id,
            name: stem.name.clone(),
            audible: stem.mix.audible(any_solo),
            wave: wave_of(model, stem),
        })
        .collect()
}

/// The waveform state of one stem (the rule [`lane_views`] documents).
fn wave_of(model: &AppModel, stem: &StemView) -> LaneWave {
    let Some(key) = stem.cache_key.clone() else {
        return if stem.ready {
            LaneWave::Failed
        } else {
            LaneWave::Preparing
        };
    };
    if let Some(peaks) = model.waveforms.get(&key) {
        return LaneWave::Ready(Arc::clone(peaks));
    }
    if model.waveform_failed.contains(&key) {
        LaneWave::Failed
    } else {
        LaneWave::Preparing
    }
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

    /// A project with two prepared stems: `kick` (key `k1`) and `bass` (key `k2`).
    fn project_with_two_stems() -> infamous_domain::Project {
        use infamous_domain::{CacheKey, Channels, PreparedStem, Project, ProjectName, StemSource};
        use infamous_units::SampleRate;
        let mut p = Project::new(ProjectName::new("Two").unwrap(), SampleRate(48_000));
        let kick = p.add_stem("kick".into(), StemSource::default()).unwrap();
        let bass = p.add_stem("bass".into(), StemSource::default()).unwrap();
        for (stem, key) in [(kick, "k1"), (bass, "k2")] {
            p.set_prepared(
                stem,
                PreparedStem {
                    key: CacheKey(key.into()),
                    channels: Channels::Stereo,
                    frames: FrameCount(96_000),
                },
            )
            .unwrap();
        }
        p
    }

    /// The wheel maps to exactly what the editor asks for: scroll, zoom around the
    /// pointer, and the lanes' own vertical scroll is passed on (spec section 6: wheel
    /// scrolls the timeline, Shift+wheel the lanes, Ctrl+wheel zooms).
    #[test]
    fn the_wheel_scrolls_shift_passes_on_and_ctrl_zooms() {
        assert_eq!(
            wheel_action(0.0, -1.0, false, false, 10.0),
            WheelAction::ScrollX(60.0)
        );
        assert_eq!(
            wheel_action(0.0, 1.0, false, false, 10.0),
            WheelAction::ScrollX(-60.0)
        );
        assert_eq!(
            wheel_action(0.0, 1.0, false, true, 10.0),
            WheelAction::PassOn
        );
        assert_eq!(
            wheel_action(0.0, 1.0, true, false, 10.0),
            WheelAction::Zoom {
                at_px: 10.0,
                factor: 1.25
            }
        );
        assert_eq!(
            wheel_action(0.0, -1.0, true, false, 10.0),
            WheelAction::Zoom {
                at_px: 10.0,
                factor: 0.8
            },
            "1.0 / 1.25 is exactly 0.8 in f64"
        );
        assert_eq!(
            wheel_action(2.0, 0.0, false, false, 10.0),
            WheelAction::ScrollX(120.0),
            "a sideways wheel scrolls too"
        );
    }

    /// Every stem gets a lane, with the waveform state its cache entry says and with
    /// `Ready` carrying the very peaks the model holds (the round-10 note: `lane_views`
    /// and `AppModel::waveforms` need a real caller; this is the view path they feed).
    #[test]
    fn every_stem_has_a_lane_with_its_waveform_state() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ProjectChanged(Box::new(project_with_two_stems())));
        let key = m.stems[0].cache_key.clone().unwrap();
        m.apply(&Event::PeaksReady {
            key,
            peaks: Arc::new(infamous_dsp::PeakBuilder::new(1).finish()),
        });
        let lanes = lane_views(&m);
        assert_eq!(lanes.len(), 2);
        assert_eq!(lanes[0].name, "kick");
        assert_eq!(lanes[1].name, "bass");
        assert!(matches!(lanes[0].wave, LaneWave::Ready(_)));
        assert!(matches!(lanes[1].wave, LaneWave::Preparing));
    }

    /// A key whose job failed shows no waveform, and a stem that claims to be ready
    /// without a cache entry is `Failed` too: nothing will ever arrive for it.
    #[test]
    fn a_failed_key_or_a_ready_stem_without_one_is_failed() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ProjectChanged(Box::new(project_with_two_stems())));
        m.waveform_failed
            .insert(m.stems[0].cache_key.clone().unwrap());
        assert!(matches!(lane_views(&m)[0].wave, LaneWave::Failed));
        m.stems[1].cache_key = None;
        assert!(
            matches!(lane_views(&m)[1].wave, LaneWave::Failed),
            "ready with no cache entry: no waveform will arrive"
        );
    }

    /// Mute dims the stem's lane; a solo dims every lane that is not soloed (spec:
    /// "lane headers dim when the stem is not audible").
    #[test]
    fn a_muted_stem_has_a_dim_lane_and_solo_dims_the_others() {
        let mut m = AppModel::new(AppSettings::default());
        m.apply(&Event::ProjectChanged(Box::new(project_with_two_stems())));
        m.stems[1].mix.mute = true;
        assert_eq!(
            lane_views(&m).iter().map(|l| l.audible).collect::<Vec<_>>(),
            vec![true, false]
        );
        m.stems[1].mix.mute = false;
        m.stems[0].mix.solo = true;
        assert_eq!(
            lane_views(&m).iter().map(|l| l.audible).collect::<Vec<_>>(),
            vec![true, false],
            "a solo lets only the soloed stem through"
        );
    }

    /// A fitted view shows the whole project — and keeps showing it when the window
    /// narrows, because the project's length did not change (the round-10 review note
    /// warned that `was_fitted` was only re-evaluated when `total` moved). A zoom the
    /// user asked for is theirs: a later width change must not undo it.
    #[test]
    fn a_fitted_view_keeps_fitting_when_the_window_narrows() {
        let m = model_with_region();
        let mut e = EditorState::new();
        e.sync(&m, 1_000.0);
        assert_eq!(e.viewport.visible(), (0, 480_000), "fitted to the window");
        e.sync(&m, 400.0);
        assert_eq!(
            e.viewport.visible(),
            (0, 480_000),
            "a narrower window keeps showing everything"
        );
        e.viewport.zoom_at(200.0, 4.0);
        let zoomed = e.viewport.frames_per_px();
        e.sync(&m, 380.0);
        assert_eq!(
            e.viewport.frames_per_px(),
            zoomed,
            "a user zoom survives a width change"
        );
    }

    /// The width the lanes area lays out reaches the viewport through the heartbeat's
    /// `sync`, and the toolbar's zoom and follow act on the editor's own state.
    #[test]
    fn the_reported_width_reaches_the_viewport_and_the_toolbar_drives_the_state() {
        let m = model_with_region();
        let mut e = EditorState::new();
        e.note_width(640.0);
        assert_eq!(e.width_px(), 640.0);
        let width = e.width_px();
        e.sync(&m, width);
        assert_eq!(e.viewport.width_px(), 640.0);
        assert_eq!(
            e.viewport.visible(),
            (0, 480_000),
            "and it fits the project"
        );

        let fitted = e.viewport.frames_per_px();
        e.zoom_centre(1.5);
        assert_eq!(
            e.viewport.frames_per_px(),
            fitted / 1.5,
            "zoom in at the centre"
        );
        e.zoom_centre(1.0 / 1.5);
        assert_eq!(e.viewport.frames_per_px(), fitted, "zoom back out");

        assert!(e.follow, "follow is on at the start");
        e.toggle_follow();
        assert!(!e.follow);
    }

    /// A wheel action the view routed to the timeline scrolls or zooms; `PassOn` (the
    /// lanes' own vertical scroll) leaves the timeline alone.
    #[test]
    fn a_wheel_action_scrolls_or_zooms_and_passes_on_does_nothing() {
        let m = model_with_region();
        let mut e = EditorState::new();
        e.sync(&m, 1_000.0);
        // Fitted: 480 frames per px; one zoom of ×2 lands at 240 (the finest level the
        // peaks have is 128, so the wheel cannot go closer than that either).
        e.viewport.zoom_at(0.0, 2.0);
        let zoomed_in = e.viewport.frames_per_px();
        let before = e.viewport;
        e.apply_wheel(WheelAction::PassOn);
        assert_eq!(e.viewport, before, "PassOn changes nothing");
        e.apply_wheel(WheelAction::ScrollX(60.0));
        assert_eq!(e.viewport.start(), 60.0 * zoomed_in);
        e.apply_wheel(WheelAction::Zoom {
            at_px: 500.0,
            factor: 1.5,
        });
        assert_eq!(
            e.viewport.frames_per_px(),
            160.0,
            "the wheel zooms in around the pointer"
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
