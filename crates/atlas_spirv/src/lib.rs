//! Cuts a GPU program down to what is switched on.
//!
//! A shader holds all of its optional parts. Which of them are on, and how fine
//! they are, are its *settings*: its specialization constants. What a driver
//! makes of those is its own affair, and with one that keeps the code of a part
//! that is off, every pixel pays for it (`docs/parts/spirv.md`). So no driver
//! hears of settings: [`cut`] writes their values into the program and leaves out
//! the code that can then never run.
//!
//! It understands what `glslc -O` makes of this repository's shaders: one
//! function, and an `if` on a setting or on a comparison of settings. Anything
//! else is an error, not a guess. `xtask shaders` cuts every shader in every way
//! and asks `spirv-val` about the result, so that one that cannot be cut is never
//! checked in.
//!
//! And it keeps programs small while nobody needs them: [`Packed`].
//!
//! Nothing is allocated: a frame that needs another program allocates no more
//! than any other.
#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod pack;

pub use pack::{Packed, packed_len};

/// Instructions by number (SPIR-V 1.3, section 3.32).
mod op {
    pub const NAME: u16 = 5;
    pub const EXT_INST: u16 = 12;
    pub const ENTRY_POINT: u16 = 15;
    pub const TYPE_VOID: u16 = 19;
    pub const TYPE_FORWARD_POINTER: u16 = 39;
    pub const CONSTANT_TRUE: u16 = 41;
    pub const CONSTANT_FALSE: u16 = 42;
    pub const CONSTANT: u16 = 43;
    pub const SPEC_CONSTANT_TRUE: u16 = 48;
    pub const SPEC_CONSTANT_FALSE: u16 = 49;
    pub const SPEC_CONSTANT: u16 = 50;
    pub const SPEC_CONSTANT_OP: u16 = 52;
    pub const FUNCTION: u16 = 54;
    pub const FUNCTION_END: u16 = 56;
    pub const VARIABLE: u16 = 59;
    pub const LOAD: u16 = 61;
    pub const STORE: u16 = 62;
    pub const DECORATE: u16 = 71;
    pub const VECTOR_SHUFFLE: u16 = 79;
    pub const COMPOSITE_EXTRACT: u16 = 81;
    pub const COMPOSITE_INSERT: u16 = 82;
    pub const LOGICAL_AND: u32 = 167;
    pub const SELECT: u32 = 169;
    pub const I_EQUAL: u32 = 170;
    pub const PHI: u16 = 245;
    pub const LOOP_MERGE: u16 = 246;
    pub const SELECTION_MERGE: u16 = 247;
    pub const LABEL: u16 = 248;
    pub const BRANCH: u16 = 249;
    pub const BRANCH_CONDITIONAL: u16 = 250;
    pub const SWITCH: u16 = 251;
    pub const RETURN: u16 = 253;
}
const MAGIC: u32 = 0x0723_0203;
/// The newest version it understands, 1.3. From 1.4 on a program's beginning lists all of its
/// variables. One that is left out would be left out there too, but nothing newer has been tried.
const NEWEST: u32 = 0x0001_0300;
const SPEC_ID: u32 = 1;
/// Where the variables are that connect one stage with the next. The program's
/// beginning lists these.
const INPUT: u32 = 1;
const OUTPUT: u32 = 3;

/// The most blocks (runs of instructions without a branch) a program may have.
const MAX_BLOCKS: usize = 1024;
/// Ids are smaller than this.
const MAX_IDS: usize = 8192;

/// Why a program cannot be cut.
pub type Reason = &'static str;

/// `program` with the value `settings[n]` for its specialization constant `n`,
/// and without the code that can then never run. A setting that is a boolean is
/// 0 or 1, any other is a number of 32 bits. The result is written to `room`,
/// which is enough if it is as long as the program.
pub fn cut<'r>(program: &[u32], settings: &[u32], room: &'r mut [u32]) -> Result<&'r [u32], Reason> {
    let source = Source::read(program, settings)?;
    let mut blocks = [Block::NONE; MAX_BLOCKS];
    let (head, blocks) = source.function(&mut blocks)?;
    mark_what_runs(blocks)?;
    let runs = |label: u32| blocks.iter().find(|b| b.runs && b.label == label);
    let gone = source.gone(blocks)?;

    if room.len() < program.len() {
        return Err("no room for the program");
    }
    room[..5].copy_from_slice(&program[..5]);
    let mut out = Out { room, len: 5 };
    for declaration in Instructions(source.declarations) {
        match declaration {
            (op::DECORATE, [_, SPEC_ID, _]) => {}
            // How exact a value need be, say, when nobody computes it any more.
            (op::NAME | op::DECORATE, [id, ..]) if gone.contains(*id) => {}
            // What only code that is gone has read: an image, say.
            (op::VARIABLE, [_, id, ..]) if gone.contains(*id) => {}
            // The program's beginning: what it is, its function and its name, and then all that
            // connects it with the stages before and after. A name ends with a zero.
            (op::ENTRY_POINT, words) => {
                let name = words.iter().skip(2).position(|letters| letters >> 24 == 0).ok_or("a program without a name")?;
                let connects = |(n, id): &(usize, &u32)| *n < 3 + name || !gone.contains(**id);
                out.put(op::ENTRY_POINT, words.iter().enumerate().filter(connects).map(|(_, word)| word));
            }
            (op::SPEC_CONSTANT_TRUE..=op::SPEC_CONSTANT_OP, words) => {
                let (op, value) = source.settled(declaration)?;
                out.put(op, words[..2].iter().chain(value));
            }
            (op, words) => out.put(op, words),
        }
    }
    out.put(op::FUNCTION, head);
    for (n, block) in blocks.iter().enumerate().filter(|(_, b)| b.runs) {
        out.put(op::LABEL, &[block.label]);
        for instruction in Instructions(block.words) {
            match (instruction, block.decision) {
                // An `if` that is decided is none any more.
                ((op::SELECTION_MERGE, _), Some(_)) => {}
                ((op::BRANCH_CONDITIONAL, _), Some(to)) => out.put(op::BRANCH, &[to]),
                // A value chosen by where control came from: from where it still can.
                ((op::PHI, words), _) => {
                    let comes = |from: u32| runs(from).is_some_and(|b| b.leads_to(block.label));
                    let choices = words[2..].chunks_exact(2).filter(|choice| comes(choice[1]));
                    out.put(op::PHI, words[..2].iter().chain(choices.flatten()));
                }
                // Where an `if` or a loop is over, or a loop begins its next round.
                ((op::SELECTION_MERGE, [over, _]), _) if runs(*over).is_none() => return Err("an `if` that is never over"),
                ((op::LOOP_MERGE, [over, again, ..]), _)
                    if runs(*over).is_none()
                        || runs(*again).is_none()
                        || !blocks[n..].iter().any(|b| b.runs && b.leads_to(block.label)) =>
                {
                    return Err("a loop that is never over or never begins again");
                }
                ((op, words), _) => out.put(op, words),
            }
        }
    }
    out.put(op::FUNCTION_END, &[]);
    Ok(&out.room[..out.len])
}

/// An instruction: its number, and the words after the first.
type Instruction<'a> = (u16, &'a [u32]);

/// Instructions one after the other, each as long as its first word says.
struct Instructions<'a>(&'a [u32]);

impl<'a> Iterator for Instructions<'a> {
    type Item = Instruction<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        let (first, rest) = self.0.split_first()?;
        let (words, rest) = rest.split_at((first >> 16) as usize - 1);
        self.0 = rest;
        Some((*first as u16, words))
    }
}

/// Whether an instruction names a variable.
///
/// Not all of its words are ids. Which function of GLSL is meant, or which part of a vector, is a
/// number, and just as small as the ids of a program are.
fn names((op, words): Instruction, variable: u32) -> bool {
    // With so many ids it begins, and then come numbers.
    let ids = match op {
        op::SELECTION_MERGE => 1,
        op::STORE | op::VARIABLE | op::LOOP_MERGE | op::SWITCH => 2,
        op::EXT_INST | op::LOAD | op::COMPOSITE_EXTRACT => 3,
        op::VECTOR_SHUFFLE | op::COMPOSITE_INSERT => 4,
        // Any word may be one, for all that is known here. A program with a variable too many is
        // still right, and one with a variable too few is not.
        _ => words.len(),
    };
    // Where there are ids again after them, no variable is among them, but for one that a function of
    // GLSL writes to, and one whose place another one has in it at first.
    let more = match op {
        op::EXT_INST => words.get(4..),
        op::VARIABLE => words.get(3..),
        _ => None,
    };
    words.iter().take(ids).chain(more.unwrap_or_default()).any(|word| *word == variable)
}

fn truth(yes: bool) -> Instruction<'static> {
    (if yes { op::CONSTANT_TRUE } else { op::CONSTANT_FALSE }, &[])
}

struct Source<'a> {
    declarations: &'a [u32],
    /// From `OpFunction` on.
    function: &'a [u32],
    settings: &'a [u32],
}

impl<'a> Source<'a> {
    fn read(program: &'a [u32], settings: &'a [u32]) -> Result<Self, Reason> {
        let Some((&[MAGIC, version, ..], instructions)) = program.split_at_checked(5) else { return Err("not SPIR-V") };
        if version > NEWEST {
            return Err("SPIR-V that is newer than 1.3");
        }
        let (mut at, mut function) = (0, None);
        while at < instructions.len() {
            let (len, op) = ((instructions[at] >> 16) as usize, instructions[at] as u16);
            // As many words as are looked at without asking.
            let least = match op {
                op::CONSTANT_TRUE..=op::SPEC_CONSTANT_OP | op::PHI => 3,
                op::VARIABLE => 4,
                op::LABEL => 2,
                _ => 1,
            };
            if len < least || at + len > instructions.len() {
                return Err("an instruction of an impossible length");
            }
            if function.is_none() && op == op::FUNCTION {
                function = Some(at);
            }
            at += len;
        }
        let (declarations, function) = instructions.split_at(function.ok_or("a program without a function")?);
        Ok(Self { declarations, function, settings })
    }

    /// What a constant is once the settings have their values: `true`, `false`
    /// or a number.
    fn settled(&self, (op, words): Instruction<'a>) -> Result<Instruction<'a>, Reason> {
        let setting = || {
            let number = Instructions(self.declarations).find_map(|declaration| match declaration {
                (op::DECORATE, &[id, SPEC_ID, n]) if id == words[1] => Some(n as usize),
                _ => None,
            });
            number.and_then(|n| self.settings.get(n..n + 1)).ok_or("a setting without a value")
        };
        let known = |id: u32| self.constant(id)?.ok_or("an operation on what is no constant");
        match (op, words) {
            (op::CONSTANT_TRUE | op::CONSTANT_FALSE | op::CONSTANT, _) => Ok((op, &words[2..])),
            (op::SPEC_CONSTANT_TRUE | op::SPEC_CONSTANT_FALSE, _) => Ok(truth(setting()? != [0])),
            // (One of 64 bits has a fourth word.)
            (op::SPEC_CONSTANT, [_, _, _]) => Ok((op::CONSTANT, setting()?)),
            (op::SPEC_CONSTANT_OP, &[_, _, op::I_EQUAL, a, b]) => Ok(truth(known(a)? == known(b)?)),
            (op::SPEC_CONSTANT_OP, &[_, _, op::LOGICAL_AND, a, b]) => Ok(truth(known(a)? == truth(true) && known(b)? == truth(true))),
            (op::SPEC_CONSTANT_OP, &[_, _, op::SELECT, which, a, b]) => known(if known(which)? == truth(true) { a } else { b }),
            _ => Err("a constant that `atlas_spirv` does not understand"),
        }
    }

    /// The constant with this id, or `None` if it is the result of a computation.
    fn constant(&self, id: u32) -> Result<Option<Instruction<'a>>, Reason> {
        let is_constant = |op: u16| (op::CONSTANT_TRUE..=op::SPEC_CONSTANT_OP).contains(&op);
        let found = Instructions(self.declarations).find(|(op, words)| is_constant(*op) && words[1] == id);
        found.map(|constant| self.settled(constant)).transpose()
    }

    /// The ids of the blocks that do not run, of what is computed in them, and of the
    /// variables that no block that runs mentions. (One that connects this stage with the
    /// next stays if no block does at all.)
    fn gone(&self, blocks: &[Block]) -> Result<Ids, Reason> {
        let (mut types, mut gone) = (Ids::NONE, Ids::NONE);
        for (op, words) in Instructions(self.declarations) {
            if let (op::TYPE_VOID..=op::TYPE_FORWARD_POINTER, [id, ..]) = (op, words) {
                types.insert(*id)?;
            }
        }
        for block in blocks.iter().filter(|b| !b.runs) {
            gone.insert(block.label)?;
            for (_, words) in Instructions(block.words) {
                // An instruction names the type of what it computes, and then its id.
                // One that computes nothing never begins with a type.
                match words {
                    [of, id, ..] if types.contains(*of) => gone.insert(*id)?,
                    _ => {}
                }
            }
        }
        for declaration in Instructions(self.declarations) {
            if let (op::VARIABLE, [_, id, within, ..]) = declaration {
                // By code that runs, or by code that is gone.
                let mentioned =
                    |runs| blocks.iter().any(|b| b.runs == runs && Instructions(b.words).any(|instruction| names(instruction, *id)));
                // What connects one stage with the next stays, used or not, if it was not for a part
                // that is off.
                if (!matches!(*within, INPUT | OUTPUT) || mentioned(false)) && !mentioned(true) {
                    gone.insert(*id)?;
                }
            }
        }
        Ok(gone)
    }

    /// The words of `OpFunction`, and the function's blocks in their order.
    fn function<'b>(&self, blocks: &'b mut [Block<'a>; MAX_BLOCKS]) -> Result<(&'a [u32], &'b mut [Block<'a>]), Reason> {
        let mut rest = Instructions(self.function);
        let (_, head) = rest.next().ok_or("a program without a function")?;
        let mut count = 0usize;
        let mut begin = rest.0;
        loop {
            let here = rest.0;
            let (op, words) = rest.next().ok_or("a function without an end")?;
            if !matches!(op, op::LABEL | op::FUNCTION_END) {
                continue;
            }
            // The last block ends here. (Before the first there is nothing.)
            let words_before = &begin[..begin.len() - here.len()];
            if let Some(last) = count.checked_sub(1) {
                blocks[last].words = words_before;
                blocks[last].decision = self.decision(words_before)?;
            } else if !words_before.is_empty() {
                return Err("an instruction outside of a block");
            }
            if op == op::FUNCTION_END {
                return if rest.0.is_empty() && count > 0 { Ok((head, &mut blocks[..count])) } else { Err("not one function with a body") };
            }
            *blocks.get_mut(count).ok_or("more blocks than `atlas_spirv` has room for")? = Block { label: words[0], ..Block::NONE };
            (count, begin) = (count + 1, rest.0);
        }
    }

    /// Where the `if` at the end of a block goes, if a setting decides that.
    fn decision(&self, block: &[u32]) -> Result<Option<u32>, Reason> {
        match Instructions(block).last() {
            Some((op::BRANCH_CONDITIONAL, &[condition, yes, no, ..])) => {
                let decision = self.constant(condition)?.map(|value| if value == truth(true) { yes } else { no });
                if decision.is_some() && Instructions(block).any(|(op, _)| op == op::LOOP_MERGE) {
                    return Err("a setting that decides whether a loop runs");
                }
                Ok(decision)
            }
            Some((op::BRANCH | op::SWITCH | op::RETURN, _)) => Ok(None),
            _ => Err("a block that ends in a way `atlas_spirv` does not understand"),
        }
    }
}

/// A run of instructions without a branch, and the branch at its end.
#[derive(Clone, Copy)]
struct Block<'a> {
    label: u32,
    /// All instructions after the label.
    words: &'a [u32],
    /// See [`Source::decision`].
    decision: Option<u32>,
    /// Whether control can come here.
    runs: bool,
}

impl Block<'_> {
    const NONE: Self = Self { label: 0, words: &[], decision: None, runs: false };

    /// The labels control can go to.
    fn exits(&self) -> impl Iterator<Item = &u32> {
        let (first, step, most, words) = match (&self.decision, Instructions(self.words).last()) {
            (Some(to), _) => (0, 1, 1, core::slice::from_ref(to)),
            (None, Some((op::BRANCH, words))) => (0, 1, 1, words),
            (None, Some((op::BRANCH_CONDITIONAL, words))) => (1, 1, 2, words),
            // The selector, the default, and then a label after every value.
            (None, Some((op::SWITCH, words))) => (1, 2, usize::MAX, words),
            _ => (0, 1, 0, &[][..]),
        };
        words.iter().skip(first).step_by(step).take(most)
    }

    fn leads_to(&self, label: u32) -> bool {
        self.exits().any(|to| *to == label)
    }
}

/// Marks the blocks control can come to.
///
/// Each has to stand behind one that leads to it, as `glslc` writes them. SPIR-V
/// wants every block behind those without which it is never reached, and where a
/// part is cut out, those can be more than they were.
fn mark_what_runs(blocks: &mut [Block]) -> Result<(), Reason> {
    blocks[0].runs = true;
    for n in 0..blocks.len() {
        let block = blocks[n];
        for to in block.exits().filter(|_| block.runs) {
            let next = blocks.iter().position(|b| b.label == *to).ok_or("a branch to nowhere")?;
            if next <= n && !blocks[next].runs {
                return Err("a block that stands before all that lead to it");
            }
            blocks[next].runs = true;
        }
    }
    Ok(())
}

/// A set of ids.
struct Ids([u64; MAX_IDS / 64]);

impl Ids {
    const NONE: Self = Self([0; MAX_IDS / 64]);

    fn insert(&mut self, id: u32) -> Result<(), Reason> {
        *self.0.get_mut(id as usize / 64).ok_or("more ids than `atlas_spirv` has room for")? |= 1 << (id % 64);
        Ok(())
    }

    fn contains(&self, id: u32) -> bool {
        self.0.get(id as usize / 64).is_some_and(|ids| ids >> (id % 64) & 1 == 1)
    }
}

/// The program being written.
struct Out<'r> {
    room: &'r mut [u32],
    len: usize,
}

impl Out<'_> {
    fn put<'w>(&mut self, op: u16, words: impl IntoIterator<Item = &'w u32>) {
        let first = self.len;
        self.len += 1;
        for word in words {
            self.room[self.len] = *word;
            self.len += 1;
        }
        self.room[first] = ((self.len - first) as u32) << 16 | op as u32;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ids of the program that every test starts from.
    const BOOL: u32 = 1;
    const INT: u32 = 2;
    const FLOAT: u32 = 3;
    const PART: u32 = 10; // setting 0, a boolean
    const MODE: u32 = 11; // setting 3, a number
    const TWO: u32 = 12;
    const HALF: u32 = 13;
    const THIRD: u32 = 14;
    const MODE_IS_TWO: u32 = 15;
    const BOTH: u32 = 16; // PART && MODE_IS_TWO
    const SHADE: u32 = 17; // BOTH ? HALF : THIRD
    const X: u32 = 20; // of no constant

    const DECORATE_LOCATION: Instruction = (op::DECORATE, &[X, 30, 0]);
    const TYPE_BOOL: Instruction = (20, &[BOOL]);
    const TYPE_FLOAT: Instruction = (22, &[FLOAT, 32]);
    const HALF_IS: Instruction = (op::CONSTANT, &[FLOAT, HALF, 0x3f00_0000]);
    const DECLARATIONS: &[Instruction] = &[
        (op::DECORATE, &[PART, SPEC_ID, 0]),
        DECORATE_LOCATION,
        (op::DECORATE, &[MODE, SPEC_ID, 3]),
        TYPE_BOOL,
        TYPE_FLOAT,
        (op::SPEC_CONSTANT_TRUE, &[BOOL, PART]),
        (op::SPEC_CONSTANT, &[INT, MODE, 7]),
        (op::CONSTANT, &[INT, TWO, 2]),
        HALF_IS,
        (op::CONSTANT, &[FLOAT, THIRD, 0x3eaa_aaab]),
        (op::SPEC_CONSTANT_OP, &[BOOL, MODE_IS_TWO, op::I_EQUAL, MODE, TWO]),
        (op::SPEC_CONSTANT_OP, &[BOOL, BOTH, op::LOGICAL_AND, PART, MODE_IS_TWO]),
        (op::SPEC_CONSTANT_OP, &[FLOAT, SHADE, op::SELECT, BOTH, HALF, THIRD]),
    ];
    const FUNCTION: Instruction = (op::FUNCTION, &[4, 5, 0, 6]);
    const DONE: Instruction = (op::RETURN, &[]);
    const END: Instruction = (op::FUNCTION_END, &[]);
    const HEADER: [u32; 5] = [MAGIC, 0x0001_0300, 0, 100, 0];

    fn words(instructions: &[Instruction]) -> Vec<u32> {
        let one = |&(op, words): &Instruction| [&[(words.len() as u32 + 1) << 16 | op as u32], words].concat();
        [HEADER.to_vec(), instructions.iter().flat_map(one).collect()].concat()
    }

    /// The program with this function, cut to PART and MODE.
    fn cut_to(function: &[Instruction], part: u32, mode: u32) -> Result<Vec<u32>, Reason> {
        let program = words(&[DECLARATIONS, &[FUNCTION], function, &[END]].concat());
        // (Settings 1 and 2 belong to nothing in this program.)
        let mut room = vec![0xffff_ffff; program.len()];
        cut(&program, &[part, 99, 99, mode], &mut room).map(<[u32]>::to_vec)
    }

    /// Its function alone.
    #[track_caller]
    fn assert_function(function: &[Instruction], part: u32, expected: &[Instruction]) {
        let cut = cut_to(function, part, 0).unwrap();
        let at = cut.iter().position(|w| *w == 5 << 16 | op::FUNCTION as u32).unwrap();
        let expected = words(&[&[FUNCTION], expected, &[END]].concat());
        let list = |words| Instructions(words).collect::<Vec<_>>();
        assert_eq!(list(&cut[at..]), list(&expected[5..]), "with the part {}", if part == 1 { "on" } else { "off" });
    }

    #[test]
    fn settings_become_constants() {
        let function: &[Instruction] = &[(op::LABEL, &[50]), DONE];
        for (part, mode, both, shade) in [(1, 2, true, 0x3f00_0000), (1, 1, false, 0x3eaa_aaab), (0, 2, false, 0x3eaa_aaab)] {
            let bool = |yes: bool| if yes { op::CONSTANT_TRUE } else { op::CONSTANT_FALSE };
            // In their places, under their names; all else is as it was.
            let expected: &[Instruction] = &[
                DECORATE_LOCATION,
                TYPE_BOOL,
                TYPE_FLOAT,
                (bool(part == 1), &[BOOL, PART]),
                (op::CONSTANT, &[INT, MODE, mode]),
                (op::CONSTANT, &[INT, TWO, 2]),
                HALF_IS,
                (op::CONSTANT, &[FLOAT, THIRD, 0x3eaa_aaab]),
                (bool(mode == 2), &[BOOL, MODE_IS_TWO]),
                (bool(both), &[BOOL, BOTH]),
                (op::CONSTANT, &[FLOAT, SHADE, shade]),
                FUNCTION,
                (op::LABEL, &[50]),
                DONE,
                END,
            ];
            assert_eq!(cut_to(function, part, mode).unwrap(), words(expected), "{part}, {mode}");
        }
    }

    #[test]
    fn one_side_of_an_if_on_a_setting_is_left() {
        // `v = part ? a : b`, where `a` takes another `if`.
        let function: &[Instruction] = &[
            (op::LABEL, &[50]),
            (op::SELECTION_MERGE, &[53, 0]),
            (op::BRANCH_CONDITIONAL, &[PART, 51, 52]),
            (op::LABEL, &[51]),
            (op::SELECTION_MERGE, &[55, 0]),
            (op::BRANCH_CONDITIONAL, &[X, 54, 55]),
            (op::LABEL, &[54]),
            (100, &[FLOAT, 60]),
            (op::BRANCH, &[55]),
            (op::LABEL, &[55]),
            (op::PHI, &[FLOAT, 61, HALF, 51, 60, 54]),
            (op::BRANCH, &[53]),
            (op::LABEL, &[52]),
            (101, &[FLOAT, 62]),
            (op::BRANCH, &[53]),
            (op::LABEL, &[53]),
            (op::PHI, &[FLOAT, 63, 61, 55, 62, 52]),
            DONE,
        ];
        let on = [&function[..1], &[(op::BRANCH, &[51])], &function[3..12], &[(op::LABEL, &[53]), (op::PHI, &[FLOAT, 63, 61, 55]), DONE]];
        assert_function(function, 1, &on.concat());
        let off = [&function[..1], &[(op::BRANCH, &[52])], &function[12..15], &[(op::LABEL, &[53]), (op::PHI, &[FLOAT, 63, 62, 52]), DONE]];
        assert_function(function, 0, &off.concat());
    }

    /// Without an `else`, control comes to the end from the `if` itself as well,
    /// and no longer does when the part is on, though the `if`'s block still runs.
    #[test]
    fn a_choice_forgets_the_ways_that_are_gone() {
        let function: &[Instruction] = &[
            (op::LABEL, &[50]),
            (op::SELECTION_MERGE, &[52, 0]),
            (op::BRANCH_CONDITIONAL, &[PART, 51, 52]),
            (op::LABEL, &[51]),
            (100, &[FLOAT, 60]),
            (op::BRANCH, &[52]),
            (op::LABEL, &[52]),
            (op::PHI, &[FLOAT, 61, HALF, 50, 60, 51]),
            DONE,
        ];
        let on = [&function[..1], &[(op::BRANCH, &[51])], &function[3..7], &[(op::PHI, &[FLOAT, 61, 60, 51]), DONE]];
        assert_function(function, 1, &on.concat());
        let off = [&function[..1], &[(op::BRANCH, &[52])], &function[6..7], &[(op::PHI, &[FLOAT, 61, HALF, 50]), DONE]];
        assert_function(function, 0, &off.concat());
    }

    /// `mediump float y = ...` or `precise float y = ...` within a part: how exact
    /// the value has to be is said at the beginning of the program, and nothing may
    /// be said there about what is gone. What the part only uses is still there, and
    /// so is what is said about it.
    #[test]
    fn what_is_said_about_a_value_goes_with_it() {
        const RELAXED: u32 = 0;
        const NO_CONTRACTION: u32 = 42;
        // 60 is computed before, 61 and block 51 are of the part, 62 and 52 of its `else`.
        let said: &[Instruction] = &[
            (op::NAME, &[60, 0x0061]),
            (op::NAME, &[61, 0x0062]),
            (op::NAME, &[52, 0x0063]),
            (op::DECORATE, &[60, RELAXED]),
            (op::DECORATE, &[61, RELAXED]),
            (op::DECORATE, &[62, NO_CONTRACTION]),
        ];
        let function: &[Instruction] = &[
            FUNCTION,
            (op::LABEL, &[50]),
            (100, &[FLOAT, 60]),
            (op::SELECTION_MERGE, &[53, 0]),
            (op::BRANCH_CONDITIONAL, &[PART, 51, 52]),
            (op::LABEL, &[51]),
            (100, &[FLOAT, 61]),
            // OpStore, and OpLine: from line 60, as it happens.
            (62, &[X, 60]),
            (8, &[X, 60, 1]),
            (op::BRANCH, &[53]),
            (op::LABEL, &[52]),
            (100, &[FLOAT, 62]),
            (op::BRANCH, &[53]),
            (op::LABEL, &[53]),
            DONE,
            END,
        ];
        let program = words(&[said, DECLARATIONS, function].concat());
        for (part, gone) in [(1, [52, 62]), (0, [51, 61])] {
            let mut room = vec![0; program.len()];
            let cut = cut(&program, &[part, 99, 99, 0], &mut room).unwrap();
            let begin: Vec<Instruction> = Instructions(&cut[5..]).take_while(|i| *i != DECORATE_LOCATION).collect();
            let expected: Vec<Instruction> = said.iter().copied().filter(|(_, words)| !gone.contains(&words[0])).collect();
            assert_eq!(begin, expected, "with the part {}", if part == 1 { "on" } else { "off" });
        }
    }

    /// An image that only one part reads is no longer asked for without that part,
    /// and nothing is said about it. Others stay, and so does what the next stage
    /// gets, used or not.
    #[test]
    fn a_variable_goes_with_the_only_code_that_reads_it() {
        const READS: Instruction = (61, &[FLOAT, 60, 30]); // OpLoad
        let declared: &[Instruction] = &[
            (op::NAME, &[30, 0x0061]),
            (op::NAME, &[31, 0x0062]),
            (op::DECORATE, &[30, 33, 1]),
            (op::DECORATE, &[31, 33, 2]),
            (op::DECORATE, &[32, 30, 0]),
            (op::VARIABLE, &[FLOAT, 30, 0]),
            (op::VARIABLE, &[FLOAT, 31, 9]),
            (op::VARIABLE, &[FLOAT, 32, INPUT]),
            (op::VARIABLE, &[FLOAT, 33, OUTPUT]),
        ];
        let function: &[Instruction] = &[
            FUNCTION,
            (op::LABEL, &[50]),
            (61, &[FLOAT, 61, 31]),
            (op::SELECTION_MERGE, &[52, 0]),
            (op::BRANCH_CONDITIONAL, &[PART, 51, 52]),
            (op::LABEL, &[51]),
            READS,
            (op::BRANCH, &[52]),
            (op::LABEL, &[52]),
            DONE,
            END,
        ];
        let program = words(&[DECLARATIONS, declared, function].concat());
        for part in [1, 0] {
            let mut room = vec![0; program.len()];
            let cut = cut(&program, &[part, 99, 99, 0], &mut room).unwrap();
            let whole: Vec<Instruction> = Instructions(&cut[5..]).collect();
            assert_eq!(whole.contains(&READS), part == 1);
            let left: Vec<Instruction> = whole.into_iter().filter(|i| declared.contains(i)).collect();
            let expected: Vec<Instruction> =
                declared.iter().copied().filter(|(op, words)| part == 1 || words[if *op == op::VARIABLE { 1 } else { 0 }] != 30).collect();
            assert_eq!(left, expected, "with the part {}", if part == 1 { "on" } else { "off" });
        }
        // A variable is as long as it says.
        let short = words(&[&[(op::VARIABLE, &[FLOAT, 30][..])][..], &function[..2], &[DONE, END]].concat());
        assert_eq!(cut(&short, &[], &mut vec![0; short.len()]), Err("an instruction of an impossible length"));
    }

    /// What one stage gives the next is in a list where the program begins. What only one part
    /// reads goes from there with that part, and nothing else that is in the list.
    #[test]
    fn an_input_goes_with_the_only_part_that_reads_it() {
        // The kind of the program, its function, its name, which ends with the first word that has a
        // zero at its end and is no list of ids, and that list.
        const BEGINS: Instruction = (op::ENTRY_POINT, &[4, 5, 0x6e69_616d, 30, 30, 31, 32]);
        const WITHOUT: Instruction = (op::ENTRY_POINT, &[4, 5, 0x6e69_616d, 30, 31, 32]);
        let declared: &[Instruction] = &[
            (op::DECORATE, &[30, 30, 1]),
            (op::DECORATE, &[31, 30, 2]),
            (op::VARIABLE, &[FLOAT, 30, INPUT]),
            (op::VARIABLE, &[FLOAT, 31, INPUT]),
            (op::VARIABLE, &[FLOAT, 32, INPUT]),
        ];
        let function: &[Instruction] = &[
            FUNCTION,
            (op::LABEL, &[50]),
            (op::LOAD, &[FLOAT, 60, 31]),
            (op::SELECTION_MERGE, &[52, 0]),
            (op::BRANCH_CONDITIONAL, &[PART, 51, 52]),
            (op::LABEL, &[51]),
            (op::LOAD, &[FLOAT, 61, 30]),
            (op::LOAD, &[FLOAT, 62, 31]),
            (op::BRANCH, &[52]),
            (op::LABEL, &[52]),
            DONE,
            END,
        ];
        let program = words(&[&[BEGINS], DECLARATIONS, declared, function].concat());
        for (part, begins, first) in [(1, BEGINS, 0), (0, WITHOUT, 1)] {
            let mut room = vec![0; program.len()];
            let cut = cut(&program, &[part, 99, 99, 0], &mut room).unwrap();
            let whole: Vec<Instruction> = Instructions(&cut[5..]).collect();
            assert_eq!(whole[0], begins, "with the part {part}");
            // (The first is what is said about the one that goes, and the third is that one.)
            let left: Vec<Instruction> = whole.into_iter().filter(|i| declared.contains(i)).collect();
            let expected: Vec<Instruction> = (first..5).filter(|n| part == 1 || *n != 2).map(|n| declared[n]).collect();
            assert_eq!(left, expected, "with the part {part}");
        }
        let nameless = words(&[&[(op::ENTRY_POINT, &[4, 5, 0x6e69_616d][..])][..], function].concat());
        assert_eq!(cut(&nameless, &[1], &mut vec![0; nameless.len()]), Err("a program without a name"));
    }

    /// Which part of a vector, or which function of GLSL: such numbers are as small as ids are. One
    /// that happens to be the id of an image does not keep that. But wherever a variable can stand
    /// it is found.
    #[test]
    fn a_number_that_looks_like_a_variable_does_not_keep_it() {
        const IMAGE: u32 = 30;
        const START: Instruction = (op::LABEL, &[50]);
        const DECLARED: Instruction = (op::VARIABLE, &[FLOAT, IMAGE, 0]);
        let is_kept = |function: &[Instruction]| {
            let program = words(&[DECLARATIONS, &[DECLARED, FUNCTION, START], function, &[END]].concat());
            let mut room = vec![0; program.len()];
            let cut = cut(&program, &[1, 99, 99, 0], &mut room).unwrap();
            let left: Vec<Instruction> = Instructions(&cut[5..]).collect();
            assert!(function.iter().all(|instruction| left.contains(instruction)), "the function is as it was");
            left.contains(&DECLARED)
        };
        let numbers: &[Instruction] = &[
            (op::EXT_INST, &[FLOAT, 60, 1, IMAGE, X]),
            (op::VARIABLE, &[FLOAT, 60, IMAGE]),
            // From memory that is aligned like that, and to it.
            (op::LOAD, &[FLOAT, 60, X, 2, IMAGE]),
            (op::STORE, &[X, HALF, 2, IMAGE]),
            (op::VECTOR_SHUFFLE, &[FLOAT, 60, X, X, 0, IMAGE]),
            (op::COMPOSITE_EXTRACT, &[FLOAT, 60, X, IMAGE]),
            (op::COMPOSITE_INSERT, &[FLOAT, 60, HALF, X, IMAGE]),
        ];
        for one in numbers {
            assert!(!is_kept(&[*one, DONE]), "{one:?}");
        }
        // A wish how to compile an `if`, or a loop, and a case of a switch.
        let after: &[Instruction] = &[(op::LABEL, &[51]), DONE];
        let of_a_choice = [&[(op::SELECTION_MERGE, &[51, IMAGE][..]), (op::BRANCH_CONDITIONAL, &[X, 51, 51])], after].concat();
        let of_a_loop = [&[(op::LOOP_MERGE, &[51, 50, IMAGE][..]), (op::BRANCH_CONDITIONAL, &[X, 50, 51])], after].concat();
        let of_a_switch = [&[(op::SELECTION_MERGE, &[51, 0][..]), (op::SWITCH, &[X, 51, IMAGE, 51])], after].concat();
        for function in [of_a_choice, of_a_loop, of_a_switch] {
            assert!(!is_kept(&function), "{function:?}");
        }

        let ids: &[Instruction] = &[
            (op::LOAD, &[FLOAT, 60, IMAGE]),
            (op::STORE, &[IMAGE, HALF]),
            // `modf`, which writes to its second argument. OpAccessChain, OpCopyMemory.
            (op::EXT_INST, &[FLOAT, 60, 1, 35, X, IMAGE]),
            // A pointer, which points there at first.
            (op::VARIABLE, &[FLOAT, 60, 7, IMAGE]),
            (65, &[FLOAT, 60, IMAGE, TWO]),
            (63, &[X, IMAGE]),
        ];
        for one in ids {
            assert!(is_kept(&[*one, DONE]), "{one:?}");
        }
    }

    /// `do { if (x) break; ... } while (part)`: begins again and again until `x`, or
    /// is no loop.
    #[test]
    fn a_loop_has_to_begin_again() {
        let function: &[Instruction] = &[
            (op::LABEL, &[50]),
            (op::BRANCH, &[51]),
            (op::LABEL, &[51]),
            (op::LOOP_MERGE, &[54, 53, 0]),
            (op::BRANCH, &[52]),
            (op::LABEL, &[52]),
            (op::SELECTION_MERGE, &[53, 0]),
            (op::BRANCH_CONDITIONAL, &[X, 54, 53]),
            (op::LABEL, &[53]),
            (op::BRANCH_CONDITIONAL, &[PART, 51, 54]),
            (op::LABEL, &[54]),
            DONE,
        ];
        assert_function(function, 1, &[&function[..9], &[(op::BRANCH, &[51])], &function[10..]].concat());
        assert_eq!(cut_to(function, 0, 0), Err("a loop that is never over or never begins again"));
        // All of it in one block.
        let once: &[Instruction] = &[
            function[0],
            function[1],
            function[2],
            (op::LOOP_MERGE, &[54, 51, 0]),
            (op::BRANCH_CONDITIONAL, &[X, 51, 54]),
            function[10],
            DONE,
        ];
        assert_function(once, 0, once);
    }

    /// A loop, and `glslc`'s way to leave a function early: a switch with one
    /// case, out of which an `if` may jump. As they were when they run, and gone
    /// with everything in them when they do not.
    #[test]
    fn loops_and_early_exits_stay_whole_or_go_whole() {
        let within: &[Instruction] = &[
            (op::LABEL, &[51]),
            (op::BRANCH, &[52]),
            (op::LABEL, &[52]),
            (op::PHI, &[INT, 60, TWO, 51, 61, 54]),
            (op::LOOP_MERGE, &[55, 54, 0]),
            (op::BRANCH_CONDITIONAL, &[X, 53, 55]),
            (op::LABEL, &[53]),
            (op::BRANCH, &[54]),
            (op::LABEL, &[54]),
            (100, &[INT, 61]),
            (op::BRANCH, &[52]),
            (op::LABEL, &[55]),
            (op::SELECTION_MERGE, &[59, 0]),
            (op::SWITCH, &[TWO, 56]),
            (op::LABEL, &[56]),
            (op::SELECTION_MERGE, &[58, 0]),
            (op::BRANCH_CONDITIONAL, &[X, 57, 58]),
            (op::LABEL, &[57]),
            (op::BRANCH, &[59]),
            (op::LABEL, &[58]),
            (op::BRANCH, &[59]),
            (op::LABEL, &[59]),
        ];
        let before: &[Instruction] = &[(op::LABEL, &[50]), (op::SELECTION_MERGE, &[70, 0]), (op::BRANCH_CONDITIONAL, &[PART, 51, 70])];
        let after: &[Instruction] = &[(op::BRANCH, &[70]), (op::LABEL, &[70]), DONE];
        let function = [before, within, after].concat();
        assert_function(&function, 1, &[&before[..1], &[(op::BRANCH, &[51])], within, after].concat());
        assert_function(&function, 0, &[&before[..1], &[(op::BRANCH, &[70])], &after[1..]].concat());
        // A switch with cases can go to any of them.
        let cases: &[Instruction] = &[
            (op::LABEL, &[50]),
            (op::SELECTION_MERGE, &[53, 0]),
            (op::SWITCH, &[X, 53, 1, 51, 2, 52]),
            (op::LABEL, &[51]),
            (op::BRANCH, &[53]),
            (op::LABEL, &[52]),
            (op::BRANCH, &[53]),
            (op::LABEL, &[53]),
            DONE,
        ];
        assert_function(cases, 0, cases);
    }

    #[test]
    fn what_it_does_not_understand_is_an_error() {
        let error = |function: &[Instruction]| cut_to(function, 1, 2).unwrap_err();
        let start: Instruction = (op::LABEL, &[50]);
        // `while (part)`
        let endless: &[Instruction] = &[
            start,
            (op::LOOP_MERGE, &[52, 51, 0]),
            (op::BRANCH_CONDITIONAL, &[PART, 51, 52]),
            (op::LABEL, &[51]),
            (op::BRANCH, &[50]),
            (op::LABEL, &[52]),
            DONE,
        ];
        assert_eq!(error(endless), "a setting that decides whether a loop runs");
        // The program ends within an `if`, or in the first round of a loop.
        let returns: &[Instruction] =
            &[start, (op::SELECTION_MERGE, &[52, 0]), (op::BRANCH_CONDITIONAL, &[X, 51, 51]), (op::LABEL, &[51]), DONE];
        assert_eq!(error(&[returns, &[(op::LABEL, &[52]), DONE]].concat()), "an `if` that is never over");
        for (over, again) in [(51, 52), (52, 51)] {
            let merge = [over, again, 0];
            let once: &[Instruction] =
                &[start, (op::LOOP_MERGE, &merge), (op::BRANCH, &[51]), (op::LABEL, &[51]), DONE, (op::LABEL, &[52]), DONE];
            assert_eq!(error(once), "a loop that is never over or never begins again");
        }
        assert_eq!(error(&[start, (op::BRANCH, &[77])]), "a branch to nowhere");
        // What follows an `if`, written down before its two sides. That is valid
        // until one of them is gone: then it stands before the only way to it.
        let sides: &[Instruction] = &[
            start,
            (op::SELECTION_MERGE, &[53, 0]),
            (op::BRANCH_CONDITIONAL, &[PART, 51, 52]),
            (op::LABEL, &[53]),
            DONE,
            (op::LABEL, &[51]),
            (op::BRANCH, &[53]),
            (op::LABEL, &[52]),
            (op::BRANCH, &[53]),
        ];
        assert_eq!(error(sides), "a block that stands before all that lead to it");
        // OpKill, OpUnreachable: no shader here uses them.
        for other in [252, 255] {
            assert_eq!(error(&[start, (other, &[])]), "a block that ends in a way `atlas_spirv` does not understand");
        }
        assert_eq!(error(&[start]), "a block that ends in a way `atlas_spirv` does not understand");
        assert_eq!(error(&[(100, &[]), start, DONE]), "an instruction outside of a block");
        assert_eq!(error(&[]), "not one function with a body");
        assert_eq!(error(&[start, DONE, END, FUNCTION, start, DONE]), "not one function with a body");
        let many: Vec<u32> = (100..=100 + MAX_BLOCKS as u32).collect();
        let blocks: Vec<Instruction> = many.chunks(1).flat_map(|label| [(op::LABEL, label), DONE]).collect();
        assert_eq!(error(&blocks), "more blocks than `atlas_spirv` has room for");
        assert!(cut_to(&blocks[2..], 1, 2).is_ok());
        let far = |id: u32| cut_to(&[start, DONE, (op::LABEL, &[id]), DONE], 1, 2).map(|_| ());
        assert_eq!(far(MAX_IDS as u32 - 1), Ok(()));
        assert_eq!(far(MAX_IDS as u32), Err("more ids than `atlas_spirv` has room for"));

        // Whole programs.
        let function = [FUNCTION, start, DONE, END];
        let error = |declarations: &[Instruction]| {
            let program = words(&[declarations, &function].concat());
            cut(&program, &[1], &mut vec![0; program.len()]).unwrap_err()
        };
        assert_eq!(error(DECLARATIONS), "a setting without a value", "there is one value, for setting 0");
        assert_eq!(error(&[(op::SPEC_CONSTANT, &[INT, MODE, 7])]), "a setting without a value", "and this one has no number");
        assert_eq!(error(&[(op::SPEC_CONSTANT_OP, &[BOOL, BOTH, op::LOGICAL_AND, X, X])]), "an operation on what is no constant");
        // OpIAdd in a constant, a composite of settings, and a setting of 64 bits.
        let double = (op::SPEC_CONSTANT, &[FLOAT, MODE, 0, 0x3ff0_0000][..]);
        for odd in [(op::SPEC_CONSTANT_OP, &[INT, BOTH, 128, TWO, TWO][..]), (51, &[INT, BOTH, TWO]), double] {
            assert_eq!(error(&[odd]), "a constant that `atlas_spirv` does not understand");
        }

        let program = words(&function);
        let mut room = vec![0; program.len()];
        assert_eq!(cut(&program, &[], &mut room), Ok(&program[..]), "nothing to settle, nothing to cut");
        assert_eq!(cut(&program, &[], &mut room[1..]), Err("no room for the program"));
        // From SPIR-V 1.4 on the entry point lists all variables, and more is different. Nobody has
        // tried whether what is cut out of such a program is one.
        let of_version = |version: u32| [&[MAGIC, version], &program[2..]].concat();
        assert!(cut(&of_version(0x0001_0300), &[], &mut room).is_ok());
        for (broken, why) in [
            (&of_version(0x0001_0400)[..], "SPIR-V that is newer than 1.3"),
            (&of_version(0x0002_0000), "SPIR-V that is newer than 1.3"),
            (&program[1..], "not SPIR-V"),
            (&program[..4], "not SPIR-V"),
            (&program[..5], "a program without a function"),
            (&program[..program.len() - 1], "a function without an end"),
            (&program[..program.len() - 4], "a function without an end"),
            (&program[..program.len() - 3], "an instruction of an impossible length"),
            (&[&program[..], &[0]].concat(), "an instruction of an impossible length"),
            (&words(&[(op::CONSTANT, &[INT]), FUNCTION, start, DONE, END]), "an instruction of an impossible length"),
            (&words(&[FUNCTION, start, (op::PHI, &[INT]), DONE, END]), "an instruction of an impossible length"),
            (&words(&[FUNCTION, (op::LABEL, &[]), DONE, END]), "an instruction of an impossible length"),
        ] {
            assert_eq!(cut(broken, &[], &mut room), Err(why));
        }
    }
}
