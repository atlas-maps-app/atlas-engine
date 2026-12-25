//! Images on the faces of a cube, from the texels to the pixels of a program that reads them.
//!
//! What such a program has to see is written in the Vulkan specification ("Cube Map Face Selection",
//! "Texel Filtering"): which face a direction goes through, where on it, and how the texels around
//! that place are mixed. Here it is worked out once more, in `f64`, from the table of the faces
//! alone. The picture of a device may differ from that as far as Vulkan allows, and no further.
//! That says nothing about one driver: a place is found to 1/16 of a texel and a mip to 1/16 of the
//! step to the next one (`subTexelPrecisionBits` and `mipmapPrecisionBits` are at least four), and a
//! mean of texels need not be finer than they are.

use atlas_gpu::{Bindings, Cube, Gpu, GpuError, GpuMemStats, HostBuffer, Image, MAX_CUBE_SETS, PassEnd, ScreenPipelineDesc, Square};
use atlas_math::f16_to_f32;
use atlas_vk::trace::answers::{Report, change_reports};
use atlas_vk::trace::{counts, journal, since};
use atlas_vk::*;
use core::ptr::null;
use e2e::failing::fail_each_call;
use e2e::probe_gen::{PROBE_FRAG, PROBE_VERT};
use e2e::{Rng, gpu_lock, vulkan_library};

const FORMAT: u32 = VK_FORMAT_R8G8_SNORM;
/// Pixels along each side of a picture.
const SIZE: u32 = 48;

/// Section "Cube Map Face Selection": for each layer, the directions in which its columns and its rows go,
/// and the one that it is in.
const FACES: [[[f64; 3]; 3]; 6] = [
    [[0.0, 0.0, -1.0], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]],
    [[0.0, 0.0, 1.0], [0.0, -1.0, 0.0], [-1.0, 0.0, 0.0]],
    [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]],
    [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0]],
    [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]],
    [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]],
];

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(&b).map(|(a, b)| a * b).sum()
}

/// The face that `d` goes through, and where: 0 to 1 along its columns, and along its rows.
fn on_face(d: [f64; 3]) -> (usize, [f64; 2]) {
    let face = (0..6).max_by(|&a, &b| dot(d, FACES[a][2]).total_cmp(&dot(d, FACES[b][2]))).unwrap();
    let [along, down, out] = FACES[face];
    (face, [along, down].map(|axis| (dot(d, axis) / dot(d, out) + 1.0) / 2.0))
}

/// The least and the most of no numbers.
const NOTHING: [f64; 2] = [f64::INFINITY, f64::NEG_INFINITY];

/// The least and the most of two such pairs.
fn both(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0].min(b[0]), a[1].max(b[1])]
}

/// Made-up texels for every mip: `mips[mip][face]`, row by row. Neighbours have nothing in common.
struct Texels {
    side: u32,
    mips: Vec<[Vec<[i8; 2]>; 6]>,
}

impl Texels {
    fn made_up(side: u32) -> Self {
        let mut rng = Rng(side.into());
        // (-128 and -127 are the same number: -1.)
        let mut one = |_| [(); 2].map(|()| (rng.next_u64() >> 56) as u8 as i8);
        let mips = (0..=side.ilog2()).map(|mip| [(); 6].map(|()| (0..(side >> mip).pow(2)).map(&mut one).collect())).collect();
        Self { side, mips }
    }

    /// The texel in column `i` and row `j`, which may be one beyond an edge: there it is the one of the next
    /// face that lies in that direction. Beyond a corner there is none.
    fn at(&self, mip: usize, face: usize, i: i64, j: i64) -> Option<[i8; 2]> {
        let n = i64::from(self.side >> mip);
        let inside = [i, j].map(|k| (0..n).contains(&k));
        if inside == [true; 2] {
            return Some(self.mips[mip][face][(j * n + i) as usize]);
        }
        let [s, t] = [i, j].map(|k| (2 * k + 1) as f64 / n as f64 - 1.0);
        let [along, down, out] = FACES[face];
        let (next, place) = on_face([0, 1, 2].map(|k| out[k] + s * along[k] + t * down[k]));
        let [i, j] = place.map(|s| ((s * n as f64) as i64).min(n - 1));
        (inside != [false; 2]).then(|| self.mips[mip][next][(j * n + i) as usize])
    }

    /// The least and the most that `mip` may say in direction `d`, for both numbers.
    fn between(&self, mip: usize, d: [f64; 3]) -> [[f64; 2]; 2] {
        // (And a little, for a direction in 32 bits.)
        const OFF: f64 = 1.0 / 16.0 + 1e-4;
        let (face, place) = on_face(d);
        // Between two texels the mean is linear in each direction. So the most and the least are at the ends, or
        // where one is reached.
        let [columns, rows] = place.map(|s| {
            let at = s * f64::from(self.side >> mip) - 0.5;
            let reached = (at + OFF).floor();
            [at - OFF, at + OFF, if reached > at - OFF { reached } else { at }]
        });
        let mut all = [NOTHING; 2];
        for (u, v) in columns.into_iter().flat_map(|u| rows.map(|v| (u, v))) {
            let (i, j) = (u.floor(), v.floor());
            let (a, b) = (u - i, v - j);
            let weights = [(1.0 - a) * (1.0 - b), a * (1.0 - b), (1.0 - a) * b, a * b];
            let texels = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(right, below)| self.at(mip, face, i as i64 + right, j as i64 + below));
            for (number, all) in all.iter_mut().enumerate() {
                let values = texels.map(|texel| texel.map(|texel| (f64::from(texel[number]) / 127.0).max(-1.0)));
                // At a corner three texels meet. What a device takes for the fourth is made of them.
                let known = values.iter().flatten();
                let missing = [known.clone().fold(f64::INFINITY, |a, b| a.min(*b)), known.fold(f64::NEG_INFINITY, |a, b| a.max(*b))];
                let mean = missing.map(|missing| values.iter().zip(weights).map(|(value, weight)| weight * value.unwrap_or(missing)).sum());
                *all = both(*all, mean);
            }
        }
        all
    }

    /// The same for a program that asks for mip `wished`, which may lie between two, if it may read those from
    /// `finest` on.
    fn seen(&self, d: [f64; 3], wished: f64, finest: u32) -> [[f64; 2]; 2] {
        const OFF: f64 = 1.0 / 16.0;
        let last = self.mips.len() - 1;
        let level = |off: f64| (wished.clamp(finest.into(), last as f64) + off).clamp(finest.into(), last as f64);
        let mut all = [NOTHING; 2];
        for level in [level(-OFF), level(OFF), level(OFF).floor().max(level(-OFF))] {
            let mip = level.floor() as usize;
            let [near, far] = [mip, (mip + 1).min(last)].map(|mip| self.between(mip, d));
            let mixed = [0, 1].map(|n| [0, 1].map(|end| near[n][end] + (far[n][end] - near[n][end]) * level.fract()));
            all = [both(all[0], mixed[0]), both(all[1], mixed[1])];
        }
        all
    }

    /// Each mip in squares of at most `piece` texels, and all texels as they lie in a buffer.
    fn squares(&self, piece: u32) -> (Vec<Square>, Vec<u8>) {
        let (mut squares, mut bytes) = (Vec::new(), Vec::new());
        for (mip, faces) in self.mips.iter().enumerate() {
            let n = self.side >> mip;
            let side = piece.min(n);
            for (face, texels) in faces.iter().enumerate() {
                for (y, x) in (0..n).step_by(side as usize).flat_map(|y| (0..n).step_by(side as usize).map(move |x| (y, x))) {
                    bytes.resize(bytes.len().next_multiple_of(4), 0x55);
                    squares.push(Square { offset: bytes.len() as u64, mip: mip as u32, face: face as u32, x, y, side });
                    for row in y..y + side {
                        let from = (row * n + x) as usize;
                        bytes.extend(texels[from..from + side as usize].iter().flatten().map(|n| *n as u8));
                    }
                }
            }
        }
        (squares, bytes)
    }
}

/// What a picture shows: its middle, and what its right and its upper edge add to that.
#[derive(Clone, Copy, Debug)]
struct Look {
    right: [f32; 3],
    up: [f32; 3],
    ahead: [f32; 3],
}

impl Look {
    /// Straight at each face, and so wide that its edges and corners are in the picture; and three others.
    fn all() -> Vec<Self> {
        const WIDE: f64 = 1.3;
        let narrow = |v: [f64; 3], by: f64| v.map(|v| (v * by) as f32);
        let at = |[along, down, out]: [[f64; 3]; 3]| Self { right: narrow(along, WIDE), up: narrow(down, -WIDE), ahead: narrow(out, 1.0) };
        let mut rng = Rng(3);
        let any = |_| {
            let [a, b] = [(); 2].map(|()| rng.direction());
            let (right, up) = (a.cross(b).normalize(), a.cross(a.cross(b)).normalize());
            let [right, up, ahead] = [right, up, a].map(|v| [v.x, v.y, v.z].map(|v| v as f32));
            Self { right, up, ahead }
        };
        FACES.map(at).into_iter().chain((0..3).map(any)).collect()
    }

    fn direction(&self, x: u32, y: u32) -> [f64; 3] {
        let [x, y] = [x, y].map(|n| (2 * n + 1) as f64 / f64::from(SIZE) - 1.0);
        [0, 1, 2].map(|k| f64::from(self.ahead[k]) + x * f64::from(self.right[k]) - y * f64::from(self.up[k]))
    }
}

#[track_caller]
fn ok(result: VkResult) {
    assert_eq!(result, VK_SUCCESS);
}

const COLOR: VkImageSubresourceLayers =
    VkImageSubresourceLayers { aspectMask: VK_IMAGE_ASPECT_COLOR_BIT, mipLevel: 0, baseArrayLayer: 0, layerCount: 1 };
const PUSHED: u32 = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;

/// A cube, the texels that go into it, and a program that shows it.
struct Bench {
    gpu: Gpu,
    cube: Cube,
    texels: HostBuffer,
    /// Something else that the program has as set 0, or [`Bindings::NULL`].
    other: Bindings,
    layout: VkPipelineLayout,
    pipeline: VkPipeline,
    pass: VkRenderPass,
    target: Image,
    framebuffer: VkFramebuffer,
    picture: HostBuffer,
    pool: VkCommandPool,
    commands: VkCommandBuffer,
    fence: VkFence,
}

impl Bench {
    fn new(side: u32, sets: usize, bytes: &[u8], with_other: bool) -> Self {
        let mut gpu = Gpu::new(vulkan_library().as_deref(), None).expect("Vulkan");
        let cube = gpu.create_cube(side, FORMAT, sets).expect("a cube");
        let texels = gpu.create_host_buffer(bytes.len() as u64, VK_BUFFER_USAGE_TRANSFER_SRC_BIT).expect("a buffer");
        let other = if with_other { gpu.create_word_bindings(48).expect("bindings") } else { Bindings::NULL };
        const HALVES: u32 = VK_FORMAT_R16G16B16A16_SFLOAT;
        let pass = gpu.create_color_render_pass(HALVES, PassEnd::CopySource).expect("a pass");
        let usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
        let target = gpu.create_image(SIZE, SIZE, HALVES, usage).expect("a target");
        let picture = gpu.create_host_buffer(u64::from(SIZE * SIZE * 8), VK_BUFFER_USAGE_TRANSFER_DST_BIT).expect("a buffer");
        let (pool, commands) = gpu.create_command_pool().expect("commands");
        let fence = gpu.create_fence().expect("a fence");
        // SAFETY: all handles are live objects of this `Gpu`, made above. The buffer is as long as the
        // texels, and nobody reads it yet. The programs are what `xtask shaders` made of a vertex and a
        // fragment shader that belong together, and their one set and their 48 bytes are in the layout.
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), texels.mapped, bytes.len());
            let layout = gpu.create_cube_layout(48, &cube, [with_other.then_some(&other), None]).expect("a layout");
            let desc = ScreenPipelineDesc {
                what: &"a probe",
                vert: &PROBE_VERT,
                frag: &PROBE_FRAG,
                layout,
                render_pass: pass,
                subpass: 0,
                deep: false,
            };
            let pipeline = gpu.create_screen_pipeline(&desc).expect("a pipeline");
            let framebuffer = gpu.create_framebuffer(pass, target.view, SIZE, SIZE).expect("a framebuffer");
            Self { gpu, cube, texels, other, layout, pipeline, pass, target, framebuffer, picture, pool, commands, fence }
        }
    }

    /// A frame: `squares` are copied, then a picture is drawn of what is seen of mip `mip` with set `set`.
    fn frame(&mut self, squares: &[Square], ends: [bool; 2], look: &Look, mip: f32, set: u32) -> Vec<[f32; 2]> {
        let (d, commands) = (*self.gpu.fns(), self.commands);
        let l = *self.gpu.loaded_layer_fns().expect("they were loaded for the cube");
        let area = VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent: VkExtent2D { width: SIZE, height: SIZE } };
        let (right, up, ahead) = (look.right, look.up, look.ahead);
        let pushed: [f32; 12] = [right[0], right[1], right[2], 0.0, up[0], up[1], up[2], 0.0, ahead[0], ahead[1], ahead[2], mip];
        // SAFETY: the handles are live objects of this `Gpu`; every frame is waited for before the next one, so
        // nothing of it is in use; pointers are to locals, as many as stated; what is drawn with is
        // bound, and what is copied from lies in the layout that the pass leaves.
        unsafe {
            let begin = VkCommandBufferBeginInfo { flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT, ..VkCommandBufferBeginInfo::new() };
            ok((d.vkBeginCommandBuffer)(commands, &begin));
            if !squares.is_empty() {
                self.gpu.record_squares(commands, &self.cube, &self.texels, squares, ends).expect("squares that fit");
            }
            let clear = VkClearValue { color: [0.0; 4] };
            let pass = VkRenderPassBeginInfo {
                renderPass: self.pass,
                framebuffer: self.framebuffer,
                renderArea: area,
                clearValueCount: 1,
                pClearValues: &clear,
                ..VkRenderPassBeginInfo::new()
            };
            (d.vkCmdBeginRenderPass)(commands, &pass, VK_SUBPASS_CONTENTS_INLINE);
            let viewport = VkViewport { x: 0.0, y: 0.0, width: SIZE as f32, height: SIZE as f32, minDepth: 0.0, maxDepth: 1.0 };
            (d.vkCmdSetViewport)(commands, 0, 1, &viewport);
            (d.vkCmdSetScissor)(commands, 0, 1, &area);
            (d.vkCmdBindPipeline)(commands, VK_PIPELINE_BIND_POINT_GRAPHICS, self.pipeline);
            if !self.other.set.is_null() {
                // Bound by somebody who knows nothing of the cube, as land is.
                (l.vkCmdBindDescriptorSets)(commands, VK_PIPELINE_BIND_POINT_GRAPHICS, self.other.layout, 0, 1, &self.other.set, 0, null());
            }
            let set = self.cube.set(set);
            (l.vkCmdBindDescriptorSets)(commands, VK_PIPELINE_BIND_POINT_GRAPHICS, self.layout, 2, 1, &set, 0, null());
            (d.vkCmdPushConstants)(commands, self.layout, PUSHED, 0, size_of_val(&pushed) as u32, pushed.as_ptr().cast());
            (d.vkCmdDraw)(commands, 3, 1, 0, 0);
            (d.vkCmdEndRenderPass)(commands);
            let size = VkExtent3D { width: SIZE, height: SIZE, depth: 1 };
            let region = VkBufferImageCopy { imageSubresource: COLOR, imageExtent: size, ..VkBufferImageCopy::zeroed() };
            let (from, to) = (self.target.image, self.picture.buffer);
            (d.vkCmdCopyImageToBuffer)(commands, from, VK_IMAGE_LAYOUT_TRANSFER_SRC_OPTIMAL, to, 1, &region);
            let to_the_cpu = VkBufferMemoryBarrier {
                srcAccessMask: VK_ACCESS_TRANSFER_WRITE_BIT,
                dstAccessMask: VK_ACCESS_HOST_READ_BIT,
                srcQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
                dstQueueFamilyIndex: VK_QUEUE_FAMILY_IGNORED,
                buffer: to,
                size: VK_WHOLE_SIZE,
                ..VkBufferMemoryBarrier::new()
            };
            let (copied, read) = (VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT);
            (d.vkCmdPipelineBarrier)(commands, copied, read, 0, 0, null(), 1, &to_the_cpu, 0, null());
            ok((d.vkEndCommandBuffer)(commands));
            let submit = VkSubmitInfo { commandBufferCount: 1, pCommandBuffers: &commands, ..VkSubmitInfo::new() };
            ok((d.vkQueueSubmit)(self.gpu.queue(), 1, &submit, self.fence));
            const A_MINUTE: u64 = 60_000_000_000;
            ok((d.vkWaitForFences)(self.gpu.device(), 1, &self.fence, VK_TRUE, A_MINUTE));
            ok((d.vkResetFences)(self.gpu.device(), 1, &self.fence));
        }
        // SAFETY: the buffer is mapped and has this many bytes. The GPU has written them, and is done.
        let bytes = unsafe { core::slice::from_raw_parts(self.picture.mapped, (SIZE * SIZE * 8) as usize) };
        let number = |two: &[u8]| f16_to_f32(u16::from_le_bytes([two[0], two[1]]));
        bytes.chunks_exact(8).map(|pixel| [number(&pixel[..2]), number(&pixel[2..4])]).collect()
    }

    /// Requires that a program that asks for `mip` sees what `texels` say, and no mip before `finest`.
    /// `set` is the one that is for that.
    #[track_caller]
    fn sees(&mut self, squares: &[Square], ends: [bool; 2], texels: &Texels, look: &Look, mip: f32, set: u32) {
        let picture = self.frame(squares, ends, look, mip, set);
        let (mut wrong, mut room) = (Vec::new(), 0.0);
        for (n, seen) in picture.iter().enumerate() {
            let (x, y) = (n as u32 % SIZE, n as u32 / SIZE);
            for (number, [least, most]) in texels.seen(look.direction(x, y), mip.into(), set).into_iter().enumerate() {
                room += (most - least) / (2.0 * picture.len() as f64);
                // A step of the format, and what a number loses that is cut to a half float.
                let slack = 1.0 / 127.0 + 1.0 / 1024.0;
                let got = f64::from(seen[number]);
                if !(least - slack..=most + slack).contains(&got) {
                    wrong.push(format!("pixel ({x}, {y}), number {number}: {got:.4}, not {least:.4} to {most:.4}"));
                }
            }
        }
        let some = &wrong[..wrong.len().min(6)];
        assert!(wrong.is_empty(), "{} wrong of {}, mip {mip}, set {set}, {look:?}: {some:#?}", wrong.len(), 2 * picture.len());
        // The texels are between -1 and 1. (If anything went, there would be nothing to see here.)
        assert!(room < 0.35, "mip {mip}: whatever is seen is right within {room:.2}");
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        // SAFETY: made in `new` from this `Gpu`, destroyed once, and every frame was waited for.
        unsafe {
            self.gpu.destroy_framebuffer(self.framebuffer);
            self.gpu.destroy_pipeline(self.pipeline);
            self.gpu.destroy_pipeline_layout(self.layout);
            self.gpu.destroy_bindings(self.other);
            self.gpu.destroy_render_pass(self.pass);
            self.gpu.destroy_image(self.target);
            self.gpu.destroy_host_buffer(self.picture);
            self.gpu.destroy_host_buffer(self.texels);
            self.gpu.destroy_cube(self.cube);
            self.gpu.destroy_command_pool(self.pool);
            self.gpu.destroy_fence(self.fence);
        }
    }
}

/// In all directions, over edges and corners, for every mip and between them.
#[test]
fn e2e_a_cube_is_read_as_vulkan_says() {
    let _gpu = gpu_lock();
    let texels = Texels::made_up(16);
    let (squares, bytes) = texels.squares(8);
    let looks = Look::all();
    // (It is the same whether the program has anything else to read or not.)
    for (with_other, looks) in [(false, &looks[..]), (true, &looks[..2])] {
        let mut bench = Bench::new(16, 1, &bytes, with_other);
        bench.sees(&squares, [true, true], &texels, &looks[0], 0.0, 0);
        for look in looks {
            // One that is too small, and one that is too large, are the nearest that there is.
            for mip in [0.0, 0.3, 1.0, 1.5, 2.8, 4.0, -3.0, 9.0] {
                bench.sees(&[], [false; 2], &texels, look, mip, 0);
            }
        }
    }
}

/// Small mips first, in several frames, as the engine does it. Whatever is there can be read, and nothing else
/// is, however small a pixel is.
#[test]
fn e2e_a_cube_is_read_while_it_is_filled() {
    let _gpu = gpu_lock();
    let texels = Texels::made_up(32);
    let (squares, bytes) = texels.squares(8);
    let mut bench = Bench::new(32, 3, &bytes, false);
    let looks = Look::all();
    let of = |mips: core::ops::RangeInclusive<u32>| -> Vec<Square> { squares.iter().filter(|s| mips.contains(&s.mip)).copied().collect() };
    let (small, middle, large) = (of(2..=5), of(1..=1), of(0..=0));
    // (Each frame brings more squares than one command takes, or fewer.)
    let (one_part, other_part) = middle.split_at(5);
    let (first_half, second_half) = large.split_at(40);
    let frames: [(&[Square], u32); 6] = [(&small, 2), (one_part, 2), (other_part, 1), (first_half, 1), (second_half, 0), (&[], 0)];
    for (n, (squares, finest)) in frames.into_iter().enumerate() {
        let ends = [n == 0, n == 4];
        bench.sees(squares, ends, &texels, &looks[n], 0.0, finest);
        for (look, mip) in looks.iter().zip([0.0, 0.7, 1.0, 1.5, 2.0, 3.4]) {
            bench.sees(&[], [false; 2], &texels, look, mip, finest);
        }
    }
}

/// All faces and all mips.
fn whole(mips: u32) -> String {
    format!(
        "VkImageSubresourceRange {{ aspectMask: {VK_IMAGE_ASPECT_COLOR_BIT}, baseMipLevel: 0, levelCount: {mips}, baseArrayLayer: 0, layerCount: 6 }}"
    )
}

/// What stands between the copies and those who read, word for word. A CPU driver draws the right picture without
/// any of it.
#[test]
fn e2e_copies_into_a_cube_are_ordered() {
    let _gpu = gpu_lock();
    let texels = Texels::made_up(32);
    let (squares, bytes) = texels.squares(8);
    let mut bench = Bench::new(32, 2, &bytes, false);
    let look = Look::all()[0];
    let (small, large) = squares.iter().copied().partition::<Vec<_>, _>(|square| square.mip > 0);
    let (some, rest) = large.split_at(20);

    let barrier = |[before, after]: [u32; 2], [written, used]: [u32; 2], [old, new]: [u32; 2]| {
        format!(
            "vkCmdPipelineBarrier(VkCommandBuffer#1, {before}, {after}, 0, 0, null, 0, null, 1, \
             [VkImageMemoryBarrier {{ srcAccessMask: {written}, dstAccessMask: {used}, oldLayout: {old}, newLayout: {new}, \
             srcQueueFamilyIndex: {VK_QUEUE_FAMILY_IGNORED}, dstQueueFamilyIndex: {VK_QUEUE_FAMILY_IGNORED}, image: VkImage#1, \
             subresourceRange: {} }}])",
            whole(6)
        )
    };
    let copies = |squares: &[Square]| -> Vec<String> {
        let region = |s: &Square| {
            format!(
                "VkBufferImageCopy {{ bufferOffset: {}, bufferRowLength: 0, bufferImageHeight: 0, \
                 imageSubresource: VkImageSubresourceLayers {{ aspectMask: {VK_IMAGE_ASPECT_COLOR_BIT}, mipLevel: {}, baseArrayLayer: {}, layerCount: 1 }}, \
                 imageOffset: VkOffset3D {{ x: {}, y: {}, z: 0 }}, imageExtent: VkExtent3D {{ width: {}, height: {}, depth: 1 }} }}",
                s.offset, s.mip, s.face, s.x, s.y, s.side, s.side
            )
        };
        let copy = |some: &[Square]| {
            let regions: Vec<String> = some.iter().map(region).collect();
            format!(
                "vkCmdCopyBufferToImage(VkCommandBuffer#1, VkBuffer#1, VkImage#1, {VK_IMAGE_LAYOUT_GENERAL}, {}, [{}])",
                some.len(),
                regions.join(", ")
            )
        };
        squares.chunks(16).map(copy).collect()
    };
    let (copied, read) = (VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_FRAGMENT_SHADER_BIT);
    let (writes, reads) = (VK_ACCESS_TRANSFER_WRITE_BIT, VK_ACCESS_SHADER_READ_BIT);
    // Mips are copied to while others are read: one layout is good for both.
    let (nothing, both, done) = (VK_IMAGE_LAYOUT_UNDEFINED, VK_IMAGE_LAYOUT_GENERAL, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL);

    for (squares, ends, finest, before, after) in [
        // What was in it before is of no interest, but it has to have a layout before the first copy.
        (
            &small[..],
            [true, false],
            1,
            Some(barrier([VK_PIPELINE_STAGE_TOP_OF_PIPE_BIT, copied], [0, writes], [nothing, both])),
            barrier([copied, read], [writes, reads], [both, both]),
        ),
        (some, [false, false], 1, None, barrier([copied, read], [writes, reads], [both, both])),
        // The frame before may still read when this one changes the layout: that has to wait.
        (rest, [false, true], 0, None, barrier([copied | read, read], [writes, reads], [both, done])),
    ] {
        let journal = journal::record();
        bench.frame(squares, ends, &look, 0.0, finest);
        let lines = journal.take();
        let expected: Vec<String> = before.into_iter().chain(copies(squares)).chain([after]).collect();
        assert!(lines[0].starts_with("vkBeginCommandBuffer("), "{}", lines[0]);
        for (n, (got, expected)) in lines[1..].iter().zip(&expected).enumerate() {
            assert_eq!(got, expected, "command {n} of a frame that ends in {ends:?}");
        }
        // All of it before the pass, which on a phone must not be broken up.
        assert!(lines[1 + expected.len()].starts_with("vkCmdBeginRenderPass("), "{}", lines[1 + expected.len()]);
    }
}

/// What a driver is told about a cube, word for word. One on the CPU needs little of it to do the right thing.
#[test]
fn e2e_a_cube_is_made_for_what_is_done_with_it() {
    let _gpu = gpu_lock();
    let mut gpu = Gpu::new(vulkan_library().as_deref(), None).expect("Vulkan");
    let other = gpu.create_word_bindings(48).expect("bindings");
    let journal = journal::record();
    let cube = gpu.create_cube(32, FORMAT, 3).expect("a cube");
    let made = journal.take();
    let same = |command: &str, expected: &[String]| {
        let found: Vec<&String> = made.iter().filter(|line| line.split('(').next() == Some(command)).collect();
        assert_eq!(found, expected.iter().collect::<Vec<_>>());
    };
    // Six layers and all mips, copied to and read. Only images that say so can be read as a cube.
    let usage = VK_IMAGE_USAGE_TRANSFER_DST_BIT | VK_IMAGE_USAGE_SAMPLED_BIT;
    same(
        "vkCreateImage",
        &[format!(
            "vkCreateImage(VkDevice#1, VkImageCreateInfo {{ flags: {VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT}, imageType: {VK_IMAGE_TYPE_2D}, \
             format: {FORMAT}, extent: VkExtent3D {{ width: 32, height: 32, depth: 1 }}, mipLevels: 6, arrayLayers: 6, \
             samples: {VK_SAMPLE_COUNT_1_BIT}, tiling: {VK_IMAGE_TILING_OPTIMAL}, usage: {usage}, sharingMode: {VK_SHARING_MODE_EXCLUSIVE}, \
             queueFamilyIndexCount: 0, pQueueFamilyIndices: null, initialLayout: {VK_IMAGE_LAYOUT_UNDEFINED} }}, null, out)"
        )],
    );
    same(
        "vkCreateImageView",
        &[format!(
            "vkCreateImageView(VkDevice#1, VkImageViewCreateInfo {{ flags: 0, image: VkImage#1, viewType: {VK_IMAGE_VIEW_TYPE_CUBE}, \
             format: {FORMAT}, components: VkComponentMapping {{ r: 0, g: 0, b: 0, a: 0 }}, subresourceRange: {} }}, null, out)",
            whole(6)
        )],
    );
    // Each reads mips from another one on, down to the smallest. Nothing is asked for that a device may
    // lack: no anisotropy, and no comparison.
    let (linear, clamp) = (VK_FILTER_LINEAR, VK_SAMPLER_ADDRESS_MODE_CLAMP_TO_EDGE);
    let sampler = |finest: u32| {
        format!(
            "vkCreateSampler(VkDevice#1, VkSamplerCreateInfo {{ flags: 0, magFilter: {linear}, minFilter: {linear}, \
             mipmapMode: {VK_SAMPLER_MIPMAP_MODE_LINEAR}, addressModeU: {clamp}, addressModeV: {clamp}, addressModeW: {clamp}, mipLodBias: 0, \
             anisotropyEnable: {VK_FALSE}, maxAnisotropy: 0, compareEnable: {VK_FALSE}, compareOp: 0, minLod: {finest}, maxLod: 5, \
             borderColor: 0, unnormalizedCoordinates: {VK_FALSE} }}, null, out)"
        )
    };
    same("vkCreateSampler", &[0, 1, 2].map(sampler));
    const READ: u32 = VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER;
    let layout = |bindings: &str| {
        format!("vkCreateDescriptorSetLayout(VkDevice#1, VkDescriptorSetLayoutCreateInfo {{ flags: 0, {bindings} }}, null, out)")
    };
    // (There was one more, with nothing in it, for programs that have no land or no stars. Drivers of Adreno 5xx crash on
    // such a one between two others: docs/DRIVERS.md.)
    same(
        "vkCreateDescriptorSetLayout",
        &[layout(&format!(
            "bindingCount: 1, pBindings: [VkDescriptorSetLayoutBinding {{ binding: 0, descriptorType: {READ}, descriptorCount: 1, \
             stageFlags: {VK_SHADER_STAGE_FRAGMENT_BIT}, pImmutableSamplers: null }}]"
        ))],
    );
    same(
        "vkCreateDescriptorPool",
        &[format!(
            "vkCreateDescriptorPool(VkDevice#1, VkDescriptorPoolCreateInfo {{ flags: 0, maxSets: 3, poolSizeCount: 1, \
             pPoolSizes: [VkDescriptorPoolSize {{ type: {READ}, descriptorCount: 3 }}] }}, null, out)"
        )],
    );
    // The first one is for a cube in which everything is there, and the others for one that is being filled:
    // each names the layout that the image has when it is used.
    let write = |(n, layout): (u32, u32)| {
        format!(
            "vkUpdateDescriptorSets(VkDevice#1, 1, [VkWriteDescriptorSet {{ dstSet: VkDescriptorSet#{n}, dstBinding: 0, dstArrayElement: 0, \
             descriptorCount: 1, descriptorType: {READ}, pImageInfo: [VkDescriptorImageInfo {{ sampler: VkSampler#{n}, \
             imageView: VkImageView#1, imageLayout: {layout} }}], pBufferInfo: null, pTexelBufferView: null }}], 0, null)"
        )
    };
    let (filling, filled) = (VK_IMAGE_LAYOUT_GENERAL, VK_IMAGE_LAYOUT_SHADER_READ_ONLY_OPTIMAL);
    same("vkUpdateDescriptorSets", &[(1, filled), (2, filling), (3, filling)].map(write));

    // A program has the cube as set 2. What is in the sets before it is somebody else's. Where a program has nothing there could be
    // a cube, too: its layout says so, for a driver has to hear something, and it takes no notice of a set that no program reads.
    for (others, [first, second]) in [([None; 2], [1, 1]), ([Some(&other), None], [2, 1]), ([None, Some(&other)], [1, 2])] {
        // SAFETY: made above, and alive.
        let layout = unsafe { gpu.create_cube_layout(48, &cube, others) }.expect("a layout");
        let expected = format!(
            "vkCreatePipelineLayout(VkDevice#1, VkPipelineLayoutCreateInfo {{ flags: 0, setLayoutCount: 3, pSetLayouts: \
             [VkDescriptorSetLayout#{first}, VkDescriptorSetLayout#{second}, VkDescriptorSetLayout#1], pushConstantRangeCount: 1, \
             pPushConstantRanges: [VkPushConstantRange {{ stageFlags: {PUSHED}, offset: 0, size: 48 }}] }}, null, out)"
        );
        assert_eq!(journal.take(), [expected]);
        // SAFETY: made above, and nothing uses it.
        unsafe { gpu.destroy_pipeline_layout(layout) };
        journal.take();
    }
    // SAFETY: made above, and nothing uses them.
    unsafe {
        gpu.destroy_cube(cube);
        gpu.destroy_bindings(other);
    }
}

#[test]
fn e2e_what_no_cube_can_be_is_refused() {
    let _gpu = gpu_lock();
    let mut gpu = Gpu::new(vulkan_library().as_deref(), None).expect("Vulkan");
    let before = counts();
    const { assert!(MAX_CUBE_SETS == 8) };
    let (side, sets) = (GpuError::InvalidArgument("the side of a cube"), GpuError::InvalidArgument("the sets of a cube"));
    for (asked, expected) in [
        ((0, FORMAT, 1), side),
        ((3, FORMAT, 1), side),
        ((1025, FORMAT, 1), side),
        ((u32::MAX, FORMAT, 1), side),
        ((1024, FORMAT, 0), sets),
        ((1024, FORMAT, MAX_CUBE_SETS + 1), sets),
        // A cube of 4 texels has three mips.
        ((4, FORMAT, 4), sets),
        ((64, VK_FORMAT_UNDEFINED, 1), GpuError::UnsupportedFormat(VK_FORMAT_UNDEFINED)),
        ((64, 1_000_000, 1), GpuError::UnsupportedFormat(1_000_000)),
        // (Known, but not for this.)
        ((64, VK_FORMAT_S8_UINT, 1), GpuError::UnsupportedFormat(VK_FORMAT_S8_UINT)),
    ] {
        assert_eq!(gpu.create_cube(asked.0, asked.1, asked.2).err(), Some(expected), "{asked:?}");
    }
    assert_eq!(since(&before), [], "none of it reached the driver");

    // What depends on the device: it is asked for exactly this, and refuses more than it can.
    assert_eq!(gpu.check_cube(4096, FORMAT, 8), Ok(()), "Vulkan promises cubes of this size");
    assert!(matches!(gpu.create_cube(1 << 31, FORMAT, 1).err(), Some(GpuError::TargetTooLarge { .. })));
    type Change = fn(&mut VkFormatProperties, &mut VkImageFormatProperties);
    let refused = Err(GpuError::UnsupportedFormat(FORMAT));
    let cases: [(Change, Result<(), GpuError>); 9] = [
        (|_, _| {}, Ok(())),
        (|format, _| format.optimalTilingFeatures &= !VK_FORMAT_FEATURE_SAMPLED_IMAGE_BIT, refused),
        (|format, _| format.optimalTilingFeatures &= !VK_FORMAT_FEATURE_SAMPLED_IMAGE_FILTER_LINEAR_BIT, refused),
        (|format, _| format.optimalTilingFeatures &= !VK_FORMAT_FEATURE_TRANSFER_DST_BIT, refused),
        (|_, image| image.maxMipLevels = 6, refused),
        (|_, image| image.maxMipLevels = 7, Ok(())),
        (|_, image| image.maxArrayLayers = 5, refused),
        (|_, image| image.maxExtent.width = 63, Err(GpuError::TargetTooLarge { max: 63 })),
        (|_, image| image.maxExtent.height = 63, Err(GpuError::TargetTooLarge { max: 63 })),
    ];
    for (n, (change, expected)) in cases.into_iter().enumerate() {
        let _changed = change_reports(move |report| {
            let (mut format, mut image) = (VkFormatProperties::zeroed(), VkImageFormatProperties::zeroed());
            match report {
                Report::Format(FORMAT, about) => change(about, &mut image),
                Report::Image(about) => change(&mut format, about),
                _ => {}
            }
        });
        assert_eq!(gpu.check_cube(64, FORMAT, 1), expected, "case {n}");
    }
    // (It is asked about a cube, of which it may allow less than of other images.)
    let journal = journal::record();
    gpu.check_cube(64, FORMAT, 1).unwrap();
    let asked = journal.take().pop().unwrap();
    let usage = VK_IMAGE_USAGE_SAMPLED_BIT | VK_IMAGE_USAGE_TRANSFER_DST_BIT;
    let about = format!("{FORMAT}, {VK_IMAGE_TYPE_2D}, {VK_IMAGE_TILING_OPTIMAL}, {usage}, {VK_IMAGE_CREATE_CUBE_COMPATIBLE_BIT}, out)");
    assert!(asked.starts_with("vkGetPhysicalDeviceImageFormatProperties(") && asked.ends_with(&about), "{asked}");
    assert_eq!(gpu.stats(), GpuMemStats::default());
}

/// Vulkan does not look where a copy goes, or where it comes from. So nothing is recorded that is not within both.
#[test]
fn e2e_squares_that_do_not_fit_are_not_copied() {
    let _gpu = gpu_lock();
    let bench = Bench::new(32, 1, &[0; 1024], false);
    let good = Square { offset: 512, mip: 1, face: 5, x: 0, y: 0, side: 16 };
    let record = |squares: &[Square]| {
        let begin = VkCommandBufferBeginInfo::new();
        // SAFETY: the commands are recorded and never submitted.
        unsafe {
            ok((bench.gpu.fns().vkBeginCommandBuffer)(bench.commands, &begin));
            let journal = journal::record();
            let result = bench.gpu.record_squares(bench.commands, &bench.cube, &bench.texels, squares, [true, true]);
            let recorded = journal.take().len();
            ok((bench.gpu.fns().vkEndCommandBuffer)(bench.commands));
            (result, recorded)
        }
    };
    // It ends where the buffer ends, and where the mip ends.
    assert_eq!(record(&[good]), (Ok(()), 3));
    assert_eq!(record(&[Square { offset: 1020, mip: 0, x: 31, y: 31, side: 1, ..good }]), (Ok(()), 3));
    let refused = Err(GpuError::InvalidArgument("a square that is not within its buffer and its image"));
    for wrong in [
        Square { side: 0, ..good },
        Square { side: 17, offset: 0, ..good },
        Square { side: u32::MAX, offset: 0, ..good },
        Square { x: 1, ..good },
        Square { y: 1, ..good },
        Square { x: u32::MAX, ..good },
        Square { y: u32::MAX, ..good },
        Square { face: 6, ..good },
        Square { mip: 2, ..good },
        Square { mip: 6, side: 1, ..good },
        Square { mip: 32, side: 1, ..good },
        Square { mip: 40, side: 1, ..good },
        Square { offset: 516, ..good },
        Square { offset: 510, side: 8, ..good },
        Square { offset: u64::MAX - 3, ..good },
    ] {
        assert_eq!(record(&[good, wrong]), (refused, 0), "{wrong:?}");
    }
    // A cube that was never made, too.
    // SAFETY: it returns before it looks at a handle.
    let never = unsafe { bench.gpu.record_squares(bench.commands, &Cube::NULL, &bench.texels, &[good], [true, true]) };
    assert_eq!(never, Err(GpuError::UnsupportedFormat(VK_FORMAT_UNDEFINED)));
}

#[test]
fn e2e_a_cube_that_cannot_be_made_leaves_nothing_behind() {
    let _gpu = gpu_lock();
    let failed = fail_each_call("a cube", |journal, failing| {
        let mut gpu = Gpu::new(vulkan_library().as_deref(), None).expect("Vulkan");
        let before = journal.take();
        let made = gpu.create_cube(64, FORMAT, 4);
        assert_eq!(made.is_err(), failing.is_some(), "{failing:?}: {made:?}");
        if let Ok(cube) = made {
            // The image, its view, four samplers, a layout and a pool; and the texels of all mips.
            assert_eq!((gpu.stats().live_objects, gpu.stats().live_allocations), (8, 1));
            assert!(gpu.stats().live_bytes >= 6 * 2 * (64 * 64 + 32 * 32 + 16 * 16 + 8 * 8 + 4 * 4 + 2 * 2 + 1));
            assert!([0, 1, 2, 3].iter().all(|n| !cube.set(*n).is_null()) && [4, 7, 8, u32::MAX].iter().all(|n| cube.set(*n).is_null()));
            // SAFETY: made above, and nothing uses it.
            unsafe { gpu.destroy_cube(cube) };
        }
        let during = journal.take();
        assert_eq!(gpu.stats(), GpuMemStats { peak_bytes: gpu.stats().peak_bytes, ..GpuMemStats::default() }, "{failing:?}");
        [before, during]
    });
    // One about the image, thirteen commands to load (two of them are for the numbers of corners, since there are buildings), four
    // calls for the image, four samplers, a layout, a pool, its sets.
    assert_eq!(failed, 1 + 13 + 4 + 4 + 1 + 1 + 1);
}
