//! The GPU programs as the engine carries them: packed, in a third of their bytes
//! (`docs/parts/spirv.md`). Of what `xtask shaders` made nothing else gets into an
//! application, because nothing else is used.

use atlas_gpu::GpuError;
use atlas_spirv::{Packed, packed_len};

/// One of them as a driver wants it.
pub fn whole<const WORDS: usize, const BYTES: usize>(program: &Packed<WORDS, BYTES>) -> Result<[u32; WORDS], GpuError> {
    program.unpack().map_err(GpuError::InvalidArgument)
}

macro_rules! packed {
    ($($name:ident = $program:path;)*) => {$(
        pub static $name: Packed<{ $program.len() }, { packed_len(&$program) }> = Packed::of(&$program);
    )*};
}

packed! {
    GLOBE_VERT = atlas_globe::shaders_gen::GLOBE_VERT;
    GLOBE_FRAG = atlas_globe::shaders_gen::GLOBE_FRAG;
    LAND_VERT = atlas_land::shaders_gen::LAND_VERT;
    COVER_VERT = atlas_land::shaders_gen::COVER_VERT;
    COVER_FRAG = atlas_land::shaders_gen::COVER_FRAG;
    LINE_VERT = atlas_land::shaders_gen::LINE_VERT;
    LINE_FRAG = atlas_land::shaders_gen::LINE_FRAG;
    NAME_VERT = atlas_names::shaders_gen::NAME_VERT;
    NAME_FRAG = atlas_names::shaders_gen::NAME_FRAG;
    NAME_TURNED_VERT = atlas_names::shaders_gen::NAME_TURNED_VERT;
    NAME_TURNED_FRAG = atlas_names::shaders_gen::NAME_TURNED_FRAG;
    AIR_TABLE_VERT = atlas_globe::shaders_gen::AIR_TABLE_VERT;
    AIR_TABLE_FRAG = atlas_globe::shaders_gen::AIR_TABLE_FRAG;
    GROUND_VERT = atlas_ground::shaders_gen::GROUND_VERT;
    GROUND_FRAG = atlas_ground::shaders_gen::GROUND_FRAG;
    HOUSE_VERT = atlas_houses::shaders_gen::HOUSE_VERT;
    HOUSE_FRAG = atlas_houses::shaders_gen::HOUSE_FRAG;
    ENLARGE_VERT = crate::shaders_gen::ENLARGE_VERT;
    ENLARGE_FRAG = crate::shaders_gen::ENLARGE_FRAG;
}

#[cfg(feature = "panel")]
packed! {
    PANEL_VERT = crate::panel::shaders_gen::PANEL_VERT;
    PANEL_FRAG = crate::panel::shaders_gen::PANEL_FRAG;
}
