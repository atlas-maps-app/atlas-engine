//! Walls before a viewer: what is closer hides what is farther away, in whatever order they are drawn.
//!
//! What a picture of them has to show is worked out once more, in `f64`, from where each wall is: a ray goes
//! through every sample of a pixel, and the first wall that it meets is what the sample shows. Nothing here
//! knows what the GPU was told about depth. The corners of a triangle lie on a grid of 1/16 of a pixel or a finer
//! one (`subPixelPrecisionBits` is at least four), so close to an edge a sample may see either side.
//!
//! SwiftShader takes how far away something is from the wrong place: for a sample on the right of a pixel's middle
//! from as far on its left, and the other way round. So where two walls go through each other up to three samples of
//! a pixel show the wrong one. That is asked once ([`Bench::is_turned`]), and expected of it then.

use atlas_frame::NEAR;
use atlas_gpu::{DepthImages, Gpu, GpuError, HostBuffer, Image, MaskImages, PassEnd, ScreenPipelineDesc};
use atlas_math::f16_to_f32;
use atlas_vk::*;
use core::ptr::null;
use e2e::gpu_lock;
use e2e::probe_gen::{WALL_FRAG, WALL_VERT};
use e2e::vulkan_library;

/// Pixels along each side of a picture. It shows 45 degrees to each side of the way ahead.
const SIZE: u32 = 48;
/// A quarter of a colour, for one sample of four, is exact in it.
const FORMAT: u32 = VK_FORMAT_R16G16B16A16_SFLOAT;
/// The colours that are told apart: of three walls, and of what is behind all of them.
const COLORS: usize = 4;

/// One corner of a wall, and what its two sides add to that: how far to the right, down and ahead, in metres.
/// There is a right angle between them.
#[derive(Clone, Copy, Debug)]
struct Wall {
    corner: [f64; 3],
    along: [f64; 3],
    up: [f64; 3],
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

impl Wall {
    /// One that the viewer looks straight at.
    fn facing([left, right]: [f64; 2], [top, bottom]: [f64; 2], ahead: f64) -> Self {
        Self { corner: [left, bottom, ahead], along: [right - left, 0.0, 0.0], up: [0.0, top - bottom, 0.0] }
    }

    /// The same from its other side.
    fn turned_round(self) -> Self {
        Self { along: self.up, up: self.along, ..self }
    }

    /// Away from whoever sees its corners go against the clock.
    fn away(&self) -> [f64; 3] {
        let (a, b) = (self.up, self.along);
        [0, 1, 2].map(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
    }

    /// How far ahead a ray gets to the plane that it lies in, if the ray goes so far to the right and down with each metre
    /// ahead. That is one over a number which is the same amount more for every pixel to the right, and for every one down.
    fn ahead(&self, [x, y]: [f64; 2]) -> f64 {
        dot(self.corner, self.away()) / dot([x, y, 1.0], self.away())
    }

    /// Whether the ray meets the wall itself, from its front and not closer than a picture begins.
    fn is_met(&self, ray @ [x, y]: [f64; 2]) -> bool {
        let ahead = self.ahead(ray);
        let place = [x * ahead, y * ahead, ahead];
        let place = [0, 1, 2].map(|i| place[i] - self.corner[i]);
        let is_on = [self.along, self.up].into_iter().all(|side| (0.0..=1.0).contains(&(dot(place, side) / dot(side, side))));
        dot([x, y, 1.0], self.away()) > 0.0 && is_on && ahead >= NEAR
    }

    /// As the vertex shader wants it.
    fn pushed(&self, color: usize) -> [f32; 16] {
        let mut all = [0.0; 16];
        for (n, ([right, down, ahead], depth)) in [(self.corner, NEAR), (self.along, 0.0), (self.up, 0.0)].into_iter().enumerate() {
            all[4 * n..4 * n + 4].copy_from_slice(&[right, down, depth, ahead].map(|number| number as f32));
        }
        // (The last colour is none of the three.)
        (0..3).for_each(|c| all[12 + c] = f32::from(c == color));
        all[15] = 1.0;
        all
    }
}

/// What is infinitely far away and covers the picture, as the globe does.
const BEHIND: [f32; 16] = [-1.0, -1.0, 0.0, 1.0, 2.0, 0.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// What the samples of each pixel show: of each colour how many at the least, and at the most. `is_turned`: which wall is
/// closer is decided as far on the other side of the pixel's middle, to the right instead of to the left.
fn expected(walls: &[Wall], is_turned: bool) -> Vec<[[u32; 2]; COLORS]> {
    // Where Vulkan has the samples of a pixel, of those that have four.
    const SAMPLES: [[f64; 2]; 4] = [[0.375, 0.125], [0.875, 0.375], [0.125, 0.625], [0.625, 0.875]];
    // So far a corner can be beside its place, and what 32 bits of float leave open (which is far less).
    const OFF: f64 = 0.5 / 16.0 + 0.005;
    let shows = |[x, y]: [f64; 2], [right, down]: [f64; 2]| {
        let decided = if is_turned { 1.0 - right } else { right };
        let ray = |right: f64| [x + right, y + down].map(|n| 2.0 * n / f64::from(SIZE) - 1.0);
        let met = walls.iter().enumerate().filter(|(_, wall)| wall.is_met(ray(right))).map(|(n, wall)| (n, wall.ahead(ray(decided))));
        met.min_by(|a, b| a.1.total_cmp(&b.1)).map_or(COLORS - 1, |(n, _)| n)
    };
    let around = [[0.0, 0.0], [-1.0, -1.0], [0.0, -1.0], [1.0, -1.0], [-1.0, 0.0], [1.0, 0.0], [-1.0, 1.0], [0.0, 1.0], [1.0, 1.0]];
    let pixels = (0..SIZE).flat_map(|y| (0..SIZE).map(move |x| [f64::from(x), f64::from(y)]));
    pixels
        .map(|pixel| {
            let mut counts = [[0; 2]; COLORS];
            for sample in SAMPLES {
                let seen = around.map(|step| shows([0, 1].map(|i| pixel[i] + OFF * step[i]), sample));
                for (color, [least, most]) in counts.iter_mut().enumerate() {
                    *least += u32::from(seen.iter().all(|seen| *seen == color));
                    *most += u32::from(seen.contains(&color));
                }
            }
            counts
        })
        .collect()
}

#[track_caller]
fn ok(result: VkResult) {
    assert_eq!(result, VK_SUCCESS);
}

const PUSHED: u32 = VK_SHADER_STAGE_VERTEX_BIT | VK_SHADER_STAGE_FRAGMENT_BIT;

/// A pass with depth, and the two programs that a picture with something that stands takes.
struct Bench {
    gpu: Gpu,
    layout: VkPipelineLayout,
    standing: VkPipeline,
    behind: VkPipeline,
    pass: VkRenderPass,
    target: Image,
    images: DepthImages,
    framebuffer: VkFramebuffer,
    picture: HostBuffer,
    pool: VkCommandPool,
    commands: VkCommandBuffer,
    fence: VkFence,
    /// See above.
    is_turned: bool,
}

impl Bench {
    fn new() -> Self {
        let mut gpu = Gpu::new(vulkan_library().as_deref(), None).expect("Vulkan");
        gpu.check_depth().expect("a depth buffer");
        let layout = gpu.create_push_layout(PUSHED, 64).expect("a layout");
        let pass = gpu.create_deep_render_pass(FORMAT, PassEnd::CopySource).expect("a pass");
        let usage = VK_IMAGE_USAGE_COLOR_ATTACHMENT_BIT | VK_IMAGE_USAGE_TRANSFER_SRC_BIT;
        let target = gpu.create_image(SIZE, SIZE, FORMAT, usage).expect("a target");
        let images = gpu.create_depth_images(SIZE, SIZE, FORMAT).expect("images with depth");
        let picture = gpu.create_host_buffer(u64::from(SIZE * SIZE * 8), VK_BUFFER_USAGE_TRANSFER_DST_BIT).expect("a buffer");
        let (pool, commands) = gpu.create_command_pool().expect("commands");
        let fence = gpu.create_fence().expect("a fence");
        let desc =
            ScreenPipelineDesc { what: &"a wall", vert: &WALL_VERT, frag: &WALL_FRAG, layout, render_pass: pass, subpass: 0, deep: true };
        // SAFETY: all handles are live objects of this `Gpu`, made above, the images of one size and format. The
        // programs are what `xtask shaders` made of a vertex and a fragment shader that belong together; their
        // 64 bytes are in the layout, and they write one colour.
        unsafe {
            let refused = gpu.create_standing_pipeline(&ScreenPipelineDesc { deep: false, ..desc });
            assert!(matches!(refused, Err(GpuError::InvalidArgument(_))), "nothing stands without depth");
            let standing = gpu.create_standing_pipeline(&desc).expect("a pipeline");
            let behind = gpu.create_screen_pipeline(&desc).expect("a pipeline");
            let framebuffer =
                gpu.create_deep_framebuffer(pass, target.view, &MaskImages::NULL, &images, SIZE, SIZE).expect("a framebuffer");
            let is_turned = false;
            let mut bench =
                Self { gpu, layout, standing, behind, pass, target, images, framebuffer, picture, pool, commands, fence, is_turned };
            bench.is_turned = bench.is_turned();
            bench
        }
    }

    /// Whether the driver decides what is closer on the wrong side of a pixel's middle, which only one is known to do.
    ///
    /// A wall on the left goes away from the viewer and ends in the middle of the 24th pixel. Another one crosses it in the
    /// first quarter of that. So of the two samples that see the first wall the one in the first eighth has it before the
    /// other wall. If that is decided in the last eighth, it is behind.
    fn is_turned(&mut self) -> bool {
        let left = Wall { corner: [-2.0, 10.0, 5.0], along: [0.0, 0.0, 91.0], up: [0.0, -20.0, 0.0] };
        let across = Wall::facing([-64.0, 64.0], [-64.0, 64.0], 64.0);
        let seen = self.draw(&[left, across], &[0, 1])[(24 * SIZE + 23) as usize];
        assert!(seen == [1.0, 3.0, 0.0, 0.0] || seen == [0.0, 4.0, 0.0, 0.0], "{seen:?}");
        let (is_turned, name) = (seen[0] == 0.0, self.gpu.info().name());
        assert!(!is_turned || name.starts_with("SwiftShader"), "{name} decides what is closer beside a sample");
        is_turned
    }

    /// The walls of these numbers, drawn in this order. [`BEHIND`] is one more than the last of them. Returns how
    /// many samples of each pixel have which colour.
    fn draw(&mut self, walls: &[Wall], order: &[usize]) -> Vec<[f32; COLORS]> {
        let (d, commands) = (*self.gpu.fns(), self.commands);
        let area = VkRect2D { offset: VkOffset2D { x: 0, y: 0 }, extent: VkExtent2D { width: SIZE, height: SIZE } };
        // SAFETY: the handles are live objects of this `Gpu`; every picture is waited for before the next one, so
        // nothing of it is in use; pointers are to locals, as many as stated; what is drawn with is bound, and what is
        // copied lies in the layout that the pass leaves.
        unsafe {
            let begin = VkCommandBufferBeginInfo { flags: VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT, ..VkCommandBufferBeginInfo::new() };
            ok((d.vkBeginCommandBuffer)(commands, &begin));
            // Colour begins at what nothing here has, and depth infinitely far away. (The target is not cleared.)
            let clear = [[0.0; 4], [1.0; 4], [0.0; 4]].map(|color| VkClearValue { color });
            let pass = VkRenderPassBeginInfo {
                renderPass: self.pass,
                framebuffer: self.framebuffer,
                renderArea: area,
                clearValueCount: 3,
                pClearValues: clear.as_ptr(),
                ..VkRenderPassBeginInfo::new()
            };
            (d.vkCmdBeginRenderPass)(commands, &pass, VK_SUBPASS_CONTENTS_INLINE);
            let viewport = VkViewport { x: 0.0, y: 0.0, width: SIZE as f32, height: SIZE as f32, minDepth: 0.0, maxDepth: 1.0 };
            (d.vkCmdSetViewport)(commands, 0, 1, &viewport);
            (d.vkCmdSetScissor)(commands, 0, 1, &area);
            for &n in order {
                let wall = walls.get(n);
                let (program, pushed) = wall.map_or((self.behind, BEHIND), |wall| (self.standing, wall.pushed(n)));
                (d.vkCmdBindPipeline)(commands, VK_PIPELINE_BIND_POINT_GRAPHICS, program);
                (d.vkCmdPushConstants)(commands, self.layout, PUSHED, 0, size_of_val(&pushed) as u32, pushed.as_ptr().cast());
                (d.vkCmdDraw)(commands, 6, 1, 0, 0);
            }
            (d.vkCmdEndRenderPass)(commands);
            let subresource =
                VkImageSubresourceLayers { aspectMask: VK_IMAGE_ASPECT_COLOR_BIT, mipLevel: 0, baseArrayLayer: 0, layerCount: 1 };
            let size = VkExtent3D { width: SIZE, height: SIZE, depth: 1 };
            let region = VkBufferImageCopy { imageSubresource: subresource, imageExtent: size, ..VkBufferImageCopy::zeroed() };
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
        let number = |two: &[u8]| 4.0 * f16_to_f32(u16::from_le_bytes([two[0], two[1]]));
        let samples = |pixel: &[u8]| {
            let [r, g, b] = [0, 2, 4].map(|i| number(&pixel[i..]));
            [r, g, b, 4.0 - r - g - b]
        };
        bytes.chunks_exact(8).map(samples).collect()
    }

    /// Requires that a picture of these walls shows what a ray meets first, whichever of them is drawn first, and
    /// what is behind them wherever none is, also if that is drawn before them. Returns how many pixels show
    /// nothing but the first wall, nothing but the second, and so on.
    #[track_caller]
    fn shows(&mut self, what: &str, walls: &[Wall]) -> [usize; COLORS] {
        let right = expected(walls, self.is_turned);
        let mut found = [0; COLORS];
        for order in orders(walls.len() + 1) {
            let picture = self.draw(walls, &order);
            let wrong: Vec<String> = picture
                .iter()
                .zip(&right)
                .enumerate()
                .filter(|(_, (seen, right))| {
                    seen.iter().zip(*right).any(|(seen, [least, most])| !(*least as f32..=*most as f32).contains(seen))
                })
                .map(|(n, (seen, right))| format!("({}, {}): {seen:?}, not {right:?}", n as u32 % SIZE, n as u32 / SIZE))
                .collect();
            let some = &wrong[..wrong.len().min(6)];
            assert!(wrong.is_empty(), "{what}, in the order {order:?}: {} pixels are wrong: {some:#?}", wrong.len());
            found = core::array::from_fn(|color| picture.iter().filter(|seen| seen[color] == 4.0).count());
        }
        // If a pixel could show anything there would be nothing to see here.
        let open = right.iter().flatten().filter(|[least, most]| least != most).count();
        assert!(open < right.len() / 4, "{what}: {open} of {} numbers are open", 4 * right.len());
        found
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        // SAFETY: made in `new` from this `Gpu`, destroyed once, and every picture was waited for.
        unsafe {
            self.gpu.destroy_framebuffer(self.framebuffer);
            self.gpu.destroy_pipeline(self.standing);
            self.gpu.destroy_pipeline(self.behind);
            self.gpu.destroy_pipeline_layout(self.layout);
            self.gpu.destroy_render_pass(self.pass);
            self.gpu.destroy_image(self.target);
            self.gpu.destroy_depth_images(self.images);
            self.gpu.destroy_host_buffer(self.picture);
            self.gpu.destroy_command_pool(self.pool);
            self.gpu.destroy_fence(self.fence);
        }
    }
}

/// Every order of so many things.
fn orders(count: usize) -> Vec<Vec<usize>> {
    match count {
        0 => vec![vec![]],
        _ => {
            let put = |order: Vec<usize>| (0..count).map(move |at| [&order[..at], &[count - 1], &order[at..]].concat());
            orders(count - 1).into_iter().flat_map(put).collect()
        }
    }
}

/// Whichever is drawn first: depth counts from the viewer, and the closer one is seen. That is so for walls that
/// face him and for those that cross each other, close to him and far away.
#[test]
fn e2e_what_is_closer_hides_what_is_farther_away() {
    let _gpu = gpu_lock();
    let mut bench = Bench::new();
    let all = (SIZE * SIZE) as usize;

    // Without any wall there is what is behind them.
    assert_eq!(bench.shows("nothing", &[]), [0, 0, 0, all]);

    // Two that face the viewer, the one half before the other.
    let (near, far) = (Wall::facing([-6.0, 2.0], [-5.0, 5.0], 10.0), Wall::facing([-4.0, 16.0], [-14.0, 6.0], 20.0));
    let [first, second, _, behind] = bench.shows("two walls", &[near, far]);
    assert!(first > all / 6 && second > all / 9 && behind > all / 9, "{first}, {second}, {behind}");

    // Two that go through each other: the one is in front on the left, and the other one on the right.
    let slanted = |left: f64, right: f64| Wall { corner: [-6.0, 7.0, left], along: [12.0, 0.0, right - left], up: [0.0, -14.0, 0.0] };
    let [first, second, ..] = bench.shows("two walls across each other", &[slanted(8.0, 14.0), slanted(14.0, 8.0)]);
    assert!(first > all / 6 && second > all / 6, "{first}, {second}");

    // Three, and of each one a part is seen on the left of the one before it.
    let three = [4.0, 8.0, 12.0].map(|ahead| Wall::facing([-0.075 * ahead * ahead, 2.0], [-0.75 * ahead, 0.75 * ahead], ahead));
    let seen = bench.shows("three walls", &three);
    assert!(seen.into_iter().all(|pixels| pixels > all / 20), "{seen:?}");

    // Five centimetres are something also five kilometres away. (In 24 bits, or with a depth that is not reversed,
    // it would take 15 metres.)
    let [near, far] = [5000.0, 5000.05].map(|ahead| Wall::facing([-3000.0, 3000.0], [-3000.0, 3000.0], ahead));
    let [first, second, ..] = bench.shows("5 cm in 5 km", &[near, far]);
    assert!(first > all / 4 && second == 0, "{first}, {second}");
}

/// A picture begins [`NEAR`] before the viewer. What is closer is not seen, nor what is behind him, also of a wall that
/// goes on before him: what is left of that is where it was.
#[test]
fn e2e_a_picture_with_depth_begins_close_to_the_viewer() {
    let _gpu = gpu_lock();
    let mut bench = Bench::new();
    let all = (SIZE * SIZE) as usize;
    let at = |ahead: f64| Wall::facing([-0.5 * ahead, 0.5 * ahead], [-0.5 * ahead, 0.5 * ahead], ahead);
    let [closer, there, ..] = bench.shows("one too close", &[at(0.99 * NEAR), at(1.01 * NEAR)]);
    assert!(closer == 0 && there > all / 5, "{closer}, {there}");
    // Along the wall of a street, that begins five metres behind him.
    let left = Wall { corner: [-2.0, 1.7, -5.0], along: [0.0, 0.0, 105.0], up: [0.0, -10.0, 0.0] };
    let end = Wall::facing([-60.0, 60.0], [-60.0, 1.7], 60.0);
    let [along, across, ..] = bench.shows("a street", &[left, end]);
    assert!(along > all / 6 && across > all / 5, "{along}, {across}");
}

/// Of a wall only the side is seen from which its corners go against the clock. So a house hides its own back walls
/// before anybody has to compare how far away they are.
#[test]
fn e2e_a_wall_is_seen_from_one_side() {
    let _gpu = gpu_lock();
    let mut bench = Bench::new();
    let (near, far) = (Wall::facing([-6.0, 2.0], [-5.0, 5.0], 10.0), Wall::facing([-4.0, 16.0], [-14.0, 6.0], 20.0));
    let [first, second, ..] = bench.shows("one from behind", &[near.turned_round(), far]);
    let [_, before, ..] = bench.shows("both from the front", &[near, far]);
    assert!(first == 0 && second > before, "{first}, {second}, {before}");
}
