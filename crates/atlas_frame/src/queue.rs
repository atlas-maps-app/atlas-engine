//! When it is early enough to begin a picture that shows where a finger is. Pure reckoning: the same times
//! in, the same times out.
//!
//! A display takes one picture at each refresh, in the order in which they come. What is finished sooner waits.
//! If each is begun as soon as there is room, a quick GPU fills all images, and what a finger does is seen when
//! the display has gone through all that wait: with five images and 120 Hz after 45 ms, of which a GPU that takes 5
//! needs no more than 20 (docs/parts/pace.md). So a picture is begun when the display has taken the one before the last.
//! Then no more than one that is finished waits, and covers for the next if that takes longer.
//!
//! Nobody says when the display takes a picture, as long as that matters. But it does not before the GPU is done with
//! it, nor sooner than one refresh after the one before. That is reckoned here. It is never too late, and one refresh too
//! early at the most, for as long as the display takes one at each refresh and is as quick as it says.
//!
//! It never is, quite. But some displays tell, some pictures later, how long one had to wait
//! ([`told`](Queue::told)). Then those after it are reckoned anew from there.

/// So many pictures are remembered. What a display tells comes about five pictures late, and is about ten at the most.
const KEPT: usize = 16;

/// One of them. Times are nanoseconds, all by one clock, and 0 as long as they are not known.
#[derive(Clone, Copy, Debug, Default)]
struct Picture {
    /// When the input was looked at that it shows, and when the GPU was given it.
    input: u64,
    given: u64,
    /// When the GPU was done with it, and when the display took it, both at the earliest. And when somebody saw that the GPU was.
    done: u64,
    taken: u64,
    is_done: u64,
}

/// The pictures that wait for a display, and those that did a moment ago.
#[derive(Clone, Copy, Debug, Default)]
pub struct Queue {
    pictures: [Picture; KEPT],
    /// The number of the last one. The first has 1, and each one more than the one before.
    last: u32,
    seen_after: Option<u64>,
}

impl Queue {
    /// Where a picture is kept, if it still is.
    fn place(&self, number: u32) -> Option<usize> {
        ((self.last.wrapping_sub(number) as usize) < KEPT).then_some(number as usize % KEPT)
    }

    /// Now the GPU is given another picture. Returns its number.
    pub fn given(&mut self, now: u64) -> u32 {
        self.last = self.last.wrapping_add(1);
        self.pictures[self.last as usize % KEPT] = Picture { given: now, ..Picture::default() };
        self.last
    }

    /// The last picture shows what the input was then.
    pub fn shows(&mut self, input: u64) {
        self.pictures[self.last as usize % KEPT].input = input;
    }

    /// Now the GPU is done with a picture, on which it has worked for so long. A refresh of the display takes so long, too.
    /// Returns when the display takes this picture at the earliest: until then the one after the next is not begun.
    pub fn done(&mut self, number: u32, now: u64, took: u64, refresh: u64) -> u64 {
        let Some(place) = self.place(number) else { return 0 };
        let before = self.pictures[(place + KEPT - 1) % KEPT];
        let picture = &mut self.pictures[place];
        // (It works on one after the other. What it says of its times may be wrong, but it is done now.)
        (picture.done, picture.is_done) = (picture.given.max(before.done).saturating_add(took).min(now), now);
        picture.taken = picture.done.max(before.taken.saturating_add(refresh));
        picture.taken
    }

    /// The display tells of a picture in Android's way: when it was seen, when it could have been, which is some whole refreshes
    /// earlier, and how long it would have waited then for the display to take it. (That is less than nothing if it was not
    /// done in time.)
    pub fn told(&mut self, number: u32, seen: u64, early: u64, margin: i64, refresh: u64) {
        let Some(place) = self.place(number) else { return };
        let waited = (seen.saturating_sub(early) as i64).saturating_add(margin).max(0) as u64;
        let picture = &mut self.pictures[place];
        if picture.input != 0 {
            self.seen_after = Some(seen.saturating_sub(picture.input));
        }
        // Then it took it no sooner than this and no later than that, for so it is with when the GPU was done. (The time that a GPU
        // says is less than it takes if it has to wait for its image first.)
        let at = |done: u64| done.saturating_add(waited).min(seen);
        let mut taken = picture.taken.clamp(at(picture.done), at(picture.is_done));
        // The others go on from there, as far as the GPU is done with them.
        for later in 0..=self.last.wrapping_sub(number) as usize {
            let picture = &mut self.pictures[(place + later) % KEPT];
            if picture.done == 0 {
                break;
            }
            taken = taken.max(picture.done);
            picture.taken = taken;
            taken = taken.saturating_add(refresh);
        }
    }

    /// How long after its input a picture was seen: the last one that the display has told of.
    pub fn seen_after(&self) -> Option<u64> {
        self.seen_after
    }
}
