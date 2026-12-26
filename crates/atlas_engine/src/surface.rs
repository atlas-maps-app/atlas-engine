//! Decisions about a presentation surface, as pure functions of what the
//! surface offers: testable without a surface.

use atlas_frame::{OutputMode, View};
use atlas_vk::*;

/// A surface format the engine can write, and what it then outputs.
#[derive(Clone, Copy)]
pub struct SurfaceChoice {
    pub format: VkSurfaceFormatKHR,
    pub output: OutputMode,
    pub bytes_per_pixel: u32,
}

/// Bytes per pixel of the colour formats the engine renders to.
pub const fn bytes_per_pixel(format: u32) -> Option<u32> {
    match format {
        VK_FORMAT_R8G8B8A8_UNORM | VK_FORMAT_B8G8R8A8_UNORM => Some(4),
        VK_FORMAT_A2B10G10R10_UNORM_PACK32 | VK_FORMAT_A2R10G10B10_UNORM_PACK32 => Some(4),
        VK_FORMAT_R16G16B16A16_SFLOAT => Some(8),
        _ => None,
    }
}

/// Picks the surface format for the wanted output.
///
/// * `Hdr10Pq`: a 10-bit or float format in the HDR10 (BT.2020, PQ) colour
///   space. `hdr_float_first` prefers the float format (Apple: the Metal
///   layer only enables extended range for float formats).
/// * `LinearHdr`: 16-bit float in extended linear sRGB (scRGB; Apple EDR).
/// * `SdrSrgb10`: an sRGB non-linear UNORM format with 10 bits per channel.
/// * `SdrSrgb`, and the fallback when the surface has not what is wanted: the
///   same with 8 bits, or with 10 if there are none.
///
/// The output of the choice says how many bits there really are, because the
/// program has to know (it dithers between their steps).
///
/// `*_SRGB` formats are never chosen: the engine encodes sRGB itself, so the
/// attachment must store the values unchanged. Returns `None` when nothing
/// fits.
pub fn choose_surface_format(offered: &[VkSurfaceFormatKHR], want: OutputMode, hdr_float_first: bool) -> Option<SurfaceChoice> {
    let find = |formats: &[u32], color_space: u32, output: OutputMode| {
        formats.iter().find_map(|&format| {
            let hit = offered.iter().find(|o| o.format == format && o.colorSpace == color_space)?;
            Some(SurfaceChoice { format: *hit, output, bytes_per_pixel: bytes_per_pixel(format)? })
        })
    };
    const TEN_BIT: [u32; 2] = [VK_FORMAT_A2B10G10R10_UNORM_PACK32, VK_FORMAT_A2R10G10B10_UNORM_PACK32];
    const EIGHT_BIT: [u32; 2] = [VK_FORMAT_B8G8R8A8_UNORM, VK_FORMAT_R8G8B8A8_UNORM];
    const FLOAT: [u32; 1] = [VK_FORMAT_R16G16B16A16_SFLOAT];

    let wanted = match want {
        OutputMode::Hdr10Pq => {
            let (first, second): (&[u32], &[u32]) = if hdr_float_first { (&FLOAT, &TEN_BIT) } else { (&TEN_BIT, &FLOAT) };
            find(first, VK_COLOR_SPACE_HDR10_ST2084_EXT, OutputMode::Hdr10Pq)
                .or_else(|| find(second, VK_COLOR_SPACE_HDR10_ST2084_EXT, OutputMode::Hdr10Pq))
        }
        OutputMode::LinearHdr => find(&FLOAT, VK_COLOR_SPACE_EXTENDED_SRGB_LINEAR_EXT, OutputMode::LinearHdr),
        OutputMode::SdrSrgb10 => find(&TEN_BIT, VK_COLOR_SPACE_SRGB_NONLINEAR_KHR, OutputMode::SdrSrgb10),
        OutputMode::SdrSrgb => None,
    };
    wanted
        .or_else(|| find(&EIGHT_BIT, VK_COLOR_SPACE_SRGB_NONLINEAR_KHR, OutputMode::SdrSrgb))
        .or_else(|| find(&TEN_BIT, VK_COLOR_SPACE_SRGB_NONLINEAR_KHR, OutputMode::SdrSrgb10))
}

/// FIFO (always offered) with `vsync`; otherwise the first of mailbox,
/// immediate, FIFO that the surface offers.
pub fn choose_present_mode(offered: &[u32], vsync: bool) -> u32 {
    if !vsync {
        for mode in [VK_PRESENT_MODE_MAILBOX_KHR, VK_PRESENT_MODE_IMMEDIATE_KHR] {
            if offered.contains(&mode) {
                return mode;
            }
        }
    }
    VK_PRESENT_MODE_FIFO_KHR
}

/// Whether there are surfaces that leave the turning of pictures to the engine. Where there are
/// none, nothing of that is in the program. (Test builds have a stand-in for them.)
pub const TURNS: bool = cfg!(any(target_os = "android", feature = "trace"));

/// How far a picture is turned before it is handed over: clockwise, in quarters.
///
/// The display of a phone is read out line by line in the way it was built, however it is held.
/// When it is turned, somebody has to turn every picture: the system, with a pass of its own on the
/// GPU or with other hardware that reads the picture across its lines, or whoever draws it, for
/// whom a turned picture costs what any other does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Turn {
    #[default]
    None,
    Quarter,
    Half,
    ThreeQuarters,
}

impl Turn {
    /// What a display is turned by, as its surface says. (No display is a mirror. If one were, the
    /// system would have to see to it.)
    pub const fn of(caps: &VkSurfaceCapabilitiesKHR) -> Self {
        match caps.currentTransform {
            VK_SURFACE_TRANSFORM_ROTATE_90_BIT_KHR => Self::Quarter,
            VK_SURFACE_TRANSFORM_ROTATE_180_BIT_KHR => Self::Half,
            VK_SURFACE_TRANSFORM_ROTATE_270_BIT_KHR => Self::ThreeQuarters,
            _ => Self::None,
        }
    }

    /// The size of the image that holds a picture of this size, and the other way round.
    #[inline]
    pub const fn size(self, (width, height): (u32, u32)) -> (u32, u32) {
        if TURNS && matches!(self, Self::Quarter | Self::ThreeQuarters) { (height, width) } else { (width, height) }
    }

    /// The view that draws the picture of `view` like this.
    #[inline]
    pub fn view(self, view: &View) -> View {
        if TURNS && !matches!(self, Self::None) { view.turned(self as u32) } else { *view }
    }

    /// What the swapchain has to say about its pictures.
    pub const fn pre_transform(self, caps: &VkSurfaceCapabilitiesKHR) -> u32 {
        if TURNS && !matches!(self, Self::None) { caps.currentTransform } else { choose_pre_transform(caps) }
    }
}

/// Whether anything can be drawn on a target of this size.
pub const fn has_area(extent: VkExtent2D) -> bool {
    extent.width != 0 && extent.height != 0
}

/// The swapchain extent: the surface's own size when it has one, else the
/// requested size clamped to what the surface allows. May be 0 x 0 (a
/// minimised window): then no swapchain can exist.
pub fn choose_extent(caps: &VkSurfaceCapabilitiesKHR, requested: (u32, u32)) -> VkExtent2D {
    if caps.currentExtent.width != u32::MAX {
        return caps.currentExtent;
    }
    VkExtent2D {
        width: requested.0.clamp(caps.minImageExtent.width, caps.maxImageExtent.width.max(caps.minImageExtent.width)),
        height: requested.1.clamp(caps.minImageExtent.height, caps.maxImageExtent.height.max(caps.minImageExtent.height)),
    }
}

/// The maker of PowerVR's GPUs, as Vulkan says it.
pub(crate) const IMAGINATION: u32 = 0x1010;

/// How wide images have to be for a surface that takes them as wide as this, with the driver of a
/// phone.
///
/// PowerVR's before 1.386.1368 show garbage if an image is not so many times 32 pixels wide, and 720
/// and 1080 are none. So they get the next narrower one that is, and Android stretches the picture: by
/// 2.3 % in both. (That is what [PPSSPP] does, which has met such phones: issues 11743 and 15773.
/// Nobody here has seen one.)
///
/// [PPSSPP]: https://github.com/hrydgard/ppsspp/blob/master/Common/GPU/Vulkan/VulkanContext.cpp
pub const fn width_for_driver(width: u32, vendor: u32, driver: u32) -> u32 {
    const MENDED: u32 = 1 << 22 | 386 << 12 | 1368;
    if vendor == IMAGINATION && driver < MENDED && width >= 32 { width & !31 } else { width }
}

/// How large images have to be for a surface that takes them as large as this, with the driver of a
/// phone: as wide as [`width_for_driver`] says, and lower in the same proportion.
///
/// Android stretches a picture to its window in each direction by itself. With any other height the
/// Earth would not be round. (No rule for heights is known of those drivers: PPSSPP leaves them as the
/// windows of its phones have them, and there are all kinds of these.)
pub const fn size_for_driver((width, height): (u32, u32), vendor: u32, driver: u32) -> (u32, u32) {
    let narrow = width_for_driver(width, vendor, driver);
    if narrow == width {
        return (width, height);
    }
    // To the nearest pixel. (More than half of the width is left: what had a height still has one.)
    let low = (height as u64 * narrow as u64 + width as u64 / 2) / width as u64;
    (narrow, low as u32)
}

/// One image more than the minimum, so acquiring does not wait for the
/// display to release one; never more than the surface allows (0 = no limit).
pub fn choose_image_count(caps: &VkSurfaceCapabilitiesKHR) -> u32 {
    let wanted = caps.minImageCount.saturating_add(1);
    if caps.maxImageCount != 0 { wanted.min(caps.maxImageCount) } else { wanted }
}

/// The same for a surface of a phone: three images, or as many as it takes there. One is on show,
/// one waits for its turn, one is drawn into, so that a frame which takes a little longer than the
/// display shows one does not cost another. What more there are cost memory, and show later what
/// people do. (The system may ask for more than three by itself, which includes what it holds.)
pub fn choose_image_count_of_a_phone(caps: &VkSurfaceCapabilitiesKHR) -> u32 {
    let wanted = caps.minImageCount.max(3);
    if caps.maxImageCount != 0 { wanted.min(caps.maxImageCount) } else { wanted }
}

/// Opaque when possible: the compositor then skips blending.
pub fn choose_composite_alpha(supported: u32) -> u32 {
    [
        VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR,
        VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR,
        VK_COMPOSITE_ALPHA_PRE_MULTIPLIED_BIT_KHR,
        VK_COMPOSITE_ALPHA_POST_MULTIPLIED_BIT_KHR,
    ]
    .into_iter()
    .find(|bit| supported & bit != 0)
    .unwrap_or(VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR)
}

/// Identity when the surface supports it (the compositor rotates if the
/// display is rotated), else whatever the surface currently uses.
pub const fn choose_pre_transform(caps: &VkSurfaceCapabilitiesKHR) -> u32 {
    if caps.supportedTransforms & VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR != 0 {
        VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR
    } else {
        caps.currentTransform
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(format: u32, color_space: u32) -> VkSurfaceFormatKHR {
        VkSurfaceFormatKHR { format, colorSpace: color_space }
    }
    const SRGB: u32 = VK_COLOR_SPACE_SRGB_NONLINEAR_KHR;
    const PQ: u32 = VK_COLOR_SPACE_HDR10_ST2084_EXT;

    fn pick(offered: &[VkSurfaceFormatKHR], want: OutputMode, float_first: bool) -> Option<(u32, u32, OutputMode, u32)> {
        choose_surface_format(offered, want, float_first).map(|c| (c.format.format, c.format.colorSpace, c.output, c.bytes_per_pixel))
    }

    /// (Asked for with an output of its own, since the program has to know: a
    /// flag did it once, and ten bits were called `SdrSrgb`, and dithered in the
    /// steps of eight.)
    #[test]
    fn sdr_prefers_ten_bits_only_when_asked() {
        let offered = [f(VK_FORMAT_B8G8R8A8_SRGB, SRGB), f(VK_FORMAT_B8G8R8A8_UNORM, SRGB), f(VK_FORMAT_A2B10G10R10_UNORM_PACK32, SRGB)];
        assert_eq!(
            pick(&offered, OutputMode::SdrSrgb10, false),
            Some((VK_FORMAT_A2B10G10R10_UNORM_PACK32, SRGB, OutputMode::SdrSrgb10, 4))
        );
        assert_eq!(pick(&offered, OutputMode::SdrSrgb, false), Some((VK_FORMAT_B8G8R8A8_UNORM, SRGB, OutputMode::SdrSrgb, 4)));
        // Asked for and not there: eight, and it says so.
        assert_eq!(pick(&offered[..2], OutputMode::SdrSrgb10, false), Some((VK_FORMAT_B8G8R8A8_UNORM, SRGB, OutputMode::SdrSrgb, 4)));
        // Ten bits are still better than nothing when eight are not offered.
        let only_ten = [f(VK_FORMAT_A2R10G10B10_UNORM_PACK32, SRGB)];
        assert_eq!(pick(&only_ten, OutputMode::SdrSrgb, false), Some((VK_FORMAT_A2R10G10B10_UNORM_PACK32, SRGB, OutputMode::SdrSrgb10, 4)));
    }

    #[test]
    fn hdr10_is_chosen_when_offered_and_falls_back_to_sdr() {
        let hdr = [
            f(VK_FORMAT_B8G8R8A8_UNORM, SRGB),
            f(VK_FORMAT_R16G16B16A16_SFLOAT, PQ),
            f(VK_FORMAT_A2B10G10R10_UNORM_PACK32, PQ),
            f(VK_FORMAT_R16G16B16A16_SFLOAT, VK_COLOR_SPACE_EXTENDED_SRGB_LINEAR_EXT),
        ];
        assert_eq!(pick(&hdr, OutputMode::Hdr10Pq, false), Some((VK_FORMAT_A2B10G10R10_UNORM_PACK32, PQ, OutputMode::Hdr10Pq, 4)));
        assert_eq!(pick(&hdr, OutputMode::Hdr10Pq, true), Some((VK_FORMAT_R16G16B16A16_SFLOAT, PQ, OutputMode::Hdr10Pq, 8)));
        assert_eq!(
            pick(&hdr, OutputMode::LinearHdr, false),
            Some((VK_FORMAT_R16G16B16A16_SFLOAT, VK_COLOR_SPACE_EXTENDED_SRGB_LINEAR_EXT, OutputMode::LinearHdr, 8))
        );
        // Asking for SDR on an HDR-capable surface stays SDR.
        assert_eq!(pick(&hdr, OutputMode::SdrSrgb, false), Some((VK_FORMAT_B8G8R8A8_UNORM, SRGB, OutputMode::SdrSrgb, 4)));
        // No HDR offered: both HDR requests fall back to SDR, and say so.
        let sdr = [f(VK_FORMAT_R8G8B8A8_UNORM, SRGB)];
        for want in [OutputMode::Hdr10Pq, OutputMode::LinearHdr] {
            assert_eq!(pick(&sdr, want, false), Some((VK_FORMAT_R8G8B8A8_UNORM, SRGB, OutputMode::SdrSrgb, 4)));
        }
        // A PQ format in the wrong colour space is not HDR10.
        let mislabeled = [f(VK_FORMAT_A2B10G10R10_UNORM_PACK32, SRGB)];
        assert_eq!(pick(&mislabeled, OutputMode::Hdr10Pq, false).map(|c| c.2), Some(OutputMode::SdrSrgb10));
    }

    #[test]
    fn srgb_attachment_formats_are_never_chosen() {
        // The engine applies the sRGB curve itself; an _SRGB attachment would apply it twice.
        let offered = [f(VK_FORMAT_B8G8R8A8_SRGB, SRGB), f(VK_FORMAT_R8G8B8A8_SRGB, SRGB)];
        for want in [OutputMode::SdrSrgb, OutputMode::SdrSrgb10, OutputMode::Hdr10Pq, OutputMode::LinearHdr] {
            assert!(pick(&offered, want, true).is_none());
        }
        assert!(pick(&[], OutputMode::SdrSrgb, false).is_none());
    }

    #[test]
    fn present_mode_follows_vsync() {
        let all = [VK_PRESENT_MODE_FIFO_KHR, VK_PRESENT_MODE_IMMEDIATE_KHR, VK_PRESENT_MODE_MAILBOX_KHR];
        assert_eq!(choose_present_mode(&all, true), VK_PRESENT_MODE_FIFO_KHR);
        assert_eq!(choose_present_mode(&all, false), VK_PRESENT_MODE_MAILBOX_KHR);
        assert_eq!(choose_present_mode(&[VK_PRESENT_MODE_FIFO_KHR, VK_PRESENT_MODE_IMMEDIATE_KHR], false), VK_PRESENT_MODE_IMMEDIATE_KHR);
        assert_eq!(choose_present_mode(&[VK_PRESENT_MODE_FIFO_KHR], false), VK_PRESENT_MODE_FIFO_KHR);
        assert_eq!(choose_present_mode(&[], false), VK_PRESENT_MODE_FIFO_KHR);
    }

    fn caps(current: (u32, u32), min: (u32, u32), max: (u32, u32), images: (u32, u32)) -> VkSurfaceCapabilitiesKHR {
        VkSurfaceCapabilitiesKHR {
            minImageCount: images.0,
            maxImageCount: images.1,
            currentExtent: VkExtent2D { width: current.0, height: current.1 },
            minImageExtent: VkExtent2D { width: min.0, height: min.1 },
            maxImageExtent: VkExtent2D { width: max.0, height: max.1 },
            ..VkSurfaceCapabilitiesKHR::zeroed()
        }
    }

    #[test]
    fn extent_obeys_the_surface() {
        let e = |c: &VkSurfaceCapabilitiesKHR, r| {
            let x = choose_extent(c, r);
            (x.width, x.height)
        };
        // The surface dictates its size (a window): the request is ignored.
        assert_eq!(e(&caps((800, 600), (1, 1), (4096, 4096), (2, 0)), (1, 1)), (800, 600));
        // A minimised window reports 0 x 0 and that is passed on.
        assert_eq!(e(&caps((0, 0), (0, 0), (0, 0), (2, 0)), (640, 480)), (0, 0));
        // The surface leaves it to the application: clamp the request.
        let free = caps((u32::MAX, u32::MAX), (16, 16), (1024, 512), (2, 0));
        assert_eq!(e(&free, (640, 480)), (640, 480));
        assert_eq!(e(&free, (5000, 5000)), (1024, 512));
        assert_eq!(e(&free, (0, 3)), (16, 16));
        // Nonsensical caps (max < min) must not panic.
        assert_eq!(e(&caps((u32::MAX, u32::MAX), (64, 64), (0, 0), (2, 0)), (10, 10)), (64, 64));
    }

    #[test]
    fn image_count_is_min_plus_one_within_the_maximum() {
        assert_eq!(choose_image_count(&caps((1, 1), (1, 1), (1, 1), (2, 0))), 3);
        assert_eq!(choose_image_count(&caps((1, 1), (1, 1), (1, 1), (2, 8))), 3);
        assert_eq!(choose_image_count(&caps((1, 1), (1, 1), (1, 1), (3, 3))), 3);
        assert_eq!(choose_image_count(&caps((1, 1), (1, 1), (1, 1), (u32::MAX, 0))), u32::MAX);
    }

    /// The numbers are those that Android's loader gives, by its sources: 10, 13, and what came
    /// after it with a window that keeps one image more to itself.
    #[test]
    fn a_phone_has_three_images_if_it_can() {
        let images = |min, max| choose_image_count_of_a_phone(&caps((1, 1), (1, 1), (1, 1), (min, max)));
        assert_eq!([images(2, 64), images(3, 64), images(4, 64)], [3, 3, 4]);
        assert_eq!([images(1, 0), images(2, 2), images(5, 5)], [3, 2, 5]);
    }

    /// The widths are those of phones. (`tests/e2e/tests/turned.rs` has the drivers.)
    #[test]
    fn an_old_driver_has_the_next_width_that_it_can_show() {
        let old = |width| width_for_driver(width, 0x1010, 1 << 22);
        assert_eq!([480, 540, 720, 1080, 1440].map(old), [480, 512, 704, 1056, 1440]);
        assert_eq!([0, 1, 31, 32, 63, 64].map(old), [0, 1, 31, 32, 32, 64]);
        assert_eq!([720, 1080].map(|width| width_for_driver(width, 0x5143, 1 << 22)), [720, 1080]);
        // As it is written there: 1.386.1368.
        assert_eq!([0x0058_2557, 0x0058_2558].map(|driver| width_for_driver(1080, 0x1010, driver)), [1056, 1080]);
    }

    /// The bits of `VkSurfaceTransformFlagBitsKHR`, in their order.
    #[test]
    fn a_display_is_turned_by_quarters() {
        let mut c = caps((1, 1), (1, 1), (1, 1), (2, 0));
        for (bit, turn) in [Turn::None, Turn::Quarter, Turn::Half, Turn::ThreeQuarters].into_iter().enumerate() {
            c.currentTransform = 1 << bit;
            assert_eq!(Turn::of(&c), turn);
            assert_eq!(turn as u32, bit as u32, "quarters");
        }
        // Mirrors, "inherit", none at all and two at once: nothing that a picture is turned for.
        for transform in (4..32).map(|bit| 1 << bit).chain([0, 0x6]) {
            c.currentTransform = transform;
            assert_eq!(Turn::of(&c), Turn::None);
        }
    }

    #[test]
    fn alpha_and_transform_prefer_the_free_options() {
        assert_eq!(choose_composite_alpha(0xF), VK_COMPOSITE_ALPHA_OPAQUE_BIT_KHR);
        assert_eq!(choose_composite_alpha(VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR | 0x4), VK_COMPOSITE_ALPHA_INHERIT_BIT_KHR);
        assert_eq!(choose_composite_alpha(VK_COMPOSITE_ALPHA_POST_MULTIPLIED_BIT_KHR), VK_COMPOSITE_ALPHA_POST_MULTIPLIED_BIT_KHR);
        let mut c = caps((1, 1), (1, 1), (1, 1), (2, 0));
        c.supportedTransforms = 0x1 | 0x2;
        c.currentTransform = 0x2;
        assert_eq!(choose_pre_transform(&c), VK_SURFACE_TRANSFORM_IDENTITY_BIT_KHR);
        c.supportedTransforms = 0x2;
        assert_eq!(choose_pre_transform(&c), 0x2);
    }
}
