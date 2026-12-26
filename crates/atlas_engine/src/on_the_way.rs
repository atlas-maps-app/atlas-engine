//! Which frame a time of the GPU is of.

use crate::FRAMES_IN_FLIGHT;
use atlas_measure::FrameStats;

/// What somebody has to know again of a frame when its time comes: [`FrameStats::gpu_ns`] is said on a surface with the frame that uses the
/// same slot next, and by then the program has drawn another one.
#[derive(Clone, Copy, Debug)]
pub struct OnTheWay<T>([Option<T>; FRAMES_IN_FLIGHT]);

impl<T: Copy> Default for OnTheWay<T> {
    fn default() -> Self {
        Self([None; FRAMES_IN_FLIGHT])
    }
}

impl<T: Copy> OnTheWay<T> {
    /// Notes what there is to know of the frame of `stats`, and returns what was noted of the one that the time in there is of.
    ///
    /// Nothing, if that is not certain. A frame that was not shown has had a slot all the same, and whoever makes the images of a window anew
    /// waits for all frames first: then the time is that of the one that was waited for last. After either the next two times are nobody's.
    pub fn drawn(&mut self, stats: &FrameStats, what: T) -> Option<T> {
        if stats.presents == 0 || stats.swapchain_recreations > 0 {
            *self = Self::default();
        }
        if stats.presents == 0 {
            return None;
        }
        let known = self.0[0];
        self.0.rotate_left(1);
        self.0[FRAMES_IN_FLIGHT - 1] = Some(what);
        known
    }

    /// What was noted of the last frame, if nothing has come in between.
    pub fn last(&self) -> Option<T> {
        self.0[FRAMES_IN_FLIGHT - 1]
    }
}
