# Task 1 — `domain`: `RegionId`, `RegionName`, `RegionColour`, `RegionSpan`, `Region`

> Task 1 of the waveform editor plan. Read [`shared-constraints.md`](shared-constraints.md) first.
>
> **Depends on:** 0 · **Can run in parallel with:** 3, 8, 14 · **Shared files:** `crates/domain/src/lib.rs` (one `mod` line, one `pub use`)

The value types of a region, each holding its own rule, so no other code can build an invalid one
(spec section 2, W9, W10).

**Files:**
- Create: `crates/domain/src/region.rs`
- Modify: `crates/domain/src/lib.rs`

**Interfaces:**
- Consumes: `infamous_units::FrameCount`, `crate::StemId`.
- Produces (all `pub`, re-exported from `infamous_domain`):
  - `RegionId(pub u32)` — `Copy, Ord, Hash`
  - `RegionName` — `RegionName::new(&str) -> Result<RegionName, NameError>`, `RegionName::numbered(RegionId) -> RegionName` (`"Region 7"`), `as_str() -> &str`
  - `RegionColour` — `RegionColour::new(u8) -> Result<RegionColour, RegionError>`, `RegionColour::for_id(RegionId) -> RegionColour` (id mod 8), `index() -> u8`
  - `RegionSpan` — `RegionSpan::new(start: FrameCount, end: FrameCount) -> Result<RegionSpan, RegionError>`, `start()`, `end()`, `len() -> u64`, `moved_to(start) -> RegionSpan` (keeps the length, saturating)
  - `Region { pub id, pub name, pub colour, pub span, pub looping, pub stems: BTreeSet<StemId> }`
  - `display_name(&str) -> Result<String, NameError>` — the shared rule for region and stem names
  - `NameError::{Empty, TooLong}`, `RegionError::{Empty, ColourOutOfRange(u8)}`
  - `pub const MAX_REGIONS: usize = 256`, `MAX_NAME_CHARS: usize = 64`, `REGION_COLOURS: u8 = 8`

- [x] **Step 1: Write the failing tests**

Create `crates/domain/src/region.rs` with only the tests module:

```rust
//! Regions: named spans of the timeline, in project frames (spec section 2).

#[cfg(test)]
mod tests {
    use super::*;
    use infamous_units::FrameCount;

    #[test]
    fn a_name_is_trimmed_and_must_not_be_empty() {
        assert_eq!(display_name("  Chorus 2 ").unwrap(), "Chorus 2");
        assert_eq!(display_name("   "), Err(NameError::Empty));
        assert_eq!(display_name(""), Err(NameError::Empty));
    }

    #[test]
    fn a_name_has_at_most_sixty_four_characters_not_bytes() {
        let ok: String = "ü".repeat(MAX_NAME_CHARS);
        assert_eq!(display_name(&ok).unwrap().chars().count(), MAX_NAME_CHARS);
        let long: String = "a".repeat(MAX_NAME_CHARS + 1);
        assert_eq!(display_name(&long), Err(NameError::TooLong));
    }

    #[test]
    fn control_characters_become_spaces() {
        assert_eq!(display_name("a\tb\nc").unwrap(), "a b c");
    }

    #[test]
    fn a_new_region_is_numbered_after_its_id() {
        assert_eq!(RegionName::numbered(RegionId(7)).as_str(), "Region 7");
        assert_eq!(RegionColour::for_id(RegionId(9)).index(), 1);
    }

    #[test]
    fn a_colour_is_one_of_eight() {
        assert!(RegionColour::new(7).is_ok());
        assert_eq!(RegionColour::new(8), Err(RegionError::ColourOutOfRange(8)));
    }

    #[test]
    fn a_span_must_end_after_it_starts() {
        assert_eq!(
            RegionSpan::new(FrameCount(10), FrameCount(10)),
            Err(RegionError::Empty)
        );
        assert_eq!(
            RegionSpan::new(FrameCount(10), FrameCount(5)),
            Err(RegionError::Empty)
        );
        let span = RegionSpan::new(FrameCount(10), FrameCount(30)).unwrap();
        assert_eq!((span.start(), span.end(), span.len()), (FrameCount(10), FrameCount(30), 20));
    }

    #[test]
    fn moving_a_span_keeps_its_length() {
        let span = RegionSpan::new(FrameCount(10), FrameCount(30)).unwrap();
        let moved = span.moved_to(FrameCount(100));
        assert_eq!((moved.start(), moved.end()), (FrameCount(100), FrameCount(120)));
    }

    #[test]
    fn moving_to_the_end_of_the_frame_space_saturates_instead_of_wrapping() {
        let span = RegionSpan::new(FrameCount(0), FrameCount(10)).unwrap();
        let moved = span.moved_to(FrameCount(u64::MAX - 3));
        assert!(moved.end() > moved.start(), "never inverted");
        assert_eq!(moved.end(), FrameCount(u64::MAX));
        assert_eq!(moved.len(), 10);
    }
}
```

Add to `crates/domain/src/lib.rs`: `mod region;` and
`pub use region::{MAX_NAME_CHARS, MAX_REGIONS, NameError, REGION_COLOURS, Region, RegionColour, RegionError, RegionId, RegionName, RegionSpan, display_name};`

- [x] **Step 2: Run the tests to see them fail**

Run: `cargo test -p infamous-domain region::`
Expected: FAIL to compile — `display_name`, `RegionName`, `RegionSpan` … not found.

- [x] **Step 3: Implement**

Put above the tests module in `region.rs`:

```rust
use std::collections::BTreeSet;

use infamous_units::FrameCount;

use crate::StemId;

/// A project holds at most this many regions.
pub const MAX_REGIONS: usize = 256;
/// A region or stem name has at most this many characters (not bytes).
pub const MAX_NAME_CHARS: usize = 64;
/// The number of region colours (the palette of the theme, `--ui-region-0` … `-7`).
pub const REGION_COLOURS: u8 = 8;

/// Identifies a region within a project; never reused in a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegionId(pub u32);

/// Why a name was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    /// Nothing is left after trimming.
    #[error("a name must not be empty")]
    Empty,
    /// More than [`MAX_NAME_CHARS`] characters.
    #[error("a name has at most {MAX_NAME_CHARS} characters")]
    TooLong,
}

/// Why a region value was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RegionError {
    /// The span does not end after it starts.
    #[error("a region must end after it starts")]
    Empty,
    /// The colour is not one of the [`REGION_COLOURS`].
    #[error("region colour {0} is not one of the {REGION_COLOURS} colours")]
    ColourOutOfRange(u8),
}

/// The rule for every display name (regions and stems): control characters become spaces, the
/// result is trimmed, it is not empty and has at most [`MAX_NAME_CHARS`] characters.
pub fn display_name(raw: &str) -> Result<String, NameError> {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return Err(NameError::Empty);
    }
    if trimmed.chars().count() > MAX_NAME_CHARS {
        return Err(NameError::TooLong);
    }
    Ok(trimmed.to_owned())
}

/// The name of a region; always valid by [`display_name`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionName(String);

impl RegionName {
    /// A name checked by [`display_name`].
    pub fn new(raw: &str) -> Result<Self, NameError> {
        display_name(raw).map(Self)
    }

    /// The default name of a new region: `Region <id>`.
    pub fn numbered(id: RegionId) -> Self {
        Self(format!("Region {}", id.0))
    }

    /// The name as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One of the [`REGION_COLOURS`] palette entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegionColour(u8);

impl RegionColour {
    /// The palette entry `index`.
    pub fn new(index: u8) -> Result<Self, RegionError> {
        if index < REGION_COLOURS {
            Ok(Self(index))
        } else {
            Err(RegionError::ColourOutOfRange(index))
        }
    }

    /// The default colour of a new region: its id modulo the palette size.
    pub fn for_id(id: RegionId) -> Self {
        // `% 8` is below 8, so the cast cannot truncate.
        Self((id.0 % u32::from(REGION_COLOURS)) as u8)
    }

    /// The palette index, 0…7.
    pub fn index(self) -> u8 {
        self.0
    }
}

/// `[start, end)` in project frames, `end > start`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionSpan {
    start: FrameCount,
    end: FrameCount,
}

impl RegionSpan {
    /// A span over `[start, end)`.
    pub fn new(start: FrameCount, end: FrameCount) -> Result<Self, RegionError> {
        if end <= start {
            return Err(RegionError::Empty);
        }
        Ok(Self { start, end })
    }

    /// The first frame.
    pub fn start(self) -> FrameCount {
        self.start
    }

    /// The frame after the last one.
    pub fn end(self) -> FrameCount {
        self.end
    }

    /// The length in frames (never 0).
    pub fn len(self) -> u64 {
        self.end.0 - self.start.0
    }

    /// The same length starting at `start`; at the end of the frame space the span is pushed
    /// back so it keeps its length instead of wrapping.
    pub fn moved_to(self, start: FrameCount) -> Self {
        let len = self.len();
        let start = start.0.min(u64::MAX - len);
        Self {
            start: FrameCount(start),
            end: FrameCount(start + len),
        }
    }
}

/// A named span of the timeline (spec section 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    /// Unique in the project; never reused.
    pub id: RegionId,
    /// What the user calls it.
    pub name: RegionName,
    /// Its palette colour.
    pub colour: RegionColour,
    /// Where it is.
    pub span: RegionSpan,
    /// Whether its export offers repetitions by default.
    pub looping: bool,
    /// The stems its export renders; empty means all stems (W10).
    pub stems: BTreeSet<StemId>,
}
```

`len` on a type without `is_empty` trips `clippy::len_without_is_empty`; a span is never empty, so
add `#[allow(clippy::len_without_is_empty)]` on `impl RegionSpan` with the comment
`// A span is never empty: RegionSpan::new refuses it.`

The test `moving_to_the_end_of_the_frame_space_saturates_instead_of_wrapping` expects
`moved.end() == u64::MAX`: with `start.min(u64::MAX - len)` the start becomes `u64::MAX - 10`, so
the end is `u64::MAX`. Check `FrameCount` is `pub struct FrameCount(pub u64)` with `PartialOrd`
(it is in `crates/units`).

- [x] **Step 4: Run the tests**

Run: `cargo test -p infamous-domain region::`
Expected: PASS (8 tests).

- [x] **Step 5: Gate and commit**

```sh
mise run rs-check
git add crates/domain/src/region.rs crates/domain/src/lib.rs
git commit -m "feat(domain): region values — id, name, colour and span with their rules"
```
