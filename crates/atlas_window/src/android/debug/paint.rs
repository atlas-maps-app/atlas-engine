//! A picture that is painted by hand, for whoever does not dare to ask the GPU for one.

use super::super::*;
use crate::debug::Painter;
use crate::ndk::debug::*;
use alloc::format;

/// Has somebody paint a picture of this `size`, and shows it.
///
/// # Safety
/// `window` is one of the system's, of the size `whole`. It is there until this returns, and nobody else draws into it meanwhile.
pub(in super::super) unsafe fn paint(
    window: *mut ANativeWindow,
    whole: (u32, u32),
    size: (u32, u32),
    painter: &mut Painter<'_>,
) -> Result<(), String> {
    let refused = |what: &str, why: i32| Err(format!("{what}: {}", atlas_sys::Error::System(why.wrapping_neg())));
    // (If nobody asks for more, an activity without Java has 16 bits for a pixel. 0 stands for a picture as large as the window;
    // a smaller one is enlarged by the system.)
    let (width, height) = if size == whole { (0, 0) } else { size };
    // SAFETY: per the contract above.
    let answer = unsafe { ANativeWindow_setBuffersGeometry(window, width as i32, height as i32, WINDOW_FORMAT_RGBA_8888) };
    if answer != 0 {
        return refused("the window does not take such a picture", answer);
    }
    let mut there = ANativeWindow_Buffer { width: 0, height: 0, stride: 0, format: 0, bits: null_mut(), reserved: [0; 6] };
    // SAFETY: as above, and there is room for the answer. (Null: all of the picture is new.)
    let answer = unsafe { ANativeWindow_lock(window, &mut there, null_mut()) };
    if answer != 0 {
        // SAFETY: as above. (0 is what the window had before anybody has asked for something.)
        unsafe { ANativeWindow_setBuffersGeometry(window, 0, 0, 0) };
        return refused("the window has no memory for a picture", answer);
    }
    let ANativeWindow_Buffer { width, height, stride, format, bits, .. } = there;
    let is_right = format == WINDOW_FORMAT_RGBA_8888 && width > 0 && height > 0 && stride >= width && !bits.is_null();
    if is_right {
        // (Of the last row nobody says that it goes on behind its last pixel.)
        let long = stride as usize * (height as usize - 1) + width as usize;
        // SAFETY: the system has just said that so many pixels are there, of 4 bytes each, in memory for pixels of this kind. Nobody
        // else has them until they are shown.
        let pixels = unsafe { core::slice::from_raw_parts_mut(bits.cast(), long) };
        painter((width as u32, height as u32), stride as usize, pixels);
    }
    // SAFETY: as above, and the window waits for this.
    let answer = unsafe { ANativeWindow_unlockAndPost(window) };
    if !is_right {
        return Err(format!("the window wants {width} x {height} pixels of kind {format}, {stride} in a row"));
    }
    if answer == 0 { Ok(()) } else { refused("the window does not show the picture", answer) }
}
