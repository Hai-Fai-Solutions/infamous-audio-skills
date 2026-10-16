//! Planar stereo scratch buffers sized once for the maximum block.

/// Two preallocated channel buffers.
#[derive(Debug, Clone)]
pub(crate) struct Planar {
    data: [Vec<f32>; 2],
}

impl Planar {
    pub fn new(max_frames: usize) -> Self {
        Self {
            data: [vec![0.0; max_frames], vec![0.0; max_frames]],
        }
    }

    /// Both channels, limited to `frames`.
    pub fn pair(&mut self, frames: usize) -> (&mut [f32], &mut [f32]) {
        let [left, right] = &mut self.data;
        (&mut left[..frames], &mut right[..frames])
    }

    pub fn copy_from(&mut self, other: &Self, frames: usize) {
        self.data[0][..frames].copy_from_slice(&other.data[0][..frames]);
        self.data[1][..frames].copy_from_slice(&other.data[1][..frames]);
    }

    pub fn clear(&mut self, frames: usize) {
        let (l, r) = self.pair(frames);
        l.fill(0.0);
        r.fill(0.0);
    }
}
