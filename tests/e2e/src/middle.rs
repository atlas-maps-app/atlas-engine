//! Programs that find their pixel by its middle, whatever a driver tells them.
//!
//! Where a pixel has several samples a fragment program runs once for the pixel, and `gl_FragCoord` is the
//! middle of it. So says Vulkan, unless a program or a pipeline asks for more, and none of the engine's does.
//! Mesa's CPU driver runs a program once for each sample all the same if it reads what an earlier part of the
//! pass has left (`subpassLoad`: its compiler [notes][gather] such a program as one that reads the picture
//! that it draws to), and tells it where that sample is. Of the globe with land, in a picture in which something
//! stands, it shows the mean of four places of a pixel then, instead of its middle. Nothing is wrong with such a
//! picture, but for its price: the work of four. But it is another one, and tests here hold it against the one
//! without depth, to the last bit.
//!
//! So such a driver gets programs that take the middle of the pixel in which their place is. For a driver that
//! does as Vulkan says that would be the same program.
//!
//! [gather]: https://fuchsia.googlesource.com/third_party/mesa/+/main/src/compiler/nir/nir_gather_info.c

use crate::spirv::op;
use atlas_engine::vulkan_trace::answers::{ProgramsChanged, change_programs};
use atlas_frame::OutputMode;
use std::sync::OnceLock;

/// Until the returned value is dropped the driver gets programs that take the middle of their pixels, if it
/// tells them of other places.
#[must_use]
pub fn pixels_by_their_middle() -> Option<ProgramsChanged> {
    static TELLS_OF_SAMPLES: OnceLock<bool> = OnceLock::new();
    let asked = || crate::engine(4, 4, OutputMode::SdrSrgb).device().name().starts_with("llvmpipe");
    TELLS_OF_SAMPLES.get_or_init(asked).then(|| change_programs(by_the_middle))
}

/// `program` (SPIR-V), and wherever that reads `gl_FragCoord` it gets the middle of the pixel in which that is.
/// Nothing if it never does.
pub fn by_the_middle(program: &[u32]) -> Option<Vec<u32>> {
    const TYPE_VECTOR: u16 = 23;
    const F_ADD: u16 = 129;
    const BUILT_IN: u32 = 11;
    const FRAG_COORD: u32 = 15;
    const FLOOR: u32 = 8;
    const HEADER: usize = 5;
    let mut instructions = Vec::new();
    let mut rest = &program[HEADER..];
    while let Some(first) = rest.first() {
        let (it, others) = rest.split_at((first >> 16) as usize);
        instructions.push((*first as u16, it));
        rest = others;
    }
    let find = |wanted: u16, is: &dyn Fn(&[u32]) -> bool| instructions.iter().find(|(op, it)| *op == wanted && is(it)).map(|(_, it)| *it);
    let place = find(op::DECORATE, &|it| it[2..] == [BUILT_IN, FRAG_COORD])?[1];
    let four = find(op::LOAD, &|it| it[3] == place)?[1];
    let one = find(TYPE_VECTOR, &|it| it[1] == four).expect("four numbers")[2];
    let glsl = find(op::EXT_INST_IMPORT, &|_| true).expect("the functions of GLSL")[1];

    let mut next = program[3];
    let mut new = || {
        next += 1;
        next - 1
    };
    let (half, halves) = (new(), new());
    let mut out = program[..HEADER].to_vec();
    let mut has_constants = false;
    for (op, it) in &instructions {
        let mut say = |op: u16, words: &[u32]| {
            out.push((words.len() as u32 + 1) << 16 | u32::from(op));
            out.extend(words);
        };
        if *op == op::FUNCTION && !has_constants {
            say(op::CONSTANT, &[one, half, 0.5f32.to_bits()]);
            say(op::CONSTANT_COMPOSITE, &[four, halves, half, half, half, half]);
            has_constants = true;
        }
        if *op != op::LOAD || it[3] != place {
            say(*op, &it[1..]);
            continue;
        }
        let (told, corner, middle) = (new(), new(), new());
        say(op::LOAD, &[&[four, told], &it[3..]].concat());
        say(op::EXT_INST, &[four, corner, glsl, FLOOR, told]);
        say(F_ADD, &[four, middle, corner, halves]);
        // How far away it is, and one over how far ahead, are what they were.
        say(op::VECTOR_SHUFFLE, &[four, it[2], middle, told, 0, 1, 6, 7]);
    }
    out[3] = next;
    Some(out)
}
