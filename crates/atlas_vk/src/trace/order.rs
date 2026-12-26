//! Watches the *order* in which Vulkan objects are used (`trace` feature,
//! tests only): the part of a validation layer that this engine needs most.
//!
//! Vulkan does not check that a semaphore is free before it is signalled
//! again, that a command buffer has finished before it is recorded over, or
//! that nothing in flight uses an object that is destroyed. A CPU driver does
//! not show such a mistake either: it finishes every frame before the next
//! call. So the rules are applied to what the *application may know*: a
//! submission is finished when its fence (or the fence of a later one on the
//! same queue) has been waited for, not when the driver happens to be done.
//!
//! Commands name few of the objects they need. The others are behind them: a
//! framebuffer's views, their images, the memory of those. The watch knows what
//! needs what, so it notices when something is destroyed under a frame that
//! reaches it in any way, and when commands are submitted that lead to something
//! that is gone. (Memory that was freed may well look as if it were not.)
//!
//! [`Watch`] is the state machine: plain safe code that is told about calls
//! and collects [`violations`](Watch::take_violations). [`device`] and
//! [`swapchain`] put it between the engine and the driver. In a steady state
//! it allocates nothing, so that the budget tests still see the engine alone.
//!
//! A driver that shows every frame at once also hands out the same swapchain
//! image for ever. [`hold_shown_images`] plays a display that behaves like a
//! real one, so that tests see the images take turns.
//!
//! The size of every image is noted as well, for nothing may be drawn beyond
//! one, and no driver has to say so if something is. So is what each pass is made
//! of: a program draws only in the part it was made for of a pass like the one it
//! was made for, and a pass draws only to a framebuffer that was made for one like
//! it. (All of it is easy to mix up when there are several passes and one of
//! them is made again. The picture is right all the same on many drivers.)
//!
//! And an image that programs sample has to have been drawn to, or copied to, by commands that came before.
//! (Memory that nobody has written may well hold a picture that looks right.)
//!
//! Vulkan does not hear of it when the CPU writes to memory that shaders read. The engine says
//! so ([`written`]), and nobody may write what a frame in flight reads. Which words a draw reads only
//! its shader knows: it is taken to read one for every three vertices, and the one behind them, as
//! those do that draw what is on the ground (`shaders/land.vert`, `line.vert`). Of a buffer whose place is said when
//! the set is bound all words are taken to be read that the set has from there on. Other buffers are
//! written once, before anybody knows of them.
//!
//! Not watched: image layouts, memory barriers, query pools, anything on several
//! queues.

use super::super::*;
use alloc::{format, string::String, vec::Vec};
use core::ffi::c_void;
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};

/// A handle of any kind, as a number.
pub type Handle = u64;
/// An object: what it is, and its handle.
pub type Object = (&'static str, Handle);

/// Stands for an object that was destroyed, in what needs it. (Its handle may be
/// given to a new one.)
const GONE: Handle = Handle::MAX;
/// Where a descriptor set needs the pool it is from. Its bindings are numbers.
const POOL: u32 = u32::MAX;

/// What an application may assume about a binary semaphore.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Semaphore {
    /// Unsignalled, with nothing pending on it.
    Free,
    /// Signalled when an acquired image is ready.
    SignalledByAcquire,
    /// Signalled by a submission.
    SignalledBySubmit,
    /// A submission waits for it: free once that submission is known to be
    /// finished.
    AwaitedBySubmit,
    /// A present waits for it. No fence tells when that has happened. What
    /// does is acquiring the same image again: the display is done with it.
    AwaitedByPresent,
}

/// Handles per list of one submission or present, of which the engine uses one, and views per
/// framebuffer: with lines on the ground it has five.
const MAX_LIST: usize = 8;
/// Room reserved per table, so that watching a frame allocates nothing.
const ROOM: usize = 1024;

/// A short list of handles.
#[derive(Clone, Copy, Default)]
struct List {
    items: [Handle; MAX_LIST],
    len: usize,
}

impl List {
    fn new(items: &[Handle]) -> Self {
        let mut list = Self::default();
        list.items[..items.len()].copy_from_slice(items);
        list.len = items.len();
        list
    }
    fn has(&self, handle: Handle) -> bool {
        self.iter().any(|h| h == handle)
    }
    fn iter(&self) -> impl Iterator<Item = Handle> + '_ {
        self.items[..self.len].iter().copied()
    }
}

/// Work handed to a queue and not known to be finished.
#[derive(Clone, Copy)]
struct Submission {
    queue: Handle,
    fence: Handle,
    commands: List,
    waits: List,
    signals: List,
}

/// What a command buffer is good for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Recording {
    Open,
    Closed,
    /// Recorded for one submission, which has happened.
    Spent,
}

/// A part of a pass.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Part {
    /// The same for all passes that are alike, or `None` if nobody has told.
    alike: Option<u64>,
    index: u32,
}

/// See the module documentation.
pub struct Watch {
    semaphores: Vec<(Handle, Semaphore)>,
    /// Fences that are signalled.
    signalled: Vec<Handle>,
    commands: Vec<(Handle, Recording)>,
    /// Command buffers recorded for one submission only.
    one_time: Vec<Handle>,
    /// `(command pool, command buffer)`.
    pools: Vec<(Handle, Handle)>,
    /// `(object, where, needed)`: the first is good for nothing without the last.
    /// Command buffers need what was recorded into them, framebuffers their views,
    /// descriptor sets what they lead to at each binding, views their image, an
    /// image its swapchain or its memory. `where` is 0 if it makes no difference.
    needs: Vec<(Object, u32, Object)>,
    /// What was destroyed, until something new gets its handle.
    gone: Vec<Object>,
    /// `(object, [width, height])`, of everything that has a size.
    sizes: Vec<(Object, [u32; 2])>,
    /// `(object, part)`: a render pass and its first part, a pipeline and the part that it was made
    /// for, a command buffer and the part that it is in.
    parts: Vec<(Object, Part)>,
    /// `(command buffer, part)`: what the program that was bound last was made for.
    bound: Vec<(Handle, Part)>,
    /// Command buffers in which numbers of corners were bound.
    numbered: Vec<Handle>,
    /// `(command buffer, image)`: what is drawn to, or copied to, by commands that no queue has seen yet.
    draws: Vec<(Handle, Handle)>,
    /// The images that were written to by any that one has.
    drawn: Vec<Handle>,
    /// `(command buffer, number, descriptor set)`: those that are bound.
    sets: Vec<(Handle, u32, Handle)>,
    /// `(command buffer, descriptor set, [first, end])`: the words that a draw reads from a buffer that
    /// the set leads to.
    reads: Vec<(Handle, Handle, [usize; 2])>,
    /// `(descriptor set, buffer, count)`: it leads to so many words of the buffer, from a place on that is said when it is
    /// bound.
    parts_of_buffers: Vec<(Handle, Handle, usize)>,
    /// `(command buffer, buffer, [first, end])`: such words that are read.
    placed: Vec<(Handle, Handle, [usize; 2])>,
    /// `(semaphore, swapchain)`: whose image it was last signalled for.
    acquired_from: Vec<(Handle, Handle)>,
    /// In submission order.
    in_flight: Vec<Submission>,
    /// `(swapchain, image)`: acquired and not presented yet.
    taken: Vec<(Handle, u32)>,
    /// `(queue, swapchain, image, semaphore)`: a present waits for the
    /// semaphore, and the image has not been acquired since.
    presented: Vec<(Handle, Handle, u32, Handle)>,
    /// `(queue, device)`.
    queues: Vec<(Handle, Handle)>,
    /// Bit `i`: swapchain image `i` was acquired.
    images_acquired: u32,
    words_written: usize,
    violations: Vec<String>,
}

impl Default for Watch {
    fn default() -> Self {
        Self {
            semaphores: Vec::with_capacity(ROOM),
            signalled: Vec::with_capacity(ROOM),
            commands: Vec::with_capacity(ROOM),
            one_time: Vec::with_capacity(ROOM),
            pools: Vec::with_capacity(ROOM),
            needs: Vec::with_capacity(8 * ROOM),
            gone: Vec::with_capacity(ROOM),
            sizes: Vec::with_capacity(ROOM),
            parts: Vec::with_capacity(ROOM),
            bound: Vec::with_capacity(ROOM),
            numbered: Vec::with_capacity(ROOM),
            draws: Vec::with_capacity(ROOM),
            drawn: Vec::with_capacity(ROOM),
            sets: Vec::with_capacity(ROOM),
            reads: Vec::with_capacity(8 * ROOM),
            parts_of_buffers: Vec::with_capacity(ROOM),
            placed: Vec::with_capacity(ROOM),
            acquired_from: Vec::with_capacity(ROOM),
            in_flight: Vec::with_capacity(ROOM),
            taken: Vec::with_capacity(ROOM),
            presented: Vec::with_capacity(ROOM),
            queues: Vec::with_capacity(ROOM),
            images_acquired: 0,
            words_written: 0,
            violations: Vec::new(),
        }
    }
}

impl Watch {
    /// The rules broken so far, in order, and forgets them.
    pub fn take_violations(&mut self) -> Vec<String> {
        core::mem::take(&mut self.violations)
    }

    /// Which swapchain images were acquired since the last call: bit `i`
    /// stands for image `i`.
    pub fn take_images_acquired(&mut self) -> u32 {
        core::mem::take(&mut self.images_acquired)
    }

    /// How many words the CPU has written since the last call to buffers that shaders read.
    pub fn take_words_written(&mut self) -> usize {
        core::mem::take(&mut self.words_written)
    }

    fn broken(&mut self, rule: String) {
        self.violations.push(rule);
    }

    /// What is known about a semaphore; one never seen is free.
    pub fn semaphore(&self, handle: Handle) -> Semaphore {
        self.semaphores.iter().find(|(h, _)| *h == handle).map_or(Semaphore::Free, |(_, s)| *s)
    }

    fn set(&mut self, handle: Handle, state: Semaphore) {
        match self.semaphores.iter_mut().find(|(h, _)| *h == handle) {
            Some((_, s)) => *s = state,
            None => self.semaphores.push((handle, state)),
        }
    }

    fn is_in_flight(&self, command: Handle) -> bool {
        self.in_flight.iter().any(|s| s.commands.has(command))
    }

    fn fence_in_use(&self, fence: Handle) -> bool {
        self.in_flight.iter().any(|s| s.fence == fence)
    }

    /// A queue was fetched from `device`.
    pub fn queue_of(&mut self, device: Handle, queue: Handle) {
        self.queues.retain(|(q, _)| *q != queue);
        self.queues.push((queue, device));
    }

    /// Before `vkDestroyDevice`. Its handle, and its queues', may be given to
    /// the next device.
    pub fn device_destroyed(&mut self, device: Handle) {
        let queues = &self.queues;
        let mine = |q: Handle| queues.contains(&(q, device));
        if self.in_flight.iter().any(|s| mine(s.queue)) {
            self.violations.push("a device is destroyed while it is working".into());
        }
        self.in_flight.retain(|s| !mine(s.queue));
        self.presented.retain(|(q, ..)| !mine(*q));
        self.queues.retain(|(_, d)| *d != device);
        // (What another device has lost is forgotten as well. Nothing is said without reason
        // for that.)
        self.gone.clear();
    }

    /// Before `vkAcquireNextImageKHR`.
    pub fn acquire(&mut self, semaphore: Handle) {
        let state = self.semaphore(semaphore);
        if state != Semaphore::Free {
            self.broken(format!("vkAcquireNextImageKHR signals a semaphore that is not free: {state:?}"));
        }
    }

    /// An image was acquired.
    pub fn acquired(&mut self, swapchain: Handle, image: u32, semaphore: Handle) {
        self.images_acquired |= 1 << image.min(31);
        self.set(semaphore, Semaphore::SignalledByAcquire);
        self.acquired_from.retain(|(s, _)| *s != semaphore);
        self.acquired_from.push((semaphore, swapchain));
        // The display has given the image back, so the present that showed it
        // is over, and with it the wait for that present's semaphore.
        let mut i = 0;
        while i < self.presented.len() {
            let (_, sc, im, waited) = self.presented[i];
            if (sc, im) == (swapchain, image) {
                self.presented.swap_remove(i);
                self.set(waited, Semaphore::Free);
            } else {
                i += 1;
            }
        }
        if self.taken.contains(&(swapchain, image)) {
            self.broken(format!("image {image} was acquired again before it was presented"));
        } else {
            self.taken.push((swapchain, image));
        }
    }

    /// `vkBeginCommandBuffer`.
    pub fn begin(&mut self, command: Handle) {
        if self.is_in_flight(command) {
            self.broken("vkBeginCommandBuffer records over a command buffer in flight".into());
        }
        if self.commands.contains(&(command, Recording::Open)) {
            self.broken("vkBeginCommandBuffer is called twice without vkEndCommandBuffer".into());
        }
        self.needs.retain(|(user, ..)| *user != ("command buffer", command));
        self.one_time.retain(|c| *c != command);
        self.parts.retain(|(o, _)| *o != ("command buffer", command));
        self.bound.retain(|(c, _)| *c != command);
        self.numbered.retain(|c| *c != command);
        self.draws.retain(|(c, _)| *c != command);
        self.sets.retain(|(c, ..)| *c != command);
        self.reads.retain(|(c, ..)| *c != command);
        self.placed.retain(|(c, ..)| *c != command);
        self.set_recording(command, Recording::Open);
    }

    /// `vkBeginCommandBuffer` with `ONE_TIME_SUBMIT`.
    pub fn begin_once(&mut self, command: Handle) {
        self.begin(command);
        self.one_time.push(command);
    }

    /// `vkEndCommandBuffer`.
    pub fn end(&mut self, command: Handle) {
        if !self.commands.contains(&(command, Recording::Open)) {
            self.broken("vkEndCommandBuffer without vkBeginCommandBuffer".into());
        }
        self.set_recording(command, Recording::Closed);
    }

    /// `command` was allocated from `pool`.
    pub fn allocated(&mut self, pool: Handle, command: Handle) {
        self.pools.retain(|(_, c)| *c != command);
        self.pools.push((pool, command));
    }

    /// `object` was made. Another one may have had its handle before.
    pub fn made(&mut self, object: Object) {
        self.gone.retain(|gone| *gone != object);
    }

    /// `object` is good for nothing without `needed`, which may be gone already.
    fn need(&mut self, object: Object, place: u32, (kind, handle): Object) {
        let is_gone = self.gone.iter().any(|gone| gone.1 == handle && gone.0 == kind);
        let needed = (kind, if is_gone { GONE } else { handle });
        if !self.needs.contains(&(object, place, needed)) {
            self.needs.push((object, place, needed));
        }
    }

    /// Whether a frame in flight uses `object`, itself or through others.
    fn used_in_flight(&self, object: Object) -> bool {
        self.needs.iter().filter(|(.., needed)| *needed == object).any(|&(user, ..)| match user {
            ("command buffer", command) => self.is_in_flight(command),
            _ => self.used_in_flight(user),
        })
    }

    /// What is gone of all that `object` needs, itself or through others.
    fn missing(&self, object: Object) -> Option<&'static str> {
        self.needs.iter().filter(|(user, ..)| *user == object).find_map(|&(.., needed)| match needed {
            (kind, GONE) => Some(kind),
            _ => self.missing(needed),
        })
    }

    /// `object` does not exist any more.
    fn forget(&mut self, object: Object) {
        self.needs.retain(|(user, ..)| *user != object);
        for (.., needed) in self.needs.iter_mut().filter(|(.., needed)| *needed == object) {
            needed.1 = GONE;
        }
        self.sizes.retain(|(o, _)| *o != object);
        self.parts.retain(|(o, _)| *o != object);
        if object.0 == "descriptor set" {
            self.parts_of_buffers.retain(|(set, ..)| *set != object.1);
        }
        if object.0 == "image" {
            self.draws.retain(|(_, image)| *image != object.1);
            self.drawn.retain(|image| *image != object.1);
        }
        // (Nothing happens when a null handle is destroyed.)
        if object.1 != 0 && !self.gone.contains(&object) {
            self.gone.push(object);
        }
    }

    /// `whole` does not exist any more, nor does what belongs to it: the sets of a
    /// pool, the images of a swapchain.
    fn forget_with_its_parts(&mut self, whole: Object) {
        while let Some((part, ..)) = self.needs.iter().copied().find(|(.., needed)| *needed == whole) {
            self.forget(part);
        }
        self.forget(whole);
    }

    /// `framebuffer` was made for `pass`, and may be drawn to by all that are like that one.
    pub fn framebuffer_for(&mut self, framebuffer: Handle, pass: Handle) {
        self.set_part(("framebuffer", framebuffer), self.part_of(("render pass", pass)));
    }

    /// `framebuffer` was made for `view`.
    pub fn framebuffer_of(&mut self, framebuffer: Handle, view: Handle) {
        self.need(("framebuffer", framebuffer), 0, ("image view", view));
    }

    /// `object`, an image or a buffer, got its memory.
    pub fn bound(&mut self, object: Object, memory: Handle) {
        self.need(object, 0, ("piece of memory", memory));
    }

    /// `object` was made as large as `size` says.
    pub fn sized(&mut self, object: Object, size: [u32; 2]) {
        self.made(object);
        self.sizes.retain(|(o, _)| *o != object);
        self.sizes.push((object, size));
    }

    /// `object` was made from `from`, needs it, and has its size.
    pub fn made_from(&mut self, object: Object, from: Object) {
        self.made(object);
        self.need(object, 0, from);
        if let Some(size) = self.size_of(from) {
            self.sized(object, size);
        }
    }

    fn size_of(&self, object: Object) -> Option<[u32; 2]> {
        self.sizes.iter().find(|(o, _)| *o == object).map(|(_, size)| *size)
    }

    /// `what`, which is `size` pixels large, has to fit into `object`. (One whose size
    /// nobody has told is not judged.)
    pub fn fits(&mut self, what: &str, size: [u32; 2], object: Object) {
        if let Some(room) = self.size_of(object).filter(|room| size[0] > room[0] || size[1] > room[1]) {
            self.broken(format!("{what} of {size:?} pixels does not fit into its {} of {room:?}", object.0));
        }
    }

    fn part_of(&self, object: Object) -> Part {
        self.parts.iter().find(|(o, _)| *o == object).map_or(Part { alike: None, index: 0 }, |(_, part)| *part)
    }

    fn set_part(&mut self, object: Object, part: Part) {
        match self.parts.iter_mut().find(|(o, _)| *o == object) {
            Some((_, p)) => *p = part,
            None => self.parts.push((object, part)),
        }
    }

    /// `pass` was made. Another one for which `alike` is the same may stand for it.
    pub fn pass(&mut self, pass: Handle, alike: u64) {
        self.made(("render pass", pass));
        self.set_part(("render pass", pass), Part { alike: Some(alike), index: 0 });
    }

    /// `pipeline` was made for one part of `pass`, which need not be there any more when it draws.
    pub fn program(&mut self, pipeline: Handle, pass: Handle, index: u32) {
        self.made(("pipeline", pipeline));
        self.set_part(("pipeline", pipeline), Part { index, ..self.part_of(("render pass", pass)) });
    }

    /// `vkCmdBeginRenderPass`. (What nobody has told is not judged here either.)
    pub fn enter(&mut self, command: Handle, pass: Handle, framebuffer: Handle) {
        let [here, there] = [("render pass", pass), ("framebuffer", framebuffer)].map(|object| self.part_of(object));
        if framebuffer == 0 {
            self.broken("vkCmdBeginRenderPass without a framebuffer".into());
        } else if here.alike.is_some() && there.alike.is_some() && here.alike != there.alike {
            self.broken("vkCmdBeginRenderPass draws to a framebuffer that was made for a pass unlike this one".into());
        }
        self.uses(command, "render pass", pass);
        self.uses(command, "framebuffer", framebuffer);
        self.set_part(("command buffer", command), here);
    }

    /// The image that `view` is one of.
    fn image_of(&self, view: Handle) -> Option<Handle> {
        self.needs.iter().find(|(user, _, needed)| *user == ("image view", view) && needed.0 == "image").map(|(.., image)| image.1)
    }

    /// These commands write to `image`.
    fn writes_to(&mut self, command: Handle, image: Handle) {
        if !self.draws.contains(&(command, image)) {
            self.draws.push((command, image));
        }
    }

    /// The pass that begins now draws to all images of `framebuffer`.
    pub fn draws_to(&mut self, command: Handle, framebuffer: Handle) {
        for k in 0..self.needs.len() {
            let (user, _, (kind, view)) = self.needs[k];
            if user == ("framebuffer", framebuffer) && kind == "image view" {
                if let Some(image) = self.image_of(view) {
                    self.writes_to(command, image);
                }
            }
        }
    }

    /// The programs from here on sample the images that `set` leads to. (An image without a sampler is one of the pass
    /// itself, which draws to it first.)
    fn samples(&mut self, command: Handle, set: Handle) {
        let of_set = |(user, place, needed): &(Object, u32, Object)| (*user == ("descriptor set", set)).then_some((*place, *needed));
        let empty = |image: Handle| !self.drawn.contains(&image) && !self.draws.contains(&(command, image));
        let of_kind = |kind| self.needs.iter().filter_map(of_set).filter(move |(_, needed): &(u32, Object)| needed.0 == kind);
        let sampled = |place: u32| of_kind("sampler").any(|(at, _)| at == place);
        if of_kind("image view").any(|(place, (_, view))| sampled(place) && self.image_of(view).is_some_and(empty)) {
            self.broken("vkCmdBindDescriptorSets leads to an image that programs sample and nobody has written to".into());
        }
    }

    /// `vkCmdNextSubpass`.
    pub fn next_part(&mut self, command: Handle) {
        let Part { alike, index } = self.part_of(("command buffer", command));
        self.set_part(("command buffer", command), Part { alike, index: index + 1 });
    }

    /// `vkCmdBindPipeline`.
    pub fn draw_with(&mut self, command: Handle, pipeline: Handle) {
        self.uses(command, "pipeline", pipeline);
        self.bound.retain(|(c, _)| *c != command);
        self.bound.push((command, self.part_of(("pipeline", pipeline))));
    }

    /// `vkCmdBindIndexBuffer`.
    pub fn number_by(&mut self, command: Handle, buffer: Handle) {
        self.uses(command, "buffer", buffer);
        self.numbered.retain(|c| *c != command);
        self.numbered.push(command);
    }

    /// `vkCmdDrawIndexed`.
    pub fn draw_numbered(&mut self, command: Handle) {
        if !self.numbered.contains(&command) {
            self.broken("vkCmdDrawIndexed without numbers of corners".into());
        }
        self.draw_by("vkCmdDrawIndexed", command);
    }

    /// `vkCmdDraw`.
    pub fn draw(&mut self, command: Handle) {
        self.draw_by("vkCmdDraw", command);
    }

    /// (A program or a pass of which nobody has told what it is like is not judged.)
    fn draw_by(&mut self, name: &str, command: Handle) {
        let here = self.part_of(("command buffer", command));
        let Some((_, bound)) = self.bound.iter().find(|(c, _)| *c == command) else {
            return self.broken(format!("{name} without a program"));
        };
        if here.alike.is_none() || bound.alike.is_none() || here == *bound {
            return;
        }
        let what = if here.alike != bound.alike {
            "in a pass unlike the one".into()
        } else {
            format!("in part {} and not in part {}", here.index, bound.index)
        };
        self.broken(format!("{name} draws {what} that its program was made for"));
    }

    /// `vkCmdBindDescriptorSets`: `set` is the one with this number from now on.
    pub fn bind_set(&mut self, command: Handle, number: u32, set: Handle) {
        self.uses(command, "descriptor set", set);
        self.samples(command, set);
        self.sets.retain(|(c, n, _)| (*c, *n) != (command, number));
        self.sets.push((command, number, set));
    }

    /// Before `vkUpdateDescriptorSets`: from now on `set` leads to so many words of `buffer`, from the place on that is said when it
    /// is bound.
    pub fn describe_a_part(&mut self, set: Handle, binding: u32, buffer: Handle, words: usize) {
        self.describe(set, binding, "buffer", buffer);
        self.parts_of_buffers.retain(|(of, ..)| *of != set);
        self.parts_of_buffers.push((set, buffer, words));
    }

    /// `vkCmdBindDescriptorSets`, too: behind so many bytes is what `set` leads to a part of.
    pub fn bind_part(&mut self, command: Handle, set: Handle, bytes: u32) {
        let first = bytes as usize / 4;
        for (_, buffer, words) in self.parts_of_buffers.iter().filter(|(of, ..)| *of == set) {
            self.placed.push((command, *buffer, [first, first + words]));
        }
    }

    /// `vkCmdDraw`, too: so many vertices behind `first` others read words of the sets that are bound (see the
    /// module's documentation).
    pub fn draw_reads(&mut self, command: Handle, first: u32, vertices: u32) {
        let words = [first as usize / 3, (first as usize + vertices as usize) / 3 + 1];
        for (_, _, set) in self.sets.iter().filter(|(c, ..)| *c == command) {
            self.reads.push((command, *set, words));
        }
    }

    /// Before the CPU writes so many words to `buffer`, behind `from` others.
    pub fn written(&mut self, buffer: Handle, from: usize, count: usize) {
        let leads_there = |set: Handle| {
            let needed = |(user, _, needed): &(Object, u32, Object)| *user == ("descriptor set", set) && *needed == ("buffer", buffer);
            self.needs.iter().any(needed) && !self.parts_of_buffers.iter().any(|(of, there, _)| (*of, *there) == (set, buffer))
        };
        self.words_written += count;
        let among = |[first, end]: [usize; 2]| from.max(first) < (from + count).min(end);
        let mut read = self.reads.iter().filter(|(.., words)| among(*words));
        let mut placed = self.placed.iter().filter(|(_, there, words)| *there == buffer && among(*words));
        if read.any(|(command, set, _)| self.is_in_flight(*command) && leads_there(*set))
            || placed.any(|(command, ..)| self.is_in_flight(*command))
        {
            self.broken("words of a buffer are written while a frame in flight reads them".into());
        }
    }

    fn set_recording(&mut self, command: Handle, state: Recording) {
        match self.commands.iter_mut().find(|(c, _)| *c == command) {
            Some((_, s)) => *s = state,
            None => self.commands.push((command, state)),
        }
    }

    /// A command recorded into `command` refers to an object.
    pub fn uses(&mut self, command: Handle, kind: &'static str, object: Handle) {
        self.need(("command buffer", command), 0, (kind, object));
    }

    /// `set` was allocated from the descriptor pool `pool`.
    pub fn set_of(&mut self, pool: Handle, set: Handle) {
        self.made(("descriptor set", set));
        self.need(("descriptor set", set), POOL, ("descriptor pool", pool));
    }

    /// Before `vkUpdateDescriptorSets`: from now on `set` leads to `object`.
    pub fn describe(&mut self, set: Handle, binding: u32, kind: &'static str, object: Handle) {
        let set = ("descriptor set", set);
        if self.used_in_flight(set) {
            self.broken("a descriptor set is written while a frame in flight uses it".into());
        }
        // Commands that were recorded with the set as it was are good for nothing now.
        let in_flight = &self.in_flight;
        for ((_, command), _, needed) in self.needs.iter_mut().filter(|(.., needed)| *needed == set) {
            if !in_flight.iter().any(|s| s.commands.has(*command)) {
                needed.1 = GONE;
            }
        }
        self.needs.retain(|(user, place, _)| (*user, *place) != (set, binding));
        self.need(set, binding, (kind, object));
    }

    /// After [`describe`](Self::describe): what `set` leads to at `binding` is read with `sampler`.
    pub fn read_with(&mut self, set: Handle, binding: u32, sampler: Handle) {
        self.need(("descriptor set", set), binding, ("sampler", sampler));
    }

    /// `vkCmdCopyBufferToImage`, for each region of it: it ends at `end` in mip `mip` of `image`,
    /// which is half as wide and high as the one before it.
    pub fn copy_to(&mut self, image: Handle, mip: u32, end: [u32; 2]) {
        let Some(size) = self.size_of(("image", image)) else { return };
        let room = size.map(|n| n.checked_shr(mip).unwrap_or(0).max(1));
        if end[0] > room[0] || end[1] > room[1] {
            self.broken(format!("vkCmdCopyBufferToImage writes up to {end:?} in mip {mip} of an image, which has {room:?} pixels"));
        }
    }

    /// Before `vkQueueSubmit`, for each batch. `fence` is 0 without one.
    pub fn submit(&mut self, commands: &[Handle], waits: &[Handle], signals: &[Handle], fence: Handle) {
        for &c in commands {
            if self.is_in_flight(c) {
                self.broken("vkQueueSubmit is given a command buffer that is in flight".into());
            }
            if !self.commands.contains(&(c, Recording::Closed)) {
                self.broken("vkQueueSubmit is given a command buffer that is not recorded".into());
            } else if let Some(kind) = self.missing(("command buffer", c)) {
                self.broken(format!("vkQueueSubmit is given commands that need something that is gone or was changed: {kind}"));
            }
        }
        for &s in waits {
            let state = self.semaphore(s);
            if !matches!(state, Semaphore::SignalledByAcquire | Semaphore::SignalledBySubmit) {
                self.broken(format!("vkQueueSubmit waits for a semaphore that nothing signals: {state:?}"));
            }
        }
        for &s in signals {
            let state = self.semaphore(s);
            if state != Semaphore::Free {
                self.broken(format!("vkQueueSubmit signals a semaphore that is not free: {state:?}"));
            }
        }
        if fence != 0 && self.fence_in_use(fence) {
            self.broken("vkQueueSubmit is given a fence that is in use".into());
        }
        if fence != 0 && self.signalled.contains(&fence) {
            self.broken("vkQueueSubmit is given a fence that was not reset".into());
        }
    }

    /// A batch was accepted by the queue.
    pub fn submitted(&mut self, queue: Handle, commands: &[Handle], waits: &[Handle], signals: &[Handle], fence: Handle) {
        for &s in waits {
            self.set(s, Semaphore::AwaitedBySubmit);
        }
        for &s in signals {
            self.set(s, Semaphore::SignalledBySubmit);
        }
        for &c in commands {
            if self.one_time.contains(&c) {
                self.set_recording(c, Recording::Spent);
            }
            for k in 0..self.draws.len() {
                let (command, image) = self.draws[k];
                if command == c && !self.drawn.contains(&image) {
                    self.drawn.push(image);
                }
            }
        }
        self.in_flight.push(Submission {
            queue,
            fence,
            commands: List::new(commands),
            waits: List::new(waits),
            signals: List::new(signals),
        });
    }

    /// Before `vkWaitForFences`.
    pub fn wait(&mut self, fence: Handle) {
        if !self.signalled.contains(&fence) && !self.fence_in_use(fence) {
            self.broken("vkWaitForFences waits for a fence that nothing signals".into());
        }
    }

    /// A wait for `fence` succeeded. A fence covers everything submitted to
    /// its queue before it as well.
    pub fn passed(&mut self, fence: Handle) {
        if let Some(last) = self.in_flight.iter().rposition(|s| s.fence == fence) {
            let queue = self.in_flight[last].queue;
            self.finish(|i, s| i <= last && s.queue == queue);
        }
    }

    /// `vkDeviceWaitIdle` succeeded, or the device was found to be lost: a lost
    /// device works on nothing any more.
    ///
    /// Vulkan 1.1 has no way to learn that a present's semaphore wait is over
    /// other than acquiring the image again. Waiting for the device is what
    /// applications rely on when they replace a swapchain, and what the
    /// validation layers accept; so it counts here too.
    pub fn idle(&mut self, device: Handle) {
        // One queue per device is all this engine has; `queue_of` keeps the last.
        let queue_of_device = self.queues.iter().rfind(|(_, d)| *d == device).map(|(q, _)| *q);
        self.finish(|_, s| Some(s.queue) == queue_of_device);
        let mut i = 0;
        while i < self.presented.len() {
            let (queue, _, _, waited) = self.presented[i];
            if Some(queue) == queue_of_device {
                self.presented.swap_remove(i);
                self.set(waited, Semaphore::Free);
            } else {
                i += 1;
            }
        }
    }

    fn finish(&mut self, done: impl Fn(usize, &Submission) -> bool) {
        let (mut index, mut kept) = (0, 0);
        while index < self.in_flight.len() {
            let s = self.in_flight[index];
            if done(index, &s) {
                for w in s.waits.iter() {
                    self.set(w, Semaphore::Free);
                }
                if s.fence != 0 {
                    self.signalled.push(s.fence);
                }
            } else {
                self.in_flight[kept] = s;
                kept += 1;
            }
            index += 1;
        }
        self.in_flight.truncate(kept);
    }

    /// `vkResetFences`.
    pub fn reset(&mut self, fence: Handle) {
        if self.fence_in_use(fence) {
            self.broken("vkResetFences resets a fence that is in use".into());
        }
        self.signalled.retain(|f| *f != fence);
    }

    /// Before `vkQueuePresentKHR`.
    pub fn present(&mut self, swapchain: Handle, image: u32, waits: &[Handle]) {
        if !self.taken.contains(&(swapchain, image)) {
            self.broken(format!("vkQueuePresentKHR presents image {image}, which was not acquired"));
        }
        for &s in waits {
            let state = self.semaphore(s);
            if state != Semaphore::SignalledBySubmit {
                self.broken(format!("vkQueuePresentKHR waits for a semaphore that no submission signals: {state:?}"));
            }
        }
    }

    /// The present was queued (also when the surface turned out to be out of
    /// date: its semaphore waits still happen).
    pub fn presented(&mut self, queue: Handle, swapchain: Handle, image: u32, waits: &[Handle]) {
        self.taken.retain(|t| *t != (swapchain, image));
        for &s in waits {
            self.set(s, Semaphore::AwaitedByPresent);
            self.presented.push((queue, swapchain, image, s));
        }
    }

    /// Before an object that commands can refer to is destroyed.
    pub fn destroy(&mut self, kind: &'static str, object: Handle) {
        if object != 0 && self.used_in_flight((kind, object)) {
            self.broken(format!("a {kind} is destroyed while a frame in flight uses it"));
        }
        self.forget((kind, object));
    }

    /// Before `vkDestroyImageView`.
    pub fn destroy_view(&mut self, view: Handle) {
        let view = ("image view", view);
        for (through, does) in [("framebuffer", "draws to"), ("descriptor set", "reads")] {
            let mut users = self.needs.iter().filter(|(user, _, needed)| *needed == view && user.0 == through);
            if users.any(|(user, ..)| self.used_in_flight(*user)) {
                self.broken(format!("an image view is destroyed while a frame in flight {does} it"));
            }
        }
        self.forget(view);
    }

    /// Before `vkDestroyDescriptorPool`, which destroys the sets as well.
    pub fn destroy_descriptor_pool(&mut self, pool: Handle) {
        let pool = ("descriptor pool", pool);
        if self.used_in_flight(pool) {
            self.broken("a descriptor pool is destroyed while a frame in flight uses a set of it".into());
        }
        self.forget_with_its_parts(pool);
    }

    /// Before `vkDestroyCommandPool`.
    pub fn destroy_pool(&mut self, pool: Handle) {
        if self.pools.iter().any(|&(p, c)| p == pool && self.is_in_flight(c)) {
            self.broken("a command pool is destroyed while its commands are in flight".into());
        }
        let gone: Vec<Handle> = self.pools.iter().filter(|(p, _)| *p == pool).map(|(_, c)| *c).collect();
        self.pools.retain(|(p, _)| *p != pool);
        self.commands.retain(|(c, _)| !gone.contains(c));
        self.needs.retain(|((kind, user), ..)| *kind != "command buffer" || !gone.contains(user));
        self.sets.retain(|(c, ..)| !gone.contains(c));
        self.reads.retain(|(c, ..)| !gone.contains(c));
        self.placed.retain(|(c, ..)| !gone.contains(c));
    }

    /// Before `vkDestroySemaphore`.
    pub fn destroy_semaphore(&mut self, semaphore: Handle) {
        let state = self.semaphore(semaphore);
        let signal_pending = self.in_flight.iter().any(|s| s.signals.has(semaphore));
        if signal_pending || matches!(state, Semaphore::AwaitedBySubmit | Semaphore::AwaitedByPresent) {
            self.broken(format!("a semaphore is destroyed while in use: {state:?}"));
        }
        self.semaphores.retain(|(h, _)| *h != semaphore);
        self.presented.retain(|(.., s)| *s != semaphore);
    }

    /// Before `vkDestroyFence`.
    pub fn destroy_fence(&mut self, fence: Handle) {
        if fence != 0 && self.fence_in_use(fence) {
            self.broken("a fence is destroyed while in use".into());
        }
        self.signalled.retain(|f| *f != fence);
    }

    /// Before `vkDestroySwapchainKHR`.
    pub fn destroy_swapchain(&mut self, swapchain: Handle) {
        let drawn_to = |s: &Submission| s.waits.iter().any(|w| self.acquired_from.contains(&(w, swapchain)));
        if self.in_flight.iter().any(drawn_to) || self.used_in_flight(("swapchain", swapchain)) {
            self.broken("a swapchain is destroyed while a frame in flight draws to it".into());
        }
        if self.presented.iter().any(|(_, sc, ..)| *sc == swapchain) {
            self.broken("a swapchain is destroyed while an image of it may still be on its way to the display".into());
        }
        self.taken.retain(|(sc, _)| *sc != swapchain);
        self.presented.retain(|(_, sc, ..)| *sc != swapchain);
        self.acquired_from.retain(|(_, sc)| *sc != swapchain);
        self.forget_with_its_parts(("swapchain", swapchain));
    }
}

// ---------------------------------------------------------------------------
// Between the engine and the driver
// ---------------------------------------------------------------------------

static DEVICE: OnceLock<DeviceFns> = OnceLock::new();
static SWAPCHAIN: OnceLock<SwapchainFns> = OnceLock::new();
static LAYERS: OnceLock<LayerFns> = OnceLock::new();
static SAMPLERS: OnceLock<SamplerFns> = OnceLock::new();
static WATCH: LazyLock<Mutex<Watch>> = LazyLock::new(Default::default);

fn watch() -> MutexGuard<'static, Watch> {
    WATCH.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Writes down that a rule was broken, for whoever else watches over some.
pub(super) fn broken(rule: String) {
    watch().broken(rule);
}

/// The rules broken since the last call, by any engine in the process.
pub fn take_violations() -> Vec<String> {
    watch().take_violations()
}

/// See [`Watch::device_destroyed`].
pub fn device_destroyed(device: VkDevice) {
    watch().device_destroyed(device.0 as Handle);
}

/// See [`Watch::written`].
pub fn written(buffer: VkBuffer, from: usize, count: usize) {
    watch().written(buffer.0, from, count);
}

/// See [`Watch::take_images_acquired`].
pub fn take_images_acquired() -> u32 {
    watch().take_images_acquired()
}

/// See [`Watch::take_words_written`].
pub fn take_words_written() -> usize {
    watch().take_words_written()
}

/// The display played by [`hold_shown_images`].
struct Display {
    on: bool,
    /// `(queue, swapchain, image)` on show: presented by the engine, not yet
    /// passed on to the driver.
    shown: Option<(Handle, Handle, u32)>,
}

static DISPLAY: Mutex<Display> = Mutex::new(Display { on: false, shown: None });

fn display() -> MutexGuard<'static, Display> {
    DISPLAY.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Until the returned value is dropped, a presented image stays with the
/// display until the next one replaces it, as on a real screen. (It is passed
/// on to the driver one present late, so the driver cannot hand it out again.)
/// Create engines after this and drop them before.
pub fn hold_shown_images() -> ShownImagesHeld {
    display().on = true;
    ShownImagesHeld(())
}

/// See [`hold_shown_images`].
pub struct ShownImagesHeld(());

impl Drop for ShownImagesHeld {
    fn drop(&mut self) {
        let mut d = display();
        d.on = false;
        // The device that owned it is gone.
        d.shown = None;
    }
}

/// Passes the image on show on to the driver.
///
/// # Safety
/// The queue and the swapchain it was presented with are live.
unsafe fn show_next(shown: Option<(Handle, Handle, u32)>) -> VkResult {
    let Some((queue, swapchain, image)) = shown else { return VK_SUCCESS };
    let swapchain = VkSwapchainKHR(swapchain);
    let info = VkPresentInfoKHR { swapchainCount: 1, pSwapchains: &swapchain, pImageIndices: &image, ..VkPresentInfoKHR::new() };
    // SAFETY: per the contract above; the image was acquired and rendered, and
    // its semaphore wait has been submitted (`queue_present`).
    unsafe { (next_swapchain().vkQueuePresentKHR)(VkQueue(queue as *mut c_void), &info) }
}

fn next() -> &'static DeviceFns {
    DEVICE.get().expect("a watched command was called, so `device` was too")
}

fn next_swapchain() -> &'static SwapchainFns {
    SWAPCHAIN.get().expect("a watched command was called, so `swapchain` was too")
}

fn next_layers() -> &'static LayerFns {
    LAYERS.get().expect("a watched command was called, so `layers` was too")
}

fn next_samplers() -> &'static SamplerFns {
    SAMPLERS.get().expect("a watched command was called, so `samplers` was too")
}

/// A device's command table with the watched commands put in front.
///
/// Like the call counters, this supports one Vulkan driver per process: the
/// commands of the first table are the ones called.
///
/// # Safety
/// `table` holds the driver's commands.
#[must_use]
pub unsafe fn device(table: DeviceFns) -> DeviceFns {
    drop(watch());
    DEVICE.get_or_init(|| table);
    DeviceFns {
        vkGetDeviceQueue: get_device_queue,
        vkDeviceWaitIdle: device_wait_idle,
        vkBeginCommandBuffer: begin_command_buffer,
        vkEndCommandBuffer: end_command_buffer,
        vkCmdBeginRenderPass: cmd_begin_render_pass,
        vkCmdBindPipeline: cmd_bind_pipeline,
        vkCmdDraw: cmd_draw,
        vkCmdCopyImageToBuffer: cmd_copy_image_to_buffer,
        vkQueueSubmit: queue_submit,
        vkWaitForFences: wait_for_fences,
        vkResetFences: reset_fences,
        vkDestroyFence: destroy_fence,
        vkDestroySemaphore: destroy_semaphore,
        vkDestroyPipeline: destroy_pipeline,
        vkDestroyFramebuffer: destroy_framebuffer,
        vkDestroyRenderPass: destroy_render_pass,
        vkDestroyBuffer: destroy_buffer,
        vkDestroyImage: destroy_image,
        vkDestroyImageView: destroy_image_view,
        vkDestroyCommandPool: destroy_command_pool,
        vkAllocateCommandBuffers: allocate_command_buffers,
        vkCreateFramebuffer: create_framebuffer,
        vkCreateImage: create_image,
        vkCreateImageView: create_image_view,
        vkCreateBuffer: create_buffer,
        vkCreateRenderPass: create_render_pass,
        vkCreateGraphicsPipelines: create_graphics_pipelines,
        vkAllocateMemory: allocate_memory,
        vkBindImageMemory: bind_image_memory,
        vkBindBufferMemory: bind_buffer_memory,
        vkFreeMemory: free_memory,
        ..table
    }
}

/// The same for the swapchain commands.
///
/// # Safety
/// `table` holds the driver's commands.
#[must_use]
pub unsafe fn swapchain(table: SwapchainFns) -> SwapchainFns {
    drop(watch());
    SWAPCHAIN.get_or_init(|| table);
    SwapchainFns {
        vkAcquireNextImageKHR: acquire_next_image,
        vkQueuePresentKHR: queue_present,
        vkCreateSwapchainKHR: create_swapchain,
        vkGetSwapchainImagesKHR: get_swapchain_images,
        vkDestroySwapchainKHR: destroy_swapchain,
    }
}

/// The same for the commands of the map's layers.
///
/// # Safety
/// `table` holds the driver's commands.
#[must_use]
pub unsafe fn layers(table: LayerFns) -> LayerFns {
    drop(watch());
    LAYERS.get_or_init(|| table);
    LayerFns {
        vkCreateDescriptorPool: create_descriptor_pool,
        vkAllocateDescriptorSets: allocate_descriptor_sets,
        vkUpdateDescriptorSets: update_descriptor_sets,
        vkCmdBindDescriptorSets: cmd_bind_descriptor_sets,
        vkCmdNextSubpass: cmd_next_subpass,
        vkCmdBindIndexBuffer: cmd_bind_index_buffer,
        vkCmdDrawIndexed: cmd_draw_indexed,
        vkDestroyDescriptorPool: destroy_descriptor_pool,
        ..table
    }
}

/// The same for the commands of images that are read with a sampler.
///
/// # Safety
/// `table` holds the driver's commands.
#[must_use]
pub unsafe fn samplers(table: SamplerFns) -> SamplerFns {
    drop(watch());
    SAMPLERS.get_or_init(|| table);
    SamplerFns { vkCreateSampler: create_sampler, vkDestroySampler: destroy_sampler, vkCmdCopyBufferToImage: cmd_copy_buffer_to_image }
}

/// `count` handles behind `items`, as numbers.
///
/// # Safety
/// `items` points to `count` readable values, or `count` is 0.
unsafe fn list<T: Copy>(items: *const T, count: u32, number: impl Fn(T) -> Handle) -> List {
    assert!(count as usize <= MAX_LIST, "atlas_vk::trace::order watches at most {MAX_LIST} handles per list");
    let mut out = List::default();
    for (i, slot) in out.items.iter_mut().enumerate().take(count as usize) {
        // SAFETY: `i < count`, per the contract above.
        *slot = number(unsafe { *items.add(i) });
    }
    out.len = count as usize;
    out
}

fn command(c: VkCommandBuffer) -> Handle {
    c.0 as Handle
}

/// Where something ends that begins at `offset`. (Before the beginning there is nothing.)
fn far_end(offset: i32, length: u32) -> u32 {
    u32::try_from(offset).unwrap_or(u32::MAX).saturating_add(length)
}

// Every function below stands for the Vulkan command it is named after. Its
// caller upholds that command's contract; the function reads what the command
// itself may read, tells the watch, and passes the arguments on unchanged.

unsafe extern "system" fn get_device_queue(device: VkDevice, family: u32, index: u32, queue: *mut VkQueue) {
    // SAFETY: see above; the driver has written `*queue` when it returns.
    unsafe {
        (next().vkGetDeviceQueue)(device, family, index, queue);
        watch().queue_of(device.0 as Handle, (*queue).0 as Handle);
    }
}

unsafe extern "system" fn device_wait_idle(device: VkDevice) -> VkResult {
    // The engine waits before it replaces or destroys a swapchain, so the
    // image on show still has one here.
    let shown = display().shown.take();
    // SAFETY: see above.
    let result = unsafe {
        show_next(shown);
        (next().vkDeviceWaitIdle)(device)
    };
    if matches!(result, VK_SUCCESS | VK_ERROR_DEVICE_LOST) {
        watch().idle(device.0 as Handle);
    }
    result
}

unsafe extern "system" fn allocate_command_buffers(
    device: VkDevice,
    info: *const VkCommandBufferAllocateInfo,
    out: *mut VkCommandBuffer,
) -> VkResult {
    // SAFETY: see above; `info` is readable, and the driver has written as many
    // handles as it asks for when it reports success.
    unsafe {
        let result = (next().vkAllocateCommandBuffers)(device, info, out);
        if result == VK_SUCCESS {
            for i in 0..(*info).commandBufferCount as usize {
                watch().allocated((*info).commandPool.0, command(*out.add(i)));
            }
        }
        result
    }
}

unsafe extern "system" fn create_framebuffer(
    device: VkDevice,
    info: *const VkFramebufferCreateInfo,
    alloc: *const c_void,
    out: *mut VkFramebuffer,
) -> VkResult {
    // SAFETY: see above; `info` is readable with as many views as it states,
    // and the driver has written `*out` when it reports success.
    unsafe {
        let result = (next().vkCreateFramebuffer)(device, info, alloc, out);
        if result == VK_SUCCESS {
            let views = list((*info).pAttachments, (*info).attachmentCount, |v| v.0);
            let size = [(*info).width, (*info).height];
            let mut w = watch();
            w.sized(("framebuffer", (*out).0), size);
            w.framebuffer_for((*out).0, (*info).renderPass.0);
            for view in views.iter() {
                w.framebuffer_of((*out).0, view);
                w.fits("a framebuffer", size, ("image view", view));
            }
        }
        result
    }
}

unsafe extern "system" fn create_image(
    device: VkDevice,
    info: *const VkImageCreateInfo,
    alloc: *const c_void,
    out: *mut VkImage,
) -> VkResult {
    // SAFETY: see above; `info` is readable, and the driver has written `*out`
    // when it reports success.
    unsafe {
        let result = (next().vkCreateImage)(device, info, alloc, out);
        if result == VK_SUCCESS {
            let extent = (*info).extent;
            watch().sized(("image", (*out).0), [extent.width, extent.height]);
        }
        result
    }
}

macro_rules! makers {
    ($( $name:ident: $next:ident, $command:ident($info:ty) -> $handle:ty, $kind:literal; )*) => {$(
        unsafe extern "system" fn $name(device: VkDevice, info: *const $info, alloc: *const c_void, out: *mut $handle) -> VkResult {
            // SAFETY: as in `create_image`.
            unsafe {
                let result = ($next().$command)(device, info, alloc, out);
                if result == VK_SUCCESS {
                    watch().made(($kind, (*out).0));
                }
                result
            }
        }
    )*};
}

makers! {
    create_buffer: next, vkCreateBuffer(VkBufferCreateInfo) -> VkBuffer, "buffer";
    create_descriptor_pool: next_layers, vkCreateDescriptorPool(VkDescriptorPoolCreateInfo) -> VkDescriptorPool, "descriptor pool";
    allocate_memory: next, vkAllocateMemory(VkMemoryAllocateInfo) -> VkDeviceMemory, "piece of memory";
    create_sampler: next_samplers, vkCreateSampler(VkSamplerCreateInfo) -> VkSampler, "sampler";
}

/// All that has to be the same of two passes for a program made for the one to be used in the other
/// ("Render Pass Compatibility" in the Vulkan specification), in one number. That is everything but
/// what becomes of an image before and afterwards, how it lies in memory, and which of several images
/// of one format and with as many samples a part uses. If there is one part only it does not matter
/// where its samples are put together, either.
///
/// # Safety
/// `info` is what `vkCreateRenderPass` may read.
unsafe fn alike(info: &VkRenderPassCreateInfo) -> u64 {
    // (As many values as a count says are behind a pointer, and nobody looks behind it if that is 0.)
    unsafe fn all<'a, T>(from: *const T, count: u32) -> &'a [T] {
        // SAFETY: per the contract of `alike`.
        if count == 0 { &[] } else { unsafe { core::slice::from_raw_parts(from, count as usize) } }
    }
    // FNV-1a, over numbers.
    let mut sum = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |number: u32| sum = (sum ^ u64::from(number)).wrapping_mul(0x100_0000_01b3);
    // SAFETY: per the contract above. A null pointer to images stands for none.
    unsafe {
        let images = all(info.pAttachments, info.attachmentCount);
        for image in images {
            [image.flags, image.format, image.samples].into_iter().for_each(&mut add);
        }
        for part in all(info.pSubpasses, info.subpassCount) {
            let puts_together = info.subpassCount > 1 && !part.pResolveAttachments.is_null();
            for (from, count) in [
                (part.pInputAttachments, part.inputAttachmentCount),
                (part.pColorAttachments, part.colorAttachmentCount),
                (part.pResolveAttachments, if puts_together { part.colorAttachmentCount } else { 0 }),
                (part.pDepthStencilAttachment, u32::from(!part.pDepthStencilAttachment.is_null())),
            ] {
                // (One that says "none" is one that is not there, if no other one comes behind it.)
                let from = all(from, count);
                let count = from.iter().rposition(|image| image.attachment != VK_ATTACHMENT_UNUSED).map_or(0, |last| last + 1);
                add(count as u32);
                for image in &from[..count] {
                    let (format, samples) = images.get(image.attachment as usize).map_or((0, 0), |image| (image.format, image.samples));
                    [format, samples].into_iter().for_each(&mut add);
                }
            }
            [part.flags, part.preserveAttachmentCount].into_iter().for_each(&mut add);
            all(part.pPreserveAttachments, part.preserveAttachmentCount).iter().for_each(|image| add(*image));
        }
        for d in all(info.pDependencies, info.dependencyCount) {
            let stages = [d.srcStageMask, d.dstStageMask, d.srcAccessMask, d.dstAccessMask];
            [d.srcSubpass, d.dstSubpass, d.dependencyFlags].into_iter().chain(stages).for_each(&mut add);
        }
    }
    sum
}

unsafe extern "system" fn create_render_pass(
    device: VkDevice,
    info: *const VkRenderPassCreateInfo,
    alloc: *const c_void,
    out: *mut VkRenderPass,
) -> VkResult {
    // SAFETY: as in `create_image`.
    unsafe {
        let result = (next().vkCreateRenderPass)(device, info, alloc, out);
        if result == VK_SUCCESS {
            watch().pass((*out).0, alike(&*info));
        }
        result
    }
}

unsafe extern "system" fn create_graphics_pipelines(
    device: VkDevice,
    cache: VkPipelineCache,
    count: u32,
    infos: *const VkGraphicsPipelineCreateInfo,
    alloc: *const c_void,
    out: *mut VkPipeline,
) -> VkResult {
    // SAFETY: see above; `infos` points to `count` readable values, and the driver has written as many
    // handles when it reports success.
    unsafe {
        let result = (next().vkCreateGraphicsPipelines)(device, cache, count, infos, alloc, out);
        if result == VK_SUCCESS {
            for i in 0..count as usize {
                let info = &*infos.add(i);
                watch().program((*out.add(i)).0, info.renderPass.0, info.subpass);
            }
        }
        result
    }
}

unsafe extern "system" fn bind_image_memory(device: VkDevice, image: VkImage, memory: VkDeviceMemory, offset: VkDeviceSize) -> VkResult {
    // SAFETY: see above.
    let result = unsafe { (next().vkBindImageMemory)(device, image, memory, offset) };
    if result == VK_SUCCESS {
        watch().bound(("image", image.0), memory.0);
    }
    result
}

unsafe extern "system" fn bind_buffer_memory(device: VkDevice, buffer: VkBuffer, memory: VkDeviceMemory, offset: VkDeviceSize) -> VkResult {
    // SAFETY: see above.
    let result = unsafe { (next().vkBindBufferMemory)(device, buffer, memory, offset) };
    if result == VK_SUCCESS {
        watch().bound(("buffer", buffer.0), memory.0);
    }
    result
}

unsafe extern "system" fn create_image_view(
    device: VkDevice,
    info: *const VkImageViewCreateInfo,
    alloc: *const c_void,
    out: *mut VkImageView,
) -> VkResult {
    // SAFETY: as in `create_image`.
    unsafe {
        let result = (next().vkCreateImageView)(device, info, alloc, out);
        if result == VK_SUCCESS {
            watch().made_from(("image view", (*out).0), ("image", (*info).image.0));
        }
        result
    }
}

unsafe extern "system" fn destroy_image_view(device: VkDevice, view: VkImageView, alloc: *const c_void) {
    watch().destroy_view(view.0);
    // SAFETY: see above.
    unsafe { (next().vkDestroyImageView)(device, view, alloc) }
}

unsafe extern "system" fn destroy_command_pool(device: VkDevice, pool: VkCommandPool, alloc: *const c_void) {
    watch().destroy_pool(pool.0);
    // SAFETY: see above.
    unsafe { (next().vkDestroyCommandPool)(device, pool, alloc) }
}

unsafe extern "system" fn begin_command_buffer(cmd: VkCommandBuffer, info: *const VkCommandBufferBeginInfo) -> VkResult {
    // SAFETY: see above; `info` is readable.
    unsafe {
        if (*info).flags & VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT != 0 {
            watch().begin_once(command(cmd));
        } else {
            watch().begin(command(cmd));
        }
        (next().vkBeginCommandBuffer)(cmd, info)
    }
}

unsafe extern "system" fn end_command_buffer(cmd: VkCommandBuffer) -> VkResult {
    // SAFETY: see above.
    let result = unsafe { (next().vkEndCommandBuffer)(cmd) };
    if result == VK_SUCCESS {
        watch().end(command(cmd));
    }
    result
}

unsafe extern "system" fn cmd_begin_render_pass(cmd: VkCommandBuffer, info: *const VkRenderPassBeginInfo, contents: u32) {
    // SAFETY: see above; `info` is readable.
    unsafe {
        let (pass, framebuffer, area) = ((*info).renderPass, (*info).framebuffer, (*info).renderArea);
        let mut w = watch();
        let end = [far_end(area.offset.x, area.extent.width), far_end(area.offset.y, area.extent.height)];
        w.fits("a render area", end, ("framebuffer", framebuffer.0));
        w.enter(command(cmd), pass.0, framebuffer.0);
        w.draws_to(command(cmd), framebuffer.0);
        drop(w);
        (next().vkCmdBeginRenderPass)(cmd, info, contents);
    }
}

unsafe extern "system" fn cmd_bind_pipeline(cmd: VkCommandBuffer, bind_point: u32, pipeline: VkPipeline) {
    watch().draw_with(command(cmd), pipeline.0);
    // SAFETY: see above.
    unsafe { (next().vkCmdBindPipeline)(cmd, bind_point, pipeline) }
}

unsafe extern "system" fn cmd_next_subpass(cmd: VkCommandBuffer, contents: u32) {
    watch().next_part(command(cmd));
    // SAFETY: see above.
    unsafe { (next_layers().vkCmdNextSubpass)(cmd, contents) }
}

unsafe extern "system" fn cmd_draw(cmd: VkCommandBuffer, vertices: u32, instances: u32, first: u32, first_instance: u32) {
    let mut w = watch();
    w.draw(command(cmd));
    w.draw_reads(command(cmd), first, vertices);
    drop(w);
    // SAFETY: see above.
    unsafe { (next().vkCmdDraw)(cmd, vertices, instances, first, first_instance) }
}

unsafe extern "system" fn cmd_bind_index_buffer(cmd: VkCommandBuffer, buffer: VkBuffer, offset: VkDeviceSize, kind: u32) {
    watch().number_by(command(cmd), buffer.0);
    // SAFETY: see above.
    unsafe { (next_layers().vkCmdBindIndexBuffer)(cmd, buffer, offset, kind) }
}

unsafe extern "system" fn cmd_draw_indexed(
    cmd: VkCommandBuffer,
    indices: u32,
    instances: u32,
    first: u32,
    corner: i32,
    first_instance: u32,
) {
    watch().draw_numbered(command(cmd));
    // SAFETY: see above.
    unsafe { (next_layers().vkCmdDrawIndexed)(cmd, indices, instances, first, corner, first_instance) }
}

unsafe extern "system" fn allocate_descriptor_sets(
    device: VkDevice,
    info: *const VkDescriptorSetAllocateInfo,
    out: *mut VkDescriptorSet,
) -> VkResult {
    // SAFETY: see above; `info` is readable, and the driver has written as many
    // sets as it asks for when it reports success.
    unsafe {
        let result = (next_layers().vkAllocateDescriptorSets)(device, info, out);
        if result == VK_SUCCESS {
            for i in 0..(*info).descriptorSetCount as usize {
                watch().set_of((*info).descriptorPool.0, (*out.add(i)).0);
            }
        }
        result
    }
}

unsafe extern "system" fn update_descriptor_sets(
    device: VkDevice,
    count: u32,
    writes: *const VkWriteDescriptorSet,
    copies: u32,
    copied: *const VkCopyDescriptorSet,
) {
    assert!(copies == 0, "atlas_vk::trace::order does not watch copies of descriptors");
    for i in 0..count as usize {
        // SAFETY: see above; `writes` points to `count` readable values, each
        // with as many descriptors of its type as it states.
        let (write, kind, object, sampler) = unsafe {
            let write = &*writes.add(i);
            if write.descriptorType == VK_DESCRIPTOR_TYPE_UNIFORM_BUFFER_DYNAMIC {
                let read = *write.pBufferInfo;
                assert!(read.offset == 0, "atlas_vk::trace::order watches such a part from the beginning of its buffer on");
                watch().describe_a_part(write.dstSet.0, write.dstBinding, read.buffer.0, read.range as usize / 4);
                continue;
            }
            assert!(write.descriptorCount == 1, "atlas_vk::trace::order watches one descriptor per write");
            match write.descriptorType {
                VK_DESCRIPTOR_TYPE_STORAGE_BUFFER => (write, "buffer", (*write.pBufferInfo).buffer.0, None),
                VK_DESCRIPTOR_TYPE_INPUT_ATTACHMENT => (write, "image view", (*write.pImageInfo).imageView.0, None),
                VK_DESCRIPTOR_TYPE_COMBINED_IMAGE_SAMPLER => {
                    let read = *write.pImageInfo;
                    (write, "image view", read.imageView.0, Some(read.sampler.0))
                }
                other => panic!("atlas_vk::trace::order does not watch descriptors of type {other}"),
            }
        };
        let mut w = watch();
        w.describe(write.dstSet.0, write.dstBinding, kind, object);
        if let Some(sampler) = sampler {
            w.read_with(write.dstSet.0, write.dstBinding, sampler);
        }
    }
    // SAFETY: see above.
    unsafe { (next_layers().vkUpdateDescriptorSets)(device, count, writes, copies, copied) }
}

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn cmd_bind_descriptor_sets(
    cmd: VkCommandBuffer,
    bind_point: u32,
    layout: VkPipelineLayout,
    first: u32,
    count: u32,
    sets: *const VkDescriptorSet,
    offsets: u32,
    offset: *const u32,
) {
    // SAFETY: see above; `sets` points to `count` handles.
    let bound = unsafe { list(sets, count, |s| s.0) };
    for (number, set) in (first..).zip(bound.iter()) {
        watch().bind_set(command(cmd), number, set);
        if offsets > 0 {
            assert!((count, offsets) == (1, 1), "atlas_vk::trace::order watches one place for one set");
            // SAFETY: see above; there is one.
            watch().bind_part(command(cmd), set, unsafe { *offset });
        }
    }
    // SAFETY: see above.
    unsafe { (next_layers().vkCmdBindDescriptorSets)(cmd, bind_point, layout, first, count, sets, offsets, offset) }
}

unsafe extern "system" fn destroy_descriptor_pool(device: VkDevice, pool: VkDescriptorPool, alloc: *const c_void) {
    watch().destroy_descriptor_pool(pool.0);
    // SAFETY: see above.
    unsafe { (next_layers().vkDestroyDescriptorPool)(device, pool, alloc) }
}

unsafe extern "system" fn cmd_copy_image_to_buffer(
    cmd: VkCommandBuffer,
    image: VkImage,
    layout: u32,
    buffer: VkBuffer,
    count: u32,
    regions: *const VkBufferImageCopy,
) {
    let mut w = watch();
    w.uses(command(cmd), "image", image.0);
    w.uses(command(cmd), "buffer", buffer.0);
    drop(w);
    // SAFETY: see above.
    unsafe { (next().vkCmdCopyImageToBuffer)(cmd, image, layout, buffer, count, regions) }
}

unsafe extern "system" fn cmd_copy_buffer_to_image(
    cmd: VkCommandBuffer,
    buffer: VkBuffer,
    image: VkImage,
    layout: u32,
    count: u32,
    regions: *const VkBufferImageCopy,
) {
    let mut w = watch();
    w.uses(command(cmd), "buffer", buffer.0);
    w.uses(command(cmd), "image", image.0);
    for i in 0..count as usize {
        // SAFETY: see above; `regions` points to `count` readable values.
        let region = unsafe { *regions.add(i) };
        let (from, size) = (region.imageOffset, region.imageExtent);
        w.copy_to(image.0, region.imageSubresource.mipLevel, [far_end(from.x, size.width), far_end(from.y, size.height)]);
    }
    w.writes_to(command(cmd), image.0);
    drop(w);
    // SAFETY: see above.
    unsafe { (next_samplers().vkCmdCopyBufferToImage)(cmd, buffer, image, layout, count, regions) }
}

unsafe extern "system" fn queue_submit(queue: VkQueue, count: u32, infos: *const VkSubmitInfo, fence: VkFence) -> VkResult {
    assert!(count == 1, "atlas_vk::trace::order watches one batch per submission");
    // SAFETY: see above; `infos` points to one readable structure whose lists
    // have the lengths it states.
    let (commands, waits, signals) = unsafe {
        let info = &*infos;
        (
            list(info.pCommandBuffers, info.commandBufferCount, command),
            list(info.pWaitSemaphores, info.waitSemaphoreCount, |s| s.0),
            list(info.pSignalSemaphores, info.signalSemaphoreCount, |s| s.0),
        )
    };
    let lists = (&commands.items[..commands.len], &waits.items[..waits.len], &signals.items[..signals.len]);
    watch().submit(lists.0, lists.1, lists.2, fence.0);
    // SAFETY: see above.
    let result = unsafe { (next().vkQueueSubmit)(queue, count, infos, fence) };
    if result == VK_SUCCESS {
        watch().submitted(queue.0 as Handle, lists.0, lists.1, lists.2, fence.0);
    }
    result
}

unsafe extern "system" fn wait_for_fences(device: VkDevice, count: u32, fences: *const VkFence, all: VkBool32, timeout: u64) -> VkResult {
    // SAFETY: see above; `fences` points to `count` handles.
    let waited = unsafe { list(fences, count, |f| f.0) };
    for f in waited.iter() {
        watch().wait(f);
    }
    // SAFETY: see above.
    let result = unsafe { (next().vkWaitForFences)(device, count, fences, all, timeout) };
    if result == VK_SUCCESS && (all != 0 || count == 1) {
        for f in waited.iter() {
            watch().passed(f);
        }
    }
    if result == VK_ERROR_DEVICE_LOST {
        watch().idle(device.0 as Handle);
    }
    result
}

unsafe extern "system" fn reset_fences(device: VkDevice, count: u32, fences: *const VkFence) -> VkResult {
    // SAFETY: see above; `fences` points to `count` handles.
    let reset = unsafe { list(fences, count, |f| f.0) };
    // SAFETY: see above.
    let result = unsafe { (next().vkResetFences)(device, count, fences) };
    // After a failure the fence is what it was, and may be waited for again.
    if result == VK_SUCCESS {
        for f in reset.iter() {
            watch().reset(f);
        }
    }
    result
}

unsafe extern "system" fn destroy_fence(device: VkDevice, fence: VkFence, alloc: *const c_void) {
    watch().destroy_fence(fence.0);
    // SAFETY: see above.
    unsafe { (next().vkDestroyFence)(device, fence, alloc) }
}

unsafe extern "system" fn destroy_semaphore(device: VkDevice, semaphore: VkSemaphore, alloc: *const c_void) {
    watch().destroy_semaphore(semaphore.0);
    // SAFETY: see above.
    unsafe { (next().vkDestroySemaphore)(device, semaphore, alloc) }
}

macro_rules! destroyers {
    ($( $name:ident: $next:ident, $command:ident($handle:ty), $kind:literal; )*) => {$(
        unsafe extern "system" fn $name(device: VkDevice, object: $handle, alloc: *const c_void) {
            watch().destroy($kind, object.0);
            // SAFETY: see above.
            unsafe { ($next().$command)(device, object, alloc) }
        }
    )*};
}

destroyers! {
    destroy_pipeline: next, vkDestroyPipeline(VkPipeline), "pipeline";
    destroy_framebuffer: next, vkDestroyFramebuffer(VkFramebuffer), "framebuffer";
    destroy_render_pass: next, vkDestroyRenderPass(VkRenderPass), "render pass";
    destroy_buffer: next, vkDestroyBuffer(VkBuffer), "buffer";
    destroy_image: next, vkDestroyImage(VkImage), "image";
    free_memory: next, vkFreeMemory(VkDeviceMemory), "piece of memory";
    destroy_sampler: next_samplers, vkDestroySampler(VkSampler), "sampler";
}

unsafe extern "system" fn acquire_next_image(
    device: VkDevice,
    swapchain: VkSwapchainKHR,
    timeout: u64,
    semaphore: VkSemaphore,
    fence: VkFence,
    index: *mut u32,
) -> VkResult {
    watch().acquire(semaphore.0);
    // SAFETY: see above; the driver has written `*index` on success.
    unsafe {
        let result = (next_swapchain().vkAcquireNextImageKHR)(device, swapchain, timeout, semaphore, fence, index);
        if matches!(result, VK_SUCCESS | VK_SUBOPTIMAL_KHR) {
            watch().acquired(swapchain.0, *index, semaphore.0);
        }
        result
    }
}

unsafe extern "system" fn queue_present(queue: VkQueue, info: *const VkPresentInfoKHR) -> VkResult {
    // SAFETY: see above; `info` is readable and its lists have the lengths it
    // states.
    let (swapchain, image, waits) = unsafe {
        let info = &*info;
        assert!(info.swapchainCount == 1, "atlas_vk::trace::order watches one swapchain per present");
        ((*info.pSwapchains).0, *info.pImageIndices, list(info.pWaitSemaphores, info.waitSemaphoreCount, |s| s.0))
    };
    let waits = &waits.items[..waits.len];
    watch().present(swapchain, image, waits);
    let result = if display().on {
        let before = display().shown.replace((queue.0 as Handle, swapchain, image));
        // SAFETY: see above; an empty submission does the semaphore wait that
        // the late present will no longer do. `stages` is as long as the list.
        unsafe {
            let stages = [VK_PIPELINE_STAGE_BOTTOM_OF_PIPE_BIT; MAX_LIST];
            let wait = VkSubmitInfo {
                waitSemaphoreCount: (*info).waitSemaphoreCount,
                pWaitSemaphores: (*info).pWaitSemaphores,
                pWaitDstStageMask: stages.as_ptr(),
                ..VkSubmitInfo::new()
            };
            match (next().vkQueueSubmit)(queue, 1, &wait, VkFence::NULL) {
                VK_SUCCESS => show_next(before),
                error => error,
            }
        }
    } else {
        // SAFETY: see above.
        unsafe { (next_swapchain().vkQueuePresentKHR)(queue, info) }
    };
    if matches!(result, VK_SUCCESS | VK_SUBOPTIMAL_KHR | VK_ERROR_OUT_OF_DATE_KHR | VK_ERROR_SURFACE_LOST_KHR) {
        watch().presented(queue.0 as Handle, swapchain, image, waits);
    }
    result
}

unsafe extern "system" fn create_swapchain(
    device: VkDevice,
    info: *const VkSwapchainCreateInfoKHR,
    alloc: *const c_void,
    out: *mut VkSwapchainKHR,
) -> VkResult {
    // SAFETY: as in `create_image`.
    unsafe {
        let result = (next_swapchain().vkCreateSwapchainKHR)(device, info, alloc, out);
        if result == VK_SUCCESS {
            let extent = (*info).imageExtent;
            watch().sized(("swapchain", (*out).0), [extent.width, extent.height]);
        }
        result
    }
}

unsafe extern "system" fn get_swapchain_images(
    device: VkDevice,
    swapchain: VkSwapchainKHR,
    count: *mut u32,
    images: *mut VkImage,
) -> VkResult {
    // SAFETY: see above; asked for the images, the driver has written as many as
    // `*count` says when it reports any success.
    unsafe {
        let result = (next_swapchain().vkGetSwapchainImagesKHR)(device, swapchain, count, images);
        if matches!(result, VK_SUCCESS | VK_INCOMPLETE) && !images.is_null() {
            for i in 0..*count as usize {
                watch().made_from(("image", (*images.add(i)).0), ("swapchain", swapchain.0));
            }
        }
        result
    }
}

unsafe extern "system" fn destroy_swapchain(device: VkDevice, swapchain: VkSwapchainKHR, alloc: *const c_void) {
    watch().destroy_swapchain(swapchain.0);
    display().shown.take_if(|(_, shown_from, _)| *shown_from == swapchain.0);
    // SAFETY: see above.
    unsafe { (next_swapchain().vkDestroySwapchainKHR)(device, swapchain, alloc) }
}
