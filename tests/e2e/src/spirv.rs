//! A minimal SPIR-V reader that answers one question: which code of a shader
//! can run once some of its specialization constants are fixed?
//!
//! The answer comes from sparse conditional constant propagation: a branch
//! whose condition is known takes one side, any other branch takes all sides.
//! It is what a driver may assume when it compiles the pipeline, and it errs
//! in one direction only: code reported as unreachable can never run, while
//! code reported as reachable merely might.

use std::collections::{BTreeMap, BTreeSet};

/// The instructions (SPIR-V 1.x, section 3.49) this reader treats specially.
pub mod op {
    pub const UNDEF: u16 = 1;
    pub const NAME: u16 = 5;
    pub const EXT_INST_IMPORT: u16 = 11;
    pub const EXT_INST: u16 = 12;
    pub const ENTRY_POINT: u16 = 15;
    pub const TYPE_BOOL: u16 = 20;
    pub const TYPE_INT: u16 = 21;
    pub const TYPE_IMAGE: u16 = 25;
    pub const CONSTANT_TRUE: u16 = 41;
    pub const CONSTANT_FALSE: u16 = 42;
    pub const CONSTANT: u16 = 43;
    pub const CONSTANT_COMPOSITE: u16 = 44;
    pub const CONSTANT_NULL: u16 = 46;
    pub const SPEC_CONSTANT_TRUE: u16 = 48;
    pub const SPEC_CONSTANT_FALSE: u16 = 49;
    pub const SPEC_CONSTANT: u16 = 50;
    pub const SPEC_CONSTANT_COMPOSITE: u16 = 51;
    pub const SPEC_CONSTANT_OP: u16 = 52;
    pub const FUNCTION: u16 = 54;
    pub const FUNCTION_END: u16 = 56;
    pub const FUNCTION_CALL: u16 = 57;
    pub const VARIABLE: u16 = 59;
    pub const LOAD: u16 = 61;
    pub const STORE: u16 = 62;
    pub const ACCESS_CHAIN: u16 = 65;
    pub const DECORATE: u16 = 71;
    pub const VECTOR_SHUFFLE: u16 = 79;
    pub const COMPOSITE_EXTRACT: u16 = 81;
    pub const COMPOSITE_INSERT: u16 = 82;
    pub const IMAGE_SAMPLE_EXPLICIT_LOD: u16 = 88;
    pub const IMAGE_GATHER: u16 = 96;
    pub const IMAGE_READ: u16 = 98;
    pub const I_ADD: u16 = 128;
    pub const I_SUB: u16 = 130;
    pub const I_MUL: u16 = 132;
    pub const LOGICAL_EQUAL: u16 = 164;
    pub const LOGICAL_NOT_EQUAL: u16 = 165;
    pub const LOGICAL_OR: u16 = 166;
    pub const LOGICAL_AND: u16 = 167;
    pub const LOGICAL_NOT: u16 = 168;
    pub const SELECT: u16 = 169;
    pub const I_EQUAL: u16 = 170;
    pub const I_NOT_EQUAL: u16 = 171;
    pub const U_GREATER_THAN: u16 = 172;
    pub const S_GREATER_THAN: u16 = 173;
    pub const U_GREATER_THAN_EQUAL: u16 = 174;
    pub const S_GREATER_THAN_EQUAL: u16 = 175;
    pub const U_LESS_THAN: u16 = 176;
    pub const S_LESS_THAN: u16 = 177;
    pub const U_LESS_THAN_EQUAL: u16 = 178;
    pub const S_LESS_THAN_EQUAL: u16 = 179;
    pub const PHI: u16 = 245;
    pub const LOOP_MERGE: u16 = 246;
    pub const SELECTION_MERGE: u16 = 247;
    pub const LABEL: u16 = 248;
    pub const BRANCH: u16 = 249;
    pub const BRANCH_CONDITIONAL: u16 = 250;
    pub const SWITCH: u16 = 251;
    pub const KILL: u16 = 252;
    pub const RETURN: u16 = 253;
    pub const RETURN_VALUE: u16 = 254;
    pub const UNREACHABLE: u16 = 255;
    pub const TERMINATE_INVOCATION: u16 = 4416;
}

/// Instructions of the GLSL.std.450 set that the tests look for.
pub mod glsl {
    pub const ROUND: u32 = 1;
    pub const ROUND_EVEN: u32 = 2;
    pub const FLOOR: u32 = 8;
    pub const FRACT: u32 = 10;
    pub const SIN: u32 = 13;
    pub const COS: u32 = 14;
    pub const ASIN: u32 = 16;
    pub const ACOS: u32 = 17;
    pub const ATAN: u32 = 18;
    pub const ATAN2: u32 = 25;
    pub const POW: u32 = 26;
    pub const EXP: u32 = 27;
    pub const EXP2: u32 = 29;
    pub const LOG2: u32 = 30;
    pub const SMOOTH_STEP: u32 = 49;
    pub const PACK_SNORM_4X8: u32 = 54;
    pub const PACK_UNORM_4X8: u32 = 55;
    pub const UNPACK_SNORM_4X8: u32 = 63;
    pub const UNPACK_UNORM_4X8: u32 = 64;
    pub const CROSS: u32 = 68;
}

const DECORATION_SPEC_ID: u32 = 1;

#[derive(Clone, Debug)]
struct Instruction {
    op: u16,
    /// The words after the first.
    words: Vec<u32>,
}

impl Instruction {
    fn word(&self, i: usize) -> Result<u32, String> {
        self.words.get(i).copied().ok_or_else(|| format!("instruction {} is truncated", self.op))
    }

    /// The ids this instruction reads or names. Literals are left out where
    /// the reader knows the layout; elsewhere every word counts, which can
    /// only make more code look like a user of a constant.
    fn ids(&self) -> Vec<u32> {
        let w = &self.words;
        let take = |n: usize| w[..n.min(w.len())].to_vec();
        match self.op {
            op::EXT_INST => [take(3), w.get(4..).unwrap_or_default().to_vec()].concat(),
            op::LOAD | op::COMPOSITE_EXTRACT | op::BRANCH_CONDITIONAL => take(3),
            op::VECTOR_SHUFFLE | op::COMPOSITE_INSERT => take(4),
            op::STORE | op::LOOP_MERGE => take(2),
            op::SELECTION_MERGE | op::SWITCH => take(1),
            _ => w.clone(),
        }
    }
}

#[derive(Clone, Debug)]
struct Block {
    label: u32,
    /// The last one is the terminator.
    instructions: Vec<Instruction>,
}

/// What is known about a value while propagating: nothing yet, one value for
/// every execution, or that it varies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Known {
    Unseen,
    Value(u32),
    Varies,
}

impl Known {
    fn meet(self, other: Self) -> Self {
        match (self, other) {
            (Known::Unseen, x) | (x, Known::Unseen) => x,
            (Known::Value(a), Known::Value(b)) if a == b => self,
            _ => Known::Varies,
        }
    }
}

#[derive(Debug)]
pub struct Module {
    glsl: Option<u32>,
    entry: u32,
    /// Module-scope constants, in order: a constant only uses earlier ones.
    constants: Vec<Instruction>,
    /// `SpecId` by constant.
    spec_ids: BTreeMap<u32, u32>,
    /// 32-bit integers and booleans: the types whose values are followed.
    scalars: BTreeSet<u32>,
    bools: BTreeSet<u32>,
    /// Blocks by function; the first is the function's entry.
    functions: BTreeMap<u32, Vec<Block>>,
}

impl Module {
    pub fn parse(words: &[u32]) -> Result<Self, String> {
        if words.len() < 5 || words[0] != 0x0723_0203 {
            return Err("not a SPIR-V module".into());
        }
        if words[1] >> 16 != 1 {
            return Err(format!("SPIR-V version 0x{:08x} is not 1.x", words[1]));
        }
        let mut m = Module {
            glsl: None,
            entry: 0,
            constants: Vec::new(),
            spec_ids: BTreeMap::new(),
            scalars: BTreeSet::new(),
            bools: BTreeSet::new(),
            functions: BTreeMap::new(),
        };
        let mut entries = 0;
        let mut function: Option<(u32, Vec<Block>)> = None;
        let mut block: Option<Block> = None;
        let mut at = 5;
        while at < words.len() {
            let (len, op) = ((words[at] >> 16) as usize, words[at] as u16);
            if len == 0 || at + len > words.len() {
                return Err(format!("instruction {op} at word {at} has an impossible length of {len}"));
            }
            let i = Instruction { op, words: words[at + 1..at + len].to_vec() };
            at += len;
            match op {
                op::EXT_INST_IMPORT if i.words.get(1..) == Some(&string_words("GLSL.std.450")[..]) => m.glsl = Some(i.word(0)?),
                op::ENTRY_POINT => (entries, m.entry) = (entries + 1, i.word(1)?),
                op::DECORATE if i.word(1)? == DECORATION_SPEC_ID => {
                    m.spec_ids.insert(i.word(0)?, i.word(2)?);
                }
                op::TYPE_BOOL => {
                    m.bools.insert(i.word(0)?);
                    m.scalars.insert(i.word(0)?);
                }
                op::TYPE_INT if i.word(1)? == 32 => {
                    m.scalars.insert(i.word(0)?);
                }
                op::CONSTANT_TRUE..=op::SPEC_CONSTANT_OP if function.is_none() => m.constants.push(i),
                op::FUNCTION => {
                    if function.is_some() {
                        return Err("a function starts inside a function".into());
                    }
                    function = Some((i.word(1)?, Vec::new()));
                }
                op::FUNCTION_END => {
                    if let Some(open) = &block {
                        return Err(format!("block %{} has no terminator this reader knows", open.label));
                    }
                    let (id, blocks) = function.take().ok_or("a function ends that never started")?;
                    m.functions.insert(id, blocks);
                }
                op::LABEL => {
                    if let Some(open) = &block {
                        return Err(format!("block %{} has no terminator this reader knows", open.label));
                    }
                    block = Some(Block { label: i.word(0)?, instructions: Vec::new() });
                }
                _ => {
                    let Some(open) = &mut block else { continue };
                    open.instructions.push(i);
                    let ends = matches!(op, op::BRANCH..=op::UNREACHABLE | op::TERMINATE_INVOCATION);
                    if ends {
                        let blocks = &mut function.as_mut().ok_or("a block outside of a function")?.1;
                        blocks.extend(block.take());
                    }
                }
            }
        }
        if function.is_some() {
            return Err("the last function never ends".into());
        }
        if entries != 1 {
            return Err(format!("{entries} entry points, expected one"));
        }
        if !m.functions.get(&m.entry).is_some_and(|b| !b.is_empty()) {
            return Err("the entry point has no body".into());
        }
        Ok(m)
    }

    /// The `SpecId`s of all specialization constants.
    pub fn settings(&self) -> BTreeSet<u32> {
        self.spec_ids.values().copied().collect()
    }

    /// Every block, whether it can run or not: (function, label).
    pub fn blocks(&self) -> BTreeSet<(u32, u32)> {
        self.functions.iter().flat_map(|(&f, blocks)| blocks.iter().map(move |b| (f, b.label))).collect()
    }

    /// The `SpecId`s of the boolean specialization constants.
    pub fn switches(&self) -> BTreeSet<u32> {
        let booleans = self.constants.iter().filter(|c| matches!(c.op, op::SPEC_CONSTANT_TRUE | op::SPEC_CONSTANT_FALSE));
        booleans.filter_map(|c| self.spec_ids.get(c.words.get(1)?).copied()).collect()
    }

    /// The code that can run when the specialization constants in `fixed`
    /// (`SpecId`, value) have these values, whatever the others are.
    pub fn reachable(&self, fixed: &[(u32, u32)]) -> Result<Reachable<'_>, String> {
        for (id, _) in fixed {
            if !self.spec_ids.values().any(|s| s == id) {
                return Err(format!("the module has no specialization constant {id}"));
            }
        }
        let mut values = self.constant_values(fixed)?;
        // Results of instructions that are evaluated start as "unseen"; any
        // other id that is not a known constant varies.
        let mut blocks: BTreeSet<(u32, u32)> = BTreeSet::new();
        let mut edges: BTreeSet<(u32, u32)> = BTreeSet::new();
        for i in self.functions.values().flatten().flat_map(|b| &b.instructions).filter(|i| self.is_evaluated(i)) {
            values.insert(i.word(1)?, Known::Unseen);
        }
        blocks.insert((self.entry, self.functions[&self.entry][0].label));
        // Facts only ever move from unseen to known to varying, and code from
        // unreachable to reachable, so this ends.
        loop {
            let before = (values.clone(), blocks.len(), edges.len());
            for (&function, body) in &self.functions {
                for b in body {
                    if !blocks.contains(&(function, b.label)) {
                        continue;
                    }
                    for i in &b.instructions {
                        if self.is_evaluated(i) {
                            let found = self.evaluate(i, b.label, &values, &edges)?;
                            let old = values[&i.words[1]];
                            values.insert(i.words[1], old.meet(found));
                        } else if i.op == op::FUNCTION_CALL {
                            let callee = i.word(2)?;
                            let body = self.functions.get(&callee).filter(|b| !b.is_empty());
                            blocks.insert((callee, body.ok_or_else(|| format!("call of %{callee}, which has no body"))?[0].label));
                        }
                    }
                    for next in successors(b, &values)? {
                        if !body.iter().any(|b| b.label == next) {
                            return Err(format!("block %{} branches to %{next}, which is not in its function", b.label));
                        }
                        edges.insert((b.label, next));
                        blocks.insert((function, next));
                    }
                }
            }
            if before == (values.clone(), blocks.len(), edges.len()) {
                break;
            }
        }
        // A reachable block that leads nowhere would mean that a condition was
        // never computed: a gap in this reader, not a fact about the shader.
        for (_, b) in self.blocks_in(&blocks) {
            if successors(b, &values)?.is_empty() && matches!(b.terminator(), op::BRANCH | op::BRANCH_CONDITIONAL | op::SWITCH) {
                return Err(format!("the branch at the end of block %{} was never decided", b.label));
            }
        }
        Ok(Reachable { module: self, blocks, edges })
    }

    fn blocks_in<'a>(&'a self, set: &'a BTreeSet<(u32, u32)>) -> impl Iterator<Item = (u32, &'a Block)> {
        let all = self.functions.iter().flat_map(|(&f, blocks)| blocks.iter().map(move |b| (f, b)));
        all.filter(|(f, b)| set.contains(&(*f, b.label)))
    }

    /// Whether the value of this instruction is followed.
    fn is_evaluated(&self, i: &Instruction) -> bool {
        let computes = matches!(i.op, op::PHI | op::I_ADD | op::I_SUB | op::I_MUL | op::LOGICAL_EQUAL..=op::S_LESS_THAN_EQUAL);
        computes && i.words.len() >= 2 && self.scalars.contains(&i.words[0])
    }

    fn constant_values(&self, fixed: &[(u32, u32)]) -> Result<BTreeMap<u32, Known>, String> {
        let mut values = BTreeMap::new();
        for i in &self.constants {
            let (ty, id) = (i.word(0)?, i.word(1)?);
            if !self.scalars.contains(&ty) {
                continue;
            }
            let value = match i.op {
                op::CONSTANT_TRUE => Known::Value(1),
                op::CONSTANT_FALSE => Known::Value(0),
                op::CONSTANT => Known::Value(i.word(2)?),
                op::SPEC_CONSTANT_TRUE | op::SPEC_CONSTANT_FALSE | op::SPEC_CONSTANT => {
                    let spec_id = self.spec_ids.get(&id);
                    fixed.iter().find(|(s, _)| Some(s) == spec_id).map_or(Known::Varies, |&(_, v)| Known::Value(v))
                }
                op::SPEC_CONSTANT_OP => {
                    let inner = u16::try_from(i.word(2)?).map_err(|_| "malformed OpSpecConstantOp")?;
                    let operands: Vec<Known> = i.words[3..].iter().map(|id| *values.get(id).unwrap_or(&Known::Varies)).collect();
                    match compute(inner, &operands) {
                        Some(v) => v,
                        // An unknown integer is merely unknown; an unknown
                        // condition may be what switches a part off.
                        None if self.bools.contains(&ty) => {
                            return Err(format!(
                                "boolean constant %{id} is computed by operation {inner}, which this reader does not know"
                            ));
                        }
                        None => Known::Varies,
                    }
                }
                _ => Known::Varies,
            };
            values.insert(id, value);
        }
        Ok(values)
    }

    fn evaluate(&self, i: &Instruction, block: u32, values: &BTreeMap<u32, Known>, edges: &BTreeSet<(u32, u32)>) -> Result<Known, String> {
        let value = |id: u32| *values.get(&id).unwrap_or(&Known::Varies);
        if i.op == op::PHI {
            // Only values that arrive over an edge that can be taken count.
            let arriving = i.words[2..].chunks_exact(2).filter(|c| edges.contains(&(c[1], block)));
            return Ok(arriving.fold(Known::Unseen, |known, c| known.meet(value(c[0]))));
        }
        let operands: Vec<Known> = i.words[2..].iter().map(|&id| value(id)).collect();
        Ok(compute(i.op, &operands).unwrap_or(Known::Varies))
    }
}

impl Block {
    fn terminator(&self) -> u16 {
        self.instructions.last().map_or(0, |i| i.op)
    }
}

/// The value of an operation on 32-bit integers and booleans; `None` for an
/// operation this reader does not know.
fn compute(op: u16, operands: &[Known]) -> Option<Known> {
    use Known::{Unseen, Value, Varies};
    fn signed(v: u32) -> i32 {
        v as i32
    }
    match (op, operands) {
        (op::LOGICAL_AND, [Value(0), _] | [_, Value(0)]) => return Some(Value(0)),
        (op::LOGICAL_OR, [Value(1), _] | [_, Value(1)]) => return Some(Value(1)),
        (op::SELECT, [Value(c), a, b]) => return Some(if *c != 0 { *a } else { *b }),
        (op::SELECT, [Varies, a, b]) => return Some(a.meet(*b)),
        _ => {}
    }
    let binary = |f: fn(u32, u32) -> u32| match operands {
        [Value(a), Value(b)] => Some(Value(f(*a, *b))),
        [Unseen, _] | [_, Unseen] => Some(Unseen),
        [_, _] => Some(Varies),
        _ => None,
    };
    match op {
        op::LOGICAL_NOT => match operands {
            [Value(a)] => Some(Value(u32::from(*a == 0))),
            [other] => Some(*other),
            _ => None,
        },
        op::SELECT if operands.len() == 3 => Some(Unseen),
        op::I_ADD => binary(u32::wrapping_add),
        op::I_SUB => binary(u32::wrapping_sub),
        op::I_MUL => binary(u32::wrapping_mul),
        op::LOGICAL_AND => binary(|a, b| a & b),
        op::LOGICAL_OR => binary(|a, b| a | b),
        op::LOGICAL_EQUAL | op::I_EQUAL => binary(|a, b| u32::from(a == b)),
        op::LOGICAL_NOT_EQUAL | op::I_NOT_EQUAL => binary(|a, b| u32::from(a != b)),
        op::U_GREATER_THAN => binary(|a, b| u32::from(a > b)),
        op::U_GREATER_THAN_EQUAL => binary(|a, b| u32::from(a >= b)),
        op::U_LESS_THAN => binary(|a, b| u32::from(a < b)),
        op::U_LESS_THAN_EQUAL => binary(|a, b| u32::from(a <= b)),
        op::S_GREATER_THAN => binary(|a, b| u32::from(signed(a) > signed(b))),
        op::S_GREATER_THAN_EQUAL => binary(|a, b| u32::from(signed(a) >= signed(b))),
        op::S_LESS_THAN => binary(|a, b| u32::from(signed(a) < signed(b))),
        op::S_LESS_THAN_EQUAL => binary(|a, b| u32::from(signed(a) <= signed(b))),
        _ => None,
    }
}

/// The blocks control can go to from the end of `b`; none after a return, or
/// while the condition is still unseen.
fn successors(b: &Block, values: &BTreeMap<u32, Known>) -> Result<Vec<u32>, String> {
    let Some(end) = b.instructions.last() else { return Err(format!("block %{} is empty", b.label)) };
    let value = |id: u32| *values.get(&id).unwrap_or(&Known::Varies);
    Ok(match end.op {
        op::BRANCH => vec![end.word(0)?],
        op::BRANCH_CONDITIONAL => match value(end.word(0)?) {
            Known::Unseen => vec![],
            Known::Value(0) => vec![end.word(2)?],
            Known::Value(_) => vec![end.word(1)?],
            Known::Varies => vec![end.word(1)?, end.word(2)?],
        },
        op::SWITCH => {
            let default = end.word(1)?;
            let cases = || end.words[2..].chunks_exact(2).map(|c| (c[0], c[1]));
            match value(end.word(0)?) {
                Known::Unseen => vec![],
                Known::Value(v) => vec![cases().find(|(literal, _)| *literal == v).map_or(default, |(_, label)| label)],
                Known::Varies => cases().map(|(_, label)| label).chain([default]).collect(),
            }
        }
        op::KILL | op::RETURN | op::RETURN_VALUE | op::UNREACHABLE | op::TERMINATE_INVOCATION => vec![],
        other => return Err(format!("block %{} ends with instruction {other}, which this reader does not know", b.label)),
    })
}

/// A literal string as SPIR-V words: UTF-8, zero-terminated, little-endian.
fn string_words(s: &str) -> Vec<u32> {
    let mut bytes = s.as_bytes().to_vec();
    bytes.resize(s.len() / 4 * 4 + 4, 0);
    bytes.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// The part of a module that can run.
#[derive(Debug)]
pub struct Reachable<'m> {
    module: &'m Module,
    /// (function, label)
    blocks: BTreeSet<(u32, u32)>,
    /// (from, to), by label
    edges: BTreeSet<(u32, u32)>,
}

impl Reachable<'_> {
    pub fn blocks(&self) -> &BTreeSet<(u32, u32)> {
        &self.blocks
    }

    /// How many instructions that do work can run: labels, branches, merge
    /// points and the choice of a value by where control came from are not
    /// counted. A part that is off leaves a few of those behind, on constants,
    /// and nothing else.
    pub fn instructions(&self) -> usize {
        // OpPhi, OpLoopMerge, OpSelectionMerge, OpLabel, OpBranch,
        // OpBranchConditional, OpSwitch
        const STRUCTURE: [u16; 7] = [245, 246, 247, 248, 249, 250, 251];
        let instructions = self.module.blocks_in(&self.blocks).flat_map(|(_, b)| &b.instructions);
        instructions.filter(|i| !STRUCTURE.contains(&i.op)).count()
    }

    /// How many loops can run.
    pub fn loops(&self) -> usize {
        const LOOP_MERGE: u16 = 246;
        let instructions = self.module.blocks_in(&self.blocks).flat_map(|(_, b)| &b.instructions);
        instructions.filter(|i| i.op == LOOP_MERGE).count()
    }

    /// How many reachable instructions call this GLSL.std.450 function.
    pub fn count_glsl(&self, function: u32) -> usize {
        let instructions = self.module.blocks_in(&self.blocks).flat_map(|(_, b)| &b.instructions);
        instructions
            .filter(|i| i.op == op::EXT_INST && i.words.get(2).copied() == self.module.glsl && i.words.get(3) == Some(&function))
            .count()
    }

    /// Whether reachable code reads the specialization constant with this
    /// `SpecId`, directly or through a constant computed from it.
    pub fn reads_constant(&self, spec_id: u32) -> bool {
        let mut derived: BTreeSet<u32> = self.module.spec_ids.iter().filter(|(_, s)| **s == spec_id).map(|(id, _)| *id).collect();
        for c in self.module.constants.iter().filter(|c| matches!(c.op, op::SPEC_CONSTANT_OP | op::SPEC_CONSTANT_COMPOSITE)) {
            if c.words[2..].iter().any(|id| derived.contains(id)) {
                derived.insert(c.words[1]);
            }
        }
        self.module.blocks_in(&self.blocks).any(|(_, b)| {
            b.instructions.iter().any(|i| match i.op {
                // A value that arrives from code that cannot run is not read.
                op::PHI => i.words[2..].chunks_exact(2).any(|c| derived.contains(&c[0]) && self.edges.contains(&(c[1], b.label))),
                _ => i.ids().iter().any(|id| derived.contains(id)),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ids of the fixture module.
    const GLSL: u32 = 1;
    const MAIN: u32 = 2;
    const VOID: u32 = 3;
    const FN: u32 = 4;
    const BOOL: u32 = 5;
    const INT: u32 = 6;
    const FLOAT: u32 = 7;
    const PART: u32 = 10; // bool, SpecId 0
    const MODE: u32 = 11; // int, SpecId 7
    const NOT_PART: u32 = 12;
    const MODE_IS_1: u32 = 13;
    const ONE: u32 = 14;
    const FALSE: u32 = 15;
    const TRUE: u32 = 16;
    const ZERO: u32 = 17;
    const HALF: u32 = 18;

    type Op<'a> = (u16, &'a [u32]);

    fn words(instructions: &[Op]) -> Vec<u32> {
        instructions.iter().flat_map(|(op, w)| [&[(w.len() as u32 + 1) << 16 | *op as u32], *w].concat()).collect()
    }

    /// A fragment shader whose functions are `functions`.
    fn module(functions: &[Op]) -> Vec<u32> {
        let head = [0x0723_0203, 0x0001_0300, 0, 1000, 0];
        let import = [&[GLSL], &string_words("GLSL.std.450")[..]].concat();
        let entry = [&[4, MAIN], &string_words("main")[..]].concat();
        let types: &[Op] = &[
            (op::EXT_INST_IMPORT, &import),
            (op::ENTRY_POINT, &entry),
            (op::DECORATE, &[PART, 1, 0]),
            (op::DECORATE, &[MODE, 1, 7]),
            (19, &[VOID]),
            (33, &[FN, VOID]),
            (op::TYPE_BOOL, &[BOOL]),
            (op::TYPE_INT, &[INT, 32, 1]),
            (22, &[FLOAT, 32]),
            (op::SPEC_CONSTANT_TRUE, &[BOOL, PART]),
            (op::SPEC_CONSTANT, &[INT, MODE, 5]),
            (op::CONSTANT, &[INT, ONE, 1]),
            (op::CONSTANT, &[INT, ZERO, 0]),
            (op::CONSTANT, &[FLOAT, HALF, 0x3f00_0000]),
            (op::CONSTANT_FALSE, &[BOOL, FALSE]),
            (op::CONSTANT_TRUE, &[BOOL, TRUE]),
            (op::SPEC_CONSTANT_OP, &[BOOL, NOT_PART, op::LOGICAL_NOT as u32, PART]),
            (op::SPEC_CONSTANT_OP, &[BOOL, MODE_IS_1, op::I_EQUAL as u32, MODE, ONE]),
        ];
        [&head[..], &words(types), &words(functions)].concat()
    }

    const START: Op = (op::FUNCTION, &[VOID, MAIN, 0, FN]);
    const EXP_HALF: Op = (op::EXT_INST, &[FLOAT, 90, GLSL, glsl::EXP, HALF]);
    const DONE: Op = (op::RETURN, &[]);
    const END: Op = (op::FUNCTION_END, &[]);

    /// `<before>; if (condition) { exp(0.5); } return;`, `before` starting in
    /// block 20: is the exponential reachable?
    fn runs(before: &[Op], condition: u32, fixed: &[(u32, u32)]) -> bool {
        let branch = [condition, 31, 32];
        let rest: &[Op] = &[
            (op::SELECTION_MERGE, &[32, 0]),
            (op::BRANCH_CONDITIONAL, &branch),
            (op::LABEL, &[31]),
            EXP_HALF,
            (op::BRANCH, &[32]),
            (op::LABEL, &[32]),
            DONE,
            END,
        ];
        let words = module(&[&[START, (op::LABEL, &[20])], before, rest].concat());
        Module::parse(&words).unwrap().reachable(fixed).unwrap().count_glsl(glsl::EXP) == 1
    }

    #[test]
    fn a_fixed_condition_takes_one_side() {
        for (condition, runs_when_on) in [(PART, true), (NOT_PART, false)] {
            assert_eq!(runs(&[], condition, &[(0, 1)]), runs_when_on);
            assert_eq!(runs(&[], condition, &[(0, 0)]), !runs_when_on);
            assert!(runs(&[], condition, &[]), "without a value either side may run");
        }
        assert!(runs(&[], MODE_IS_1, &[(7, 1)]) && !runs(&[], MODE_IS_1, &[(7, 2)]) && runs(&[], MODE_IS_1, &[(0, 0)]));
        // The same, computed inside the function.
        let not: &[Op] = &[(op::LOGICAL_NOT, &[BOOL, 40, PART])];
        assert!(!runs(not, 40, &[(0, 1)]) && runs(not, 40, &[(0, 0)]));
        // `part && x` can only run with the part; `part || x` can always.
        let x: Op = (op::UNDEF, &[BOOL, 41]);
        let and: &[Op] = &[x, (op::LOGICAL_AND, &[BOOL, 42, 41, PART])];
        assert!(!runs(and, 42, &[(0, 0)]) && runs(and, 42, &[(0, 1)]));
        let or: &[Op] = &[x, (op::LOGICAL_OR, &[BOOL, 42, PART, 41])];
        assert!(runs(or, 42, &[(0, 0)]) && runs(or, 42, &[(0, 1)]));
    }

    #[test]
    fn short_circuits_are_followed_through_phi() {
        // glslang's `if (part && x)`: x is evaluated in block 21 only if `part`.
        let and: &[Op] = &[
            (op::SELECTION_MERGE, &[22, 0]),
            (op::BRANCH_CONDITIONAL, &[PART, 21, 22]),
            (op::LABEL, &[21]),
            (op::UNDEF, &[BOOL, 41]),
            (op::BRANCH, &[22]),
            (op::LABEL, &[22]),
            (op::PHI, &[BOOL, 42, PART, 20, 41, 21]),
        ];
        assert!(!runs(and, 42, &[(0, 0)]) && runs(and, 42, &[(0, 1)]));
        // `if (part || x)`: x is evaluated only if not `part`, and then decides
        // at run time. This is the reviewer's mutant.
        let or: &[Op] = &[
            (op::LOGICAL_NOT, &[BOOL, 40, PART]),
            (op::SELECTION_MERGE, &[22, 0]),
            (op::BRANCH_CONDITIONAL, &[40, 21, 22]),
            (op::LABEL, &[21]),
            (op::UNDEF, &[BOOL, 41]),
            (op::BRANCH, &[22]),
            (op::LABEL, &[22]),
            (op::PHI, &[BOOL, 42, PART, 20, 41, 21]),
        ];
        assert!(runs(or, 42, &[(0, 0)]) && runs(or, 42, &[(0, 1)]));
    }

    #[test]
    fn loops_calls_and_switches_are_followed() {
        // main: for (i = 0; i < 1; ++i) {} then switch (mode) { case 1: helper(); }
        let functions: &[Op] = &[
            START,
            (op::LABEL, &[20]),
            (op::BRANCH, &[21]),
            (op::LABEL, &[21]),
            (op::PHI, &[INT, 50, ZERO, 20, 51, 22]),
            (op::S_LESS_THAN, &[BOOL, 52, 50, ONE]),
            (op::LOOP_MERGE, &[23, 22, 0]),
            (op::BRANCH_CONDITIONAL, &[52, 22, 23]),
            (op::LABEL, &[22]),
            (op::I_ADD, &[INT, 51, 50, ONE]),
            (op::BRANCH, &[21]),
            (op::LABEL, &[23]),
            (op::SELECTION_MERGE, &[25, 0]),
            (op::SWITCH, &[MODE, 25, 1, 24]),
            (op::LABEL, &[24]),
            (op::FUNCTION_CALL, &[VOID, 60, 70]),
            (op::BRANCH, &[25]),
            (op::LABEL, &[25]),
            DONE,
            END,
            (op::FUNCTION, &[VOID, 70, 0, FN]),
            (op::LABEL, &[71]),
            EXP_HALF,
            DONE,
            END,
        ];
        let words = module(functions);
        let m = Module::parse(&words).unwrap();
        let labels = |fixed: &[(u32, u32)]| m.reachable(fixed).unwrap().blocks().iter().map(|(_, l)| *l).collect::<Vec<_>>();
        assert_eq!(labels(&[(7, 1)]), [20, 21, 22, 23, 24, 25, 71]);
        assert_eq!(labels(&[(7, 2)]), [20, 21, 22, 23, 25]);
        assert_eq!(labels(&[]), [20, 21, 22, 23, 24, 25, 71]);
        assert_eq!(m.reachable(&[(7, 2)]).unwrap().count_glsl(glsl::EXP), 0);
        assert!(m.reachable(&[(7, 2)]).unwrap().reads_constant(7), "the switch itself reads it");
        assert!(!m.reachable(&[]).unwrap().reads_constant(0));
        assert_eq!(m.switches(), BTreeSet::from([0]));
    }

    #[test]
    fn unknown_shapes_are_errors() {
        let error = |words: &[u32]| Module::parse(words).map(|m| m.reachable(&[(0, 0)]).map(|_| ())).unwrap_or_else(Err).unwrap_err();
        let fine: &[Op] = &[START, (op::LABEL, &[20]), DONE, END];
        assert!(Module::parse(&module(fine)).unwrap().reachable(&[(0, 0)]).is_ok());
        assert!(Module::parse(&module(fine)).unwrap().reachable(&[(3, 0)]).unwrap_err().contains("no specialization constant 3"));
        assert!(error(&[1, 2, 3, 4, 5]).contains("not a SPIR-V module"));
        assert!(error(&module(&[])).contains("no body"));
        let cut = module(fine);
        assert!(error(&cut[..cut.len() - 1]).contains("never ends"));
        // OpEmitMeshTasksEXT, a terminator this reader does not know.
        assert!(error(&module(&[START, (op::LABEL, &[20]), (5294, &[ONE, ONE, ONE]), END])).contains("no terminator"));
        assert!(error(&module(&[START, (op::LABEL, &[20]), (op::BRANCH, &[99]), END])).contains("not in its function"));
        assert!(error(&module(&[START, (op::LABEL, &[20]), (op::FUNCTION_CALL, &[VOID, 60, 70]), DONE, END])).contains("no body"));
        // A condition frozen by an operation the reader cannot compute (FOrdEqual).
        let odd = module(&[&[(op::SPEC_CONSTANT_OP, &[BOOL, 80, 180, HALF, HALF][..])], fine].concat());
        assert!(error(&odd).contains("operation 180"));
    }
}
