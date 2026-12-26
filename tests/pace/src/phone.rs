//! A phone that is only computed: what a picture costs its GPU, how the clock of the GPU follows the
//! load, and how hot it gets. docs/parts/pace.md says of every number here where it is from.
//!
//! Nothing in here but `+ - * /` and comparing: so it comes to the same on every machine.

use crate::flights::{ALL_RAYS, Moment};

/// Instructions for a pixel, by what is in it, and for a triangle. Four numbers are one for each tier.
#[derive(Clone, Copy, Debug)]
pub struct Prices {
    /// Where the Earth is, or its air. The air itself comes on top of that.
    pub earth: f64,
    pub air: [f64; 4],
    pub space: f64,
    /// On top of what is behind it.
    pub aurora: [f64; 4],
    pub triangle: f64,
    /// For a pixel of the picture, if its world is enlarged.
    pub enlarge: f64,
}

impl Prices {
    fn of(&self, seen: &Moment, pixels: f64, tier: u8) -> f64 {
        let tier = usize::from(tier);
        let earth = f64::from(seen.ground + seen.air);
        let rays =
            earth * (self.earth + self.air[tier]) + (f64::from(ALL_RAYS) - earth) * self.space + f64::from(seen.aurora) * self.aurora[tier];
        rays / f64::from(ALL_RAYS) * pixels + f64::from(seen.triangles) * self.triangle
    }
}

/// What sets the clock: Linux' `simple_ondemand`, which looks every `period` seconds how long the GPU
/// was busy. For more than `up` percent of the time: the highest clock. For more than `up - down`: the
/// clock stays. Else the lowest that will keep it busy for no more than `up - down / 2`.
#[derive(Clone, Copy, Debug)]
pub struct Governor {
    pub period: f64,
    pub up: u32,
    pub down: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Phone {
    pub name: &'static str,
    pub display: (u32, u32),
    pub hertz: f64,
    /// Instructions a second at the highest clock.
    pub speed: f64,
    /// The clocks there are, as parts of the highest, which is the last.
    pub clocks: &'static [f64],
    pub governor: Governor,
    /// The part of a picture's time that waits for memory, which has a clock of its own.
    pub memory: f64,
    pub prices: Prices,
    /// So much more or less a picture may take than it should, and so often something else comes in
    /// between: parts of 1.
    pub noise: f64,
    pub hiccups: f64,
    /// Seconds in which the CPU builds a picture, records it, and makes a program for the GPU.
    pub build: f64,
    pub record: f64,
    pub program: f64,
    /// How many images go back and forth between the program and the display.
    pub images: usize,
    /// The part of the truth that the GPU says about its times. There are drivers that say 0.
    pub says: f64,
    /// The part of the truth that the system says about how long a refresh is (0.5: it is twice as long), and whether the display tells
    /// when it took a picture.
    pub says_refresh: f64,
    pub tells: bool,
    /// The tier that the program begins with if nobody asks for one.
    pub first_tier: u8,
    /// Its air comes out of a table, and northern lights out of an image: then every tier costs the same.
    pub table: bool,
    pub trouble: Trouble,
}

/// Something else keeps the program from its work now and then, for a part of the flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trouble {
    /// In so many of all pictures, for so many refreshes of the display.
    pub often: f64,
    pub refreshes: f64,
    /// Until so much of the flight is over: 1 is all of it.
    pub until: f64,
    /// The program can see it: the time passes while it works. Else it passes while it waits.
    pub is_seen: bool,
}

impl Trouble {
    pub const NONE: Self = Self { often: 0.0, refreshes: 1.0, until: 0.0, is_seen: true };
}

impl Phone {
    /// For tests: a phone with one clock, on which a picture of each tier takes so many seconds, whatever
    /// is in it. Nothing comes in between.
    pub fn plain(seconds: [f64; 4]) -> Self {
        let pixels = f64::from(WEAK.display.0) * f64::from(WEAK.display.1);
        let air = seconds.map(|s| s / pixels);
        let prices = Prices { earth: 0.0, air, space: 0.0, aurora: [0.0; 4], triangle: 0.0, enlarge: 0.0 };
        Self { name: "plain", speed: 1.0, prices, clocks: &[1.0], memory: 0.0, noise: 0.0, hiccups: 0.0, program: 0.0, ..WEAK }
    }

    /// Seconds at the highest clock, for a picture whose world is drawn at such a scale.
    pub fn work(&self, seen: &Moment, tier: u8, scale: f64, dice: &mut Dice) -> f64 {
        let pixels = f64::from(self.display.0) * f64::from(self.display.1);
        let enlarging = if scale < 1.0 { pixels * self.prices.enlarge } else { 0.0 };
        let noise = 1.0 + self.noise * (dice.roll() - dice.roll());
        let hiccup = if dice.roll() < self.hiccups { 0.003 + 0.009 * dice.roll() } else { 0.0 };
        (self.prices.of(seen, pixels * scale * scale, tier) + enlarging) / self.speed * noise + hiccup
    }
}

const WEAK: Phone = Phone {
    name: "weak",
    display: (1080, 2400),
    hertz: 60.0,
    speed: 61.0e9,
    clocks: &[0.28, 0.40, 0.52, 0.64, 0.76, 0.88, 1.0],
    governor: Governor { period: 0.1, up: 90, down: 5 },
    memory: 0.15,
    prices: Prices {
        earth: 371.0,
        air: [1_231.0, 1_927.0, 2_971.0, 7_147.0],
        space: 150.0,
        aurora: [5_500.0, 7_470.0, 10_430.0, 19_300.0],
        triangle: 1_280.0,
        enlarge: 20.0,
    },
    noise: 0.1,
    hiccups: 0.006,
    build: 0.0005,
    record: 0.001,
    program: 0.15,
    images: 3,
    says: 1.0,
    says_refresh: 1.0,
    tells: true,
    first_tier: 0,
    table: false,
    trouble: Trouble::NONE,
};

/// Four GPUs, the weakest of them with two displays.
pub const PHONES: [Phone; 5] = [
    Phone { name: "weak, small", display: (720, 1600), ..WEAK },
    WEAK,
    Phone { name: "example", speed: 102.0e9, ..WEAK },
    Phone { name: "middle", speed: 300.0e9, hertz: 90.0, ..WEAK },
    Phone { name: "strong", speed: 1_200.0e9, hertz: 120.0, ..WEAK },
];

/// The same with the program as it is since 2026-12-24: 672 instructions for a pixel by day, and the most that one under northern
/// lights costs. And two that are real, as far as their logs say anything (docs/PHONES.md): how many pixels their displays have and how many
/// images they want, and what their GPUs do in a second, by how long pictures took of which it is known what was in them.
pub const NOW: [Phone; 7] = [
    now(PHONES[0]),
    now(PHONES[1]),
    now(PHONES[2]),
    now(PHONES[3]),
    now(PHONES[4]),
    now(Phone { name: "Mali-G710", display: (1440, 3120), hertz: 120.0, speed: 360.0e9, images: 5, ..WEAK }),
    now(Phone { name: "PowerVR DXT-48", display: (1344, 2992), hertz: 120.0, speed: 900.0e9, images: 5, ..WEAK }),
];

const fn now(phone: Phone) -> Phone {
    Phone { prices: Prices { earth: 446.0, air: [226.0; 4], aurora: [1_136.0; 4], ..phone.prices }, table: true, ..phone }
}

impl Phone {
    /// The same with a picture that is no more than so many pixels across, which the display enlarges.
    pub fn at_most(self, across: u32) -> Self {
        let (width, height) = self.display;
        let display = if width > across { (across, (height * across + width / 2) / width) } else { self.display };
        Self { display, ..self }
    }
}

/// Its times are in seconds since the flight began.
pub struct Gpu {
    phone: Phone,
    now: f64,
    /// Which of its clocks it has, and the highest that the heat allows.
    clock: usize,
    allowed: usize,
    /// When the governor looks again, and how long the GPU has been busy since it did.
    next_look: f64,
    busy_since: f64,
    /// When the heat is felt again, and what was spent since: 1 is a second at the highest clock.
    next_touch: f64,
    spent: f64,
    /// 1 is what Android calls severe.
    pub heat: f64,
    /// Seconds in which it was busy so far, and seconds in which the heat held its clock down.
    pub busy: f64,
    pub throttled: f64,
}

/// Seconds from one touch to the next.
const TOUCH: f64 = 0.5;

impl Gpu {
    /// One that had little to do, in a phone that is warm from use.
    pub fn new(phone: &Phone) -> Self {
        Self {
            phone: *phone,
            now: 0.0,
            clock: 0,
            allowed: phone.clocks.len() - 1,
            next_look: phone.governor.period,
            busy_since: 0.0,
            next_touch: TOUCH,
            spent: 0.0,
            heat: 0.55,
            busy: 0.0,
            throttled: 0.0,
        }
    }

    pub fn clock(&self) -> f64 {
        self.phone.clocks[self.clock]
    }

    /// Begins at a time, or as soon as it has done what it was given before, and does work that takes
    /// so many seconds at the highest clock. Returns when it began and when it is done.
    pub fn draw(&mut self, start: f64, mut work: f64) -> (f64, f64) {
        while self.now < start {
            self.go_on(start, false);
        }
        let began = self.now;
        while work > 0.0 {
            let slower = (1.0 - self.phone.memory) / self.clock() + self.phone.memory;
            let (before, done) = (self.now, self.now + work * slower);
            self.go_on(done, true);
            work = if self.now == done { 0.0 } else { work - (self.now - before) / slower };
        }
        (began, self.now)
    }

    /// Goes on until a time, or until something happens before it.
    fn go_on(&mut self, until: f64, busy: bool) {
        let until = until.min(self.next_look).min(self.next_touch);
        let passed = until - self.now;
        self.now = until;
        if busy {
            // At a lower clock it also needs less voltage.
            let (clock, volt) = (self.clock(), 0.6 + 0.4 * self.clock());
            self.spent += passed * clock * volt * volt;
            self.busy_since += passed;
            self.busy += passed;
        }
        if self.allowed + 1 < self.phone.clocks.len() {
            self.throttled += passed;
        }
        if until == self.next_look {
            self.look();
        }
        if until == self.next_touch {
            self.touch();
        }
    }

    /// The governor's part.
    fn look(&mut self) {
        let Governor { period, up, down } = self.phone.governor;
        let percent = 100.0 * self.busy_since / period;
        (self.next_look, self.busy_since) = (self.now + period, 0.0);
        let wanted = if percent > f64::from(up) {
            1.0
        } else if percent > f64::from(up - down) {
            self.clock()
        } else {
            self.clock() * percent / f64::from(up - down / 2)
        };
        let enough = self.phone.clocks.iter().position(|clock| *clock >= wanted).unwrap_or(self.allowed);
        self.clock = enough.min(self.allowed);
    }

    /// The heat's part: it nears what the present load comes to in the end, by two thirds in 150 s.
    fn touch(&mut self) {
        let in_the_end = 0.30 + 1.2 * self.spent / TOUCH;
        self.heat += (in_the_end - self.heat) * TOUCH / 150.0;
        (self.next_touch, self.spent) = (self.now + TOUCH, 0.0);
        if self.heat > 1.0 {
            self.allowed = self.allowed.saturating_sub(1);
        } else if self.heat < 0.96 {
            self.allowed = (self.allowed + 1).min(self.phone.clocks.len() - 1);
        }
        self.clock = self.clock.min(self.allowed);
    }
}

/// Chance that is the same in every run (splitmix64).
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// From 0 to just below 1.
    pub fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 11) as f64 / (1u64 << 53) as f64
    }
}
