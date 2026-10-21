//! Peak values published by the audio thread and read by the user interface.

use std::sync::atomic::{AtomicU32, Ordering};

use infamous_application::Peak;
use infamous_domain::{MAX_STEMS, StemId};

/// One stem's published peak. `id` is the stem id plus one; zero marks an unused cell.
#[derive(Debug, Default)]
struct Cell {
    id: AtomicU32,
    left: AtomicU32,
    right: AtomicU32,
}

/// Lock-free peak storage: written with relaxed atomic maxima, read with swap-to-zero.
#[derive(Debug)]
pub(crate) struct Meters {
    cells: Vec<Cell>,
    master_left: AtomicU32,
    master_right: AtomicU32,
}

/// The bit pattern of a non-negative finite `f32` (anything else counts as silence). For such
/// values the patterns order like the numbers, so an integer maximum is a float maximum.
fn bits(value: f32) -> u32 {
    if value.is_finite() && value > 0.0 {
        value.to_bits()
    } else {
        0
    }
}

impl Meters {
    /// Stems that can be metered at once.
    pub(crate) const CAPACITY: usize = MAX_STEMS;

    pub(crate) fn new() -> Self {
        Self {
            cells: (0..Self::CAPACITY).map(|_| Cell::default()).collect(),
            master_left: AtomicU32::new(0),
            master_right: AtomicU32::new(0),
        }
    }

    /// Audio thread: records a stem's block peak in cell `slot`.
    pub(crate) fn publish_stem(&self, slot: usize, id: StemId, peak: (f32, f32)) {
        let Some(cell) = self.cells.get(slot) else {
            return;
        };
        let tag = id.0.wrapping_add(1);
        if cell.id.load(Ordering::Relaxed) != tag {
            cell.id.store(tag, Ordering::Relaxed);
            cell.left.store(0, Ordering::Relaxed);
            cell.right.store(0, Ordering::Relaxed);
        }
        cell.left.fetch_max(bits(peak.0), Ordering::Relaxed);
        cell.right.fetch_max(bits(peak.1), Ordering::Relaxed);
    }

    /// Audio thread: records the master's block peak.
    pub(crate) fn publish_master(&self, peak: (f32, f32)) {
        self.master_left.fetch_max(bits(peak.0), Ordering::Relaxed);
        self.master_right.fetch_max(bits(peak.1), Ordering::Relaxed);
    }

    /// Reader: every used cell's peak since the previous read.
    pub(crate) fn take_stems(&self) -> Vec<(StemId, Peak)> {
        self.cells
            .iter()
            .filter_map(|cell| {
                let tag = cell.id.load(Ordering::Relaxed);
                (tag != 0).then(|| {
                    (
                        StemId(tag - 1),
                        Peak {
                            left: f32::from_bits(cell.left.swap(0, Ordering::Relaxed)),
                            right: f32::from_bits(cell.right.swap(0, Ordering::Relaxed)),
                        },
                    )
                })
            })
            .collect()
    }

    /// Reader: the master peak since the previous read.
    pub(crate) fn take_master(&self) -> Peak {
        Peak {
            left: f32::from_bits(self.master_left.swap(0, Ordering::Relaxed)),
            right: f32::from_bits(self.master_right.swap(0, Ordering::Relaxed)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use assert_no_alloc::assert_no_alloc;
    use infamous_application::Peak;
    use infamous_domain::StemId;

    #[test]
    fn a_published_peak_is_read_once_then_reset() {
        let m = Meters::new();
        m.publish_stem(0, StemId(7), (0.5, 0.25));
        let first = m.take_stems();
        assert_eq!(
            first,
            vec![(
                StemId(7),
                Peak {
                    left: 0.5,
                    right: 0.25
                }
            )]
        );
        assert_eq!(m.take_stems(), vec![(StemId(7), Peak::default())]);
    }

    #[test]
    fn several_blocks_between_reads_keep_the_loudest() {
        let m = Meters::new();
        for p in [(0.1, 0.9), (0.4, 0.2), (0.3, 0.3)] {
            m.publish_stem(0, StemId(1), p);
            m.publish_master(p);
        }
        assert_eq!(
            m.take_stems()[0].1,
            Peak {
                left: 0.4,
                right: 0.9
            }
        );
        assert_eq!(
            m.take_master(),
            Peak {
                left: 0.4,
                right: 0.9
            }
        );
    }

    #[test]
    fn a_cell_follows_the_stem_that_now_owns_it() {
        let m = Meters::new();
        m.publish_stem(2, StemId(5), (0.5, 0.5));
        m.take_stems();
        m.publish_stem(2, StemId(9), (0.1, 0.1));
        let stems = m.take_stems();
        assert_eq!(stems.len(), 1);
        assert_eq!(stems[0].0, StemId(9));
    }

    #[test]
    fn slots_past_the_end_are_ignored() {
        let m = Meters::new();
        m.publish_stem(Meters::CAPACITY, StemId(1), (1.0, 1.0));
        assert!(m.take_stems().is_empty());
    }

    #[test]
    fn non_finite_or_negative_peaks_are_stored_as_silence() {
        let m = Meters::new();
        m.publish_stem(0, StemId(1), (f32::NAN, -3.0));
        assert_eq!(m.take_stems()[0].1, Peak::default());
        m.publish_master((f32::INFINITY, f32::NAN));
        assert_eq!(m.take_master(), Peak::default());
    }

    #[test]
    fn publishing_never_allocates() {
        let m = Meters::new();
        assert_no_alloc(|| {
            for i in 0..1000 {
                m.publish_stem(i % 4, StemId(i as u32), (0.5, 0.5));
                m.publish_master((0.5, 0.5));
            }
        });
    }
}
