//! How many numbers of 32 bits a program of the GPU has to keep at a time, counted on its SPIR-V. That
//! takes neither a driver nor a GPU.
//!
//! A GPU keeps them in registers, and it has few: Arm's have 64 for a pixel or a corner, or 32 for each of two
//! that they work on side by side. What does not fit goes to memory and comes back, and that takes far longer
//! than to calculate (docs/PHONES.md).
//!
//! The instructions are taken in the order in which they stand. A number is alive from where it is made to
//! where it is needed for the last time, and what counts is the place where most of them are:
//!
//! - Every part of a vector is a number by itself. One that nobody needs is none.
//! - A copy of a number is that number. So is what a choice leaves behind when only one of its sides is there.
//! - A constant is not kept, nor is what stands in push constants: a GPU reads them where they are.
//! - An array is kept as a whole if the program works out which entry it wants, from where something is
//!   written into it to where it is asked for the last time.
//! - What was made before a loop and is needed in it is alive all the way round.
//! - A number that need not be exact (`mediump`) is half of one: GPUs put two into a register.
//! - What was written into a buffer, or handed on to the next stage, is gone.
//!
//! Compilers for Arm's GPUs make two programs of one for corners, and each has only what it needs ([`Half`]).
//!
//! It is an estimate. A compiler can do better, by putting instructions into another order, or by working
//! something out twice instead of keeping it. And it can do worse: numbers that are written or read together
//! have to be side by side, and copies are made for that. So how much of this count a GPU has room for has been
//! found by trying ([`ROOM`], [`ROOM_FOR_TWO`]).

use std::collections::{BTreeMap, BTreeSet};

/// The two programs that are made of one for corners. The first runs for every corner, the second only for those of
/// triangles that are seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    /// It says where the corner is, and nothing else.
    Place,
    /// It says all else, and says it at the end: until then it keeps what is ready. (So Mesa's compiler does it.)
    Rest,
}

/// One of the numbers that a value consists of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Number {
    /// A constant.
    Known(u32),
    /// Read where it is, whenever it is needed.
    There,
    /// One that has to be kept: which one.
    Kept(usize),
}

#[derive(Clone, Debug)]
enum Type {
    /// An image, a pointer, nothing at all: no number has to be kept for it.
    Nothing,
    Number,
    /// The types of all parts of a vector, a matrix, an array or a structure.
    Parts(Vec<u32>),
    /// An array of these, without an end.
    Endless(u32),
}

/// Where a pointer leads.
#[derive(Clone, Debug)]
struct Place {
    /// What kind of memory that is (a storage class), and which variable in it.
    class: u32,
    variable: u32,
    /// The type of what is there.
    is: u32,
    /// How many numbers of the variable stand before it, unless the program works that out.
    before: Option<usize>,
    /// What it works that out from.
    by: Vec<usize>,
}

const PUSH_CONSTANT: u32 = 9;
/// What is handed on to the next stage.
const OUTPUT: u32 = 3;
/// Of the program's own: during one function, or during all.
const OWN: [u32; 2] = [7, 6];

/// What an instruction does for one number, or for several that cannot be told apart.
#[derive(Debug, Default)]
struct Step {
    makes: Vec<usize>,
    needs: Vec<usize>,
    /// It hands something on, or decides where to go. All others are only there for what they make.
    acts: bool,
    /// It makes one of these, and nobody knows which: an entry of an array. The others stay as they are.
    one_of: bool,
}

/// For each block that may come before: the value that a number is a part of there, and which part.
type By = BTreeMap<u32, (u32, usize)>;

#[derive(Debug, Default)]
struct Block {
    label: u32,
    steps: Vec<Step>,
    next: Vec<u32>,
    /// Numbers that depend on the block before this one.
    arriving: Vec<(usize, By)>,
    /// What it hands on, if that waits until the end: which of all these numbers, and what it is.
    results: Vec<(usize, Number)>,
}

#[derive(Default)]
struct Reader {
    glsl: u32,
    types: BTreeMap<u32, Type>,
    /// The type and the numbers of each value.
    values: BTreeMap<u32, (u32, Vec<Number>)>,
    places: BTreeMap<u32, Place>,
    /// Values that need not be exact.
    rough: BTreeSet<u32>,
    /// Of every number that is kept: how many halves of a register it takes, and whether it is an entry of a
    /// variable of the program's own.
    kept: Vec<(usize, bool)>,
    /// The entries of these variables.
    own: BTreeMap<u32, Vec<usize>>,
    blocks: Vec<Block>,
    /// Which half this is, if it is not the whole program.
    half: Option<Half>,
    /// The type of what the place of a corner is written into.
    corner: Option<u32>,
    /// For each variable that is handed on at the end how many numbers there are before it. And how many there are in all.
    results: BTreeMap<u32, usize>,
    count: usize,
}

/// Those that have to be kept.
fn kept(numbers: impl IntoIterator<Item = Number>) -> Vec<usize> {
    let which = |number| if let Number::Kept(which) = number { Some(which) } else { None };
    numbers.into_iter().filter_map(which).collect()
}

/// For each number of a result what it is made of: the ones at the same place, or the only one.
fn side_by_side(values: &[Vec<Number>], count: usize) -> Vec<Vec<Number>> {
    (0..count).map(|nth| values.iter().map(|value| value[if value.len() == 1 { 0 } else { nth }]).collect()).collect()
}

/// A row of a matrix. (It is stored column by column.)
fn row(matrix: &[Number], nth: usize, rows: usize) -> Vec<Number> {
    matrix.iter().copied().skip(nth).step_by(rows).collect()
}

impl Reader {
    /// How many numbers something of this type consists of.
    fn size(&self, ty: u32) -> Result<usize, String> {
        match self.types.get(&ty).ok_or_else(|| format!("%{ty} is no type"))? {
            Type::Nothing | Type::Endless(_) => Ok(0),
            Type::Number => Ok(1),
            Type::Parts(parts) => parts.iter().map(|part| self.size(*part)).sum(),
        }
    }

    /// The type of a part of something, and how many numbers stand before it.
    fn part(&self, mut ty: u32, path: &[u32]) -> Result<(u32, usize), String> {
        let mut before = 0;
        for nth in path {
            let Some(Type::Parts(parts)) = self.types.get(&ty) else { return Err(format!("%{ty} has no parts")) };
            let part = *parts.get(*nth as usize).ok_or_else(|| format!("%{ty} has no part {nth}"))?;
            before += parts[..*nth as usize].iter().map(|part| self.size(*part)).sum::<Result<usize, _>>()?;
            ty = part;
        }
        Ok((ty, before))
    }

    fn value(&self, id: u32) -> Result<&[Number], String> {
        self.values.get(&id).map(|(_, numbers)| &numbers[..]).ok_or_else(|| format!("%{id} is no value"))
    }

    fn all(&self, ids: &[u32]) -> Result<Vec<Vec<Number>>, String> {
        ids.iter().map(|id| self.value(*id).map(<[_]>::to_vec)).collect()
    }

    fn place(&self, id: u32) -> Result<Place, String> {
        self.places.get(&id).cloned().ok_or_else(|| format!("%{id} leads nowhere"))
    }

    fn block(&mut self) -> Result<&mut Block, String> {
        self.blocks.last_mut().ok_or("an instruction outside of a function".to_string())
    }

    /// New numbers to be kept, for the value or variable with this id.
    fn keep(&mut self, id: u32, count: usize, entries: bool) -> Vec<usize> {
        let first = self.kept.len();
        self.kept.resize(first + count, (if self.rough.contains(&id) { 1 } else { 2 }, entries));
        (first..first + count).collect()
    }

    /// A value whose numbers are all made, each of some others.
    fn make(&mut self, ty: u32, id: u32, of: Vec<Vec<Number>>) -> Result<(), String> {
        if of.len() != self.size(ty)? {
            return Err(format!("%{id} has {} numbers, not {}", self.size(ty)?, of.len()));
        }
        let numbers = self.keep(id, of.len(), false);
        for (number, needs) in numbers.iter().zip(of) {
            self.block()?.steps.push(Step { makes: vec![*number], needs: kept(needs), ..Step::default() });
        }
        self.values.insert(id, (ty, numbers.into_iter().map(Number::Kept).collect()));
        Ok(())
    }

    /// A value whose numbers are others.
    fn copy(&mut self, ty: u32, id: u32, numbers: Vec<Number>) -> Result<(), String> {
        if numbers.len() != self.size(ty)? {
            return Err(format!("%{id} has {} numbers, not {}", self.size(ty)?, numbers.len()));
        }
        self.values.insert(id, (ty, numbers));
        Ok(())
    }

    fn variable(&mut self, pointer: u32, id: u32, class: u32) -> Result<(), String> {
        let is = self.places.get(&pointer).ok_or_else(|| format!("%{id} is no variable"))?.is;
        if OWN.contains(&class) {
            let count = self.size(is)?;
            let entries = self.keep(id, count, true);
            self.own.insert(id, entries);
        }
        if class == OUTPUT && self.half == Some(Half::Rest) && self.corner != Some(is) {
            self.results.insert(id, self.count);
            self.count += self.size(is)?;
        }
        self.places.insert(id, Place { class, variable: id, is, before: Some(0), by: Vec::new() });
        Ok(())
    }

    fn pointer(&mut self, id: u32, from: u32, path: &[u32]) -> Result<(), String> {
        let mut place = self.place(from)?;
        for index in self.all(path)?.concat() {
            place.is = match (self.types.get(&place.is), index) {
                (Some(Type::Parts(_)), Number::Known(nth)) => {
                    let (is, further) = self.part(place.is, &[nth])?;
                    place.before = place.before.map(|before| before + further);
                    is
                }
                (Some(Type::Parts(parts)), _) if !parts.is_empty() => {
                    place.before = None;
                    parts[0]
                }
                (Some(Type::Endless(is)), _) => {
                    place.before = None;
                    *is
                }
                _ => return Err(format!("%{id} leads into something without parts")),
            };
            place.by.extend(kept([index]));
        }
        self.places.insert(id, place);
        Ok(())
    }

    fn load(&mut self, ty: u32, id: u32, from: u32) -> Result<(), String> {
        let (place, count) = (self.place(from)?, self.size(ty)?);
        if place.class == PUSH_CONSTANT && place.by.is_empty() {
            return self.copy(ty, id, vec![Number::There; count]);
        }
        let entries = self.own.get(&place.variable).cloned().unwrap_or_default();
        let of = |nth: usize| match place.before {
            Some(before) if !entries.is_empty() => vec![entries[before + nth]],
            _ => [&place.by[..], &entries].concat(),
        };
        self.make(ty, id, (0..count).map(|nth| of(nth).into_iter().map(Number::Kept).collect()).collect())
    }

    fn store(&mut self, to: u32, id: u32) -> Result<(), String> {
        let (place, numbers) = (self.place(to)?, self.value(id)?.to_vec());
        if let (OUTPUT, Some(half)) = (place.class, self.half) {
            let where_it_is = self.corner == Some(self.place(place.variable)?.is);
            if where_it_is != (half == Half::Place) {
                return Ok(());
            }
            if let (Some(first), Some(before)) = (self.results.get(&place.variable).copied(), place.before) {
                self.block()?.results.extend(numbers.into_iter().enumerate().map(|(nth, number)| (first + before + nth, number)));
                return Ok(());
            }
        }
        let entries = self.own.get(&place.variable).cloned();
        let steps = &mut self.block()?.steps;
        match (entries, place.before) {
            (None, _) => steps.push(Step { needs: [kept(numbers), place.by].concat(), acts: true, ..Step::default() }),
            (Some(entries), None) => {
                steps.push(Step { makes: entries, needs: [kept(numbers), place.by].concat(), one_of: true, acts: false });
            }
            (Some(entries), Some(before)) => {
                for (entry, number) in entries[before..].iter().zip(numbers) {
                    steps.push(Step { makes: vec![*entry], needs: kept([number]), ..Step::default() });
                }
            }
        }
        Ok(())
    }

    /// The end of a block: what it takes to decide which one is next.
    fn end(&mut self, by: &[u32], next: Vec<u32>) -> Result<(), String> {
        let needs = kept(self.all(by)?.concat());
        let block = self.block()?;
        block.steps.push(Step { needs, acts: true, ..Step::default() });
        block.next = next;
        Ok(())
    }

    /// A function of GLSL, by its number in "GLSL.std.450".
    fn glsl(&mut self, ty: u32, id: u32, function: u32, of: &[u32]) -> Result<(), String> {
        let (values, count) = (self.all(of)?, self.size(ty)?);
        let parts = match function {
            // Round to InverseSqrt, FMin to Fma: every number by itself.
            1..=32 | 37..=50 => side_by_side(&values, count),
            // Determinant, Length, Distance
            33 | 66 | 67 => vec![values.concat()],
            // UnpackSnorm2x16 to UnpackUnorm4x8: every number out of the same word.
            60..=64 => vec![values.concat(); count],
            // Cross
            68 => {
                let (a, b) = (&values[0], &values[1]);
                [(1, 2), (2, 0), (0, 1)].map(|(i, j)| vec![a[i], b[j], a[j], b[i]]).to_vec()
            }
            // Normalize: first how long it is, then every number by that.
            69 => {
                let length = self.keep(id, 1, false);
                let by = Number::Kept(length[0]);
                self.block()?.steps.push(Step { makes: length, needs: kept(values.concat()), ..Step::default() });
                values[0].iter().map(|number| vec![*number, by]).collect()
            }
            _ => return Err(format!("this does not know function {function} of GLSL")),
        };
        self.make(ty, id, parts)
    }

    /// An instruction in a block, by its number and with the words after that.
    fn instruction(&mut self, op: u16, w: &[u32]) -> Result<(), String> {
        match (op, w) {
            // OpPhi: another number for each block that control can come from. (Some are made further below.) If it is
            // the same from everywhere, as it is where only one way is left, then it is a copy.
            (245, [ty, id, value, _, others @ ..]) if others.chunks_exact(2).all(|pair| pair[0] == *value) => {
                let numbers = self.value(*value)?.to_vec();
                self.copy(*ty, *id, numbers)
            }
            (245, [ty, id, from @ ..]) => {
                let numbers = self.keep(*id, self.size(*ty)?, false);
                for (nth, number) in numbers.iter().enumerate() {
                    let from = from.chunks_exact(2).map(|pair| (pair[1], (pair[0], nth))).collect();
                    self.block()?.arriving.push((*number, from));
                }
                self.copy(*ty, *id, numbers.into_iter().map(Number::Kept).collect())
            }
            // OpLoopMerge, OpSelectionMerge
            (246 | 247, _) => Ok(()),
            // OpBranch, OpBranchConditional, OpSwitch; OpKill, OpReturn, OpUnreachable
            (249, [to]) => self.end(&[], vec![*to]),
            (250, [by, yes, no, ..]) => self.end(&[*by], vec![*yes, *no]),
            (251, [by, other, cases @ ..]) => self.end(&[*by], cases.chunks_exact(2).map(|case| case[1]).chain([*other]).collect()),
            (252 | 253 | 255, []) => self.end(&[], Vec::new()),
            // OpVariable, OpAccessChain, OpLoad, OpStore
            (59, [ty, id, class]) => self.variable(*ty, *id, *class),
            (65, [_, id, from, path @ ..]) => self.pointer(*id, *from, path),
            (61, [ty, id, from, ..]) => self.load(*ty, *id, *from),
            (62, [to, id, ..]) => self.store(*to, *id),
            // OpImageSampleImplicitLod, OpImageSampleExplicitLod, OpImageFetch, OpImageRead: what is at a place in an
            // image. After the place comes a word that says what else is told, and then that.
            (87 | 88 | 95 | 98, [ty, id, _, place, more @ ..]) => {
                let by = [self.value(*place)?.to_vec(), self.all(more.get(1..).unwrap_or_default())?.concat()].concat();
                self.make(*ty, *id, vec![by; self.size(*ty)?])
            }
            // OpImageGather: the same of four places at once, after whose place comes which part of them is meant.
            (96, [ty, id, _, place, _, more @ ..]) => {
                let by = [self.value(*place)?.to_vec(), self.all(more.get(1..).unwrap_or_default())?.concat()].concat();
                self.make(*ty, *id, vec![by; self.size(*ty)?])
            }
            // OpImage: the image without the way to look at it, which is no number. OpImageQuerySizeLod: how large one is, by how sharp.
            (100, [ty, id, _]) => self.copy(*ty, *id, Vec::new()),
            (103, [ty, id, _, level]) => {
                let by = self.value(*level)?.to_vec();
                self.make(*ty, *id, vec![by; self.size(*ty)?])
            }
            // OpExtInst
            (12, [ty, id, set, function, of @ ..]) if *set == self.glsl => self.glsl(*ty, *id, *function, of),
            // Copies. OpUndef, OpVectorShuffle
            (1, [ty, id]) => self.copy(*ty, *id, vec![Number::There; self.size(*ty)?]),
            (79, [ty, id, a, b, which @ ..]) => {
                let both = self.all(&[*a, *b])?.concat();
                self.copy(*ty, *id, which.iter().map(|nth| both.get(*nth as usize).copied().unwrap_or(Number::There)).collect())
            }
            // OpCompositeConstruct; OpCopyObject, OpBitcast
            (80, [ty, id, parts @ ..]) => self.copy(*ty, *id, self.all(parts)?.concat()),
            (83 | 124, [ty, id, of]) => self.copy(*ty, *id, self.value(*of)?.to_vec()),
            // OpCompositeExtract, OpCompositeInsert
            (81, [ty, id, of, path @ ..]) => {
                let (whole, numbers) = self.values.get(of).ok_or_else(|| format!("%{of} is no value"))?;
                let (part, before) = self.part(*whole, path)?;
                self.copy(*ty, *id, numbers[before..before + self.size(part)?].to_vec())
            }
            (82, [ty, id, part, whole, path @ ..]) => {
                let (part, mut numbers) = (self.value(*part)?.to_vec(), self.value(*whole)?.to_vec());
                let (_, before) = self.part(*ty, path)?;
                numbers.splice(before..before + part.len(), part);
                self.copy(*ty, *id, numbers)
            }
            (_, [ty, id, of @ ..]) => {
                let parts = self.arithmetic(op, *ty, of)?;
                self.make(*ty, *id, parts)
            }
            _ => Err(format!("this does not know instruction {op}")),
        }
    }

    /// What each number of a result is made of.
    fn arithmetic(&self, op: u16, ty: u32, of: &[u32]) -> Result<Vec<Vec<Number>>, String> {
        let unknown = || format!("this does not know instruction {op}");
        let (values, count) = (self.all(of).map_err(|_| unknown())?, self.size(ty)?);
        Ok(match (op, &values[..]) {
            // OpConvertFToU to OpMatrixTimesScalar, OpIsNan to OpFUnordGreaterThanEqual, OpShiftRightLogical to
            // OpBitCount, OpDPdx to OpFwidthCoarse: every number by itself.
            (109..=143 | 156..=191 | 194..=205 | 207..=215, _) => side_by_side(&values, count),
            // OpVectorTimesMatrix: the vector with every column.
            (144, [vector, matrix]) => matrix.chunks_exact(vector.len()).map(|column| [vector, column].concat()).collect(),
            // OpMatrixTimesVector: every row with the vector.
            (145, [matrix, vector]) => (0..count).map(|nth| [&row(matrix, nth, count)[..], vector].concat()).collect(),
            // OpMatrixTimesMatrix: every row of the first with every column of the second.
            (146, [a, b]) => {
                let Some(Type::Parts(columns)) = self.types.get(&ty) else { return Err(unknown()) };
                let (rows, columns) = (count / columns.len(), b.chunks_exact(b.len() / columns.len()));
                columns.flat_map(|column| (0..rows).map(|nth| [&row(a, nth, rows)[..], column].concat()).collect::<Vec<_>>()).collect()
            }
            // OpDot, OpAny, OpAll
            (148 | 154 | 155, _) => vec![values.concat()],
            _ => return Err(unknown()),
        })
    }

    /// What stands before the program's only function: types, constants, and the memory of others.
    fn declaration(&mut self, op: u16, w: &[u32]) -> Result<(), String> {
        let ty = match (op, w) {
            // OpExtInstImport: there is only one.
            (11, [id, ..]) => {
                self.glsl = *id;
                return Ok(());
            }
            // OpDecorate RelaxedPrecision
            (71, [id, 0]) => {
                self.rough.insert(*id);
                return Ok(());
            }
            // OpMemberDecorate BuiltIn Position
            (72, [id, 0, 11, 0]) => {
                self.corner = Some(*id);
                return Ok(());
            }
            // OpConstantTrue, OpConstantFalse, OpConstant, OpConstantComposite, OpConstantNull
            (41 | 42, [ty, id]) => return self.copy(*ty, *id, vec![Number::Known(u32::from(op == 41))]),
            (43, [ty, id, is]) => return self.copy(*ty, *id, vec![Number::Known(*is)]),
            (44, [ty, id, parts @ ..]) => return self.copy(*ty, *id, self.all(parts)?.concat()),
            (46, [ty, id]) => return self.copy(*ty, *id, vec![Number::Known(0); self.size(*ty)?]),
            // OpSpecConstantTrue to OpSpecConstantOp
            (48..=52, _) => return Err("a program with settings: it has to be cut first".into()),
            (1 | 59, _) => return self.instruction(op, w),
            // OpTypePointer
            (32, [id, class, is]) => {
                self.places.insert(*id, Place { class: *class, variable: 0, is: *is, before: None, by: Vec::new() });
                Type::Nothing
            }
            // OpTypeVoid, OpTypeImage, OpTypeSampledImage, OpTypeFunction
            (19 | 25 | 27 | 33, _) => Type::Nothing,
            // OpTypeBool; OpTypeInt and OpTypeFloat of 32 bits
            (20, _) | (21 | 22, [_, 32, ..]) => Type::Number,
            // OpTypeVector, OpTypeMatrix, OpTypeArray, OpTypeRuntimeArray, OpTypeStruct
            (23 | 24, [_, part, count]) => Type::Parts(vec![*part; *count as usize]),
            (28, [id, part, count]) => match self.value(*count)? {
                [Number::Known(count)] => Type::Parts(vec![*part; *count as usize]),
                _ => return Err(format!("%{id} is an array of an unknown length")),
            },
            (29, [_, part]) => Type::Endless(*part),
            (30, [_, parts @ ..]) => Type::Parts(parts.to_vec()),
            // What is said about the program, and where its only function begins: OpSource to OpLine, OpExtension,
            // OpMemoryModel, OpEntryPoint, OpExecutionMode, OpCapability, OpFunction, OpDecorate, OpMemberDecorate
            (3..=8 | 10 | 14..=17 | 54 | 71 | 72, _) => return Ok(()),
            _ => return Err(format!("this does not know instruction {op}")),
        };
        self.types.insert(w[0], ty);
        Ok(())
    }

    fn read(program: &[u32], half: Option<Half>) -> Result<Self, String> {
        let (Some(0x0723_0203), Some(mut rest)) = (program.first(), program.get(5..)) else {
            return Err("not a SPIR-V module".into());
        };
        let mut reader = Self { half, ..Self::default() };
        while let [first, ..] = rest {
            let (op, len) = (*first as u16, (*first >> 16) as usize);
            if len == 0 || len > rest.len() {
                return Err(format!("instruction {op} has an impossible length of {len}"));
            }
            let (w, after) = (&rest[1..len], &rest[len..]);
            rest = after;
            match (op, w) {
                // OpLabel
                (248, [label]) => reader.blocks.push(Block { label: *label, ..Block::default() }),
                (54, _) if !reader.blocks.is_empty() => return Err("this knows only programs of one function".into()),
                // OpFunctionEnd, OpLine, OpNoLine
                (56 | 8 | 317, _) => {}
                _ if reader.blocks.is_empty() => reader.declaration(op, w)?,
                _ => reader.instruction(op, w)?,
            }
        }
        match half {
            Some(_) if reader.corner.is_none() => return Err("this does not say where a corner is".into()),
            Some(Half::Rest) => reader.wait_for_the_end()?,
            _ => {}
        }
        Ok(reader)
    }

    /// All that is handed on is needed where the program ends. So what stands in it is followed from block to block. Where two ways
    /// meet that have left different numbers in it there is a new one, as a compiler has it.
    fn wait_for_the_end(&mut self) -> Result<(), String> {
        let leads = |from: &Block, to: &Block| from.next.contains(&to.label);
        let from: Vec<Vec<usize>> =
            self.blocks.iter().map(|to| (0..self.blocks.len()).filter(|n| leads(&self.blocks[*n], to)).collect()).collect();
        let mut after: Vec<Vec<Option<Number>>> = vec![vec![None; self.count]; self.blocks.len()];
        let mut met = BTreeMap::new();
        loop {
            let old = after.clone();
            for n in 0..self.blocks.len() {
                for which in 0..self.count {
                    let arriving: BTreeSet<Number> = from[n].iter().filter_map(|from| after[*from][which]).collect();
                    if arriving.len() > 1 && !met.contains_key(&(n, which)) {
                        met.insert((n, which), self.keep(0, 1, false)[0]);
                    }
                    let before = met.get(&(n, which)).map(|new| Number::Kept(*new)).or(arriving.first().copied());
                    let last = self.blocks[n].results.iter().rev().find(|(to, _)| *to == which);
                    after[n][which] = last.map(|(_, number)| *number).or(before);
                }
            }
            if after == old {
                break;
            }
        }
        // What stands there at the end of a block is a value like all others. (No program has so many ids.)
        let at_the_end = |n: usize| u32::MAX - n as u32;
        for ((n, which), new) in met {
            let by = from[n].iter().map(|from| (self.blocks[*from].label, (at_the_end(*from), which))).collect();
            self.blocks[n].arriving.push((new, by));
        }
        for (n, numbers) in after.into_iter().enumerate() {
            let numbers: Vec<Number> = numbers.into_iter().map(|number| number.unwrap_or(Number::There)).collect();
            if self.blocks[n].next.is_empty() {
                self.blocks[n].steps.push(Step { needs: kept(numbers.clone()), acts: true, ..Step::default() });
            }
            self.values.insert(at_the_end(n), (0, numbers));
        }
        Ok(())
    }

    /// What is needed at the end of the block `from` if control goes on to `to`, before which these are alive.
    fn needed(&self, from: u32, to: &Block, before: &BTreeSet<usize>) -> Result<BTreeSet<usize>, String> {
        let mut needed = before.clone();
        for (number, _) in &to.arriving {
            needed.remove(number);
        }
        for (_, by) in to.arriving.iter().filter(|(number, _)| before.contains(number)) {
            let (value, nth) = by.get(&from).ok_or_else(|| format!("nothing arrives from block %{from}"))?;
            needed.extend(kept([self.value(*value)?[*nth]]));
        }
        Ok(needed)
    }
}

impl Step {
    /// What is alive before it, if this is alive after it.
    fn undo(&self, alive: &mut BTreeSet<usize>) {
        if self.acts || self.makes.iter().any(|number| alive.contains(number)) {
            if !self.one_of {
                alive.retain(|number| !self.makes.contains(number));
            }
            alive.extend(&self.needs);
        }
    }
}

/// How many numbers of 32 bits a program keeps where it keeps most. It is one as a driver gets it, without
/// settings.
pub fn most_alive(program: &[u32]) -> Result<usize, String> {
    most_in(&Reader::read(program, None)?)
}

/// The same for one half of a program for corners. (It is no less than what a compiler needs for it: where a way divides, and
/// only the other half has something to do there, a compiler leaves that out, and this does not.)
pub fn most_alive_in(half: Half, program: &[u32]) -> Result<usize, String> {
    let reader = Reader::read(program, Some(half))?;
    // Where nothing but the place of a corner is said there is nothing left to do.
    let nothing = half == Half::Rest && reader.blocks.iter().all(|block| block.results.is_empty());
    if nothing { Ok(0) } else { most_in(&reader) }
}

fn most_in(reader: &Reader) -> Result<usize, String> {
    let blocks = &reader.blocks;
    let mut next = Vec::new();
    for block in blocks {
        let to = |label: &u32| blocks.iter().position(|block| block.label == *label).ok_or_else(|| format!("there is no block %{label}"));
        next.push(block.next.iter().map(to).collect::<Result<Vec<usize>, _>>()?);
    }

    // What is alive at the end of a block is what those after it need, whichever comes. A loop leads back to
    // where this has been already. So it goes on until nothing changes any more.
    let mut before = vec![BTreeSet::new(); blocks.len()];
    let mut after = before.clone();
    loop {
        let old = before.clone();
        for (n, block) in blocks.iter().enumerate().rev() {
            for to in &next[n] {
                after[n].extend(reader.needed(block.label, &blocks[*to], &before[*to])?);
            }
            before[n] = after[n].clone();
            block.steps.iter().rev().for_each(|step| step.undo(&mut before[n]));
        }
        if before == old {
            break;
        }
    }

    // Nothing is kept for an entry of an array before it can have been written. So these are those that can
    // have been, at the beginning of each block.
    let entries = |step: &Step| step.makes.iter().copied().filter(|number| reader.kept[*number].1).collect::<Vec<_>>();
    let mut written = vec![BTreeSet::new(); blocks.len()];
    loop {
        let old = written.clone();
        for (n, block) in blocks.iter().enumerate() {
            let mut by_now = written[n].clone();
            by_now.extend(block.steps.iter().flat_map(entries));
            next[n].iter().for_each(|to| written[*to].extend(&by_now));
        }
        if written == old {
            break;
        }
    }

    let mut most = 0;
    for (n, block) in blocks.iter().enumerate() {
        // Before every step, and at the end.
        let mut alive = vec![after[n].clone()];
        for step in block.steps.iter().rev() {
            let mut before = alive[alive.len() - 1].clone();
            step.undo(&mut before);
            alive.push(before);
        }
        let mut by_now = written[n].clone();
        for (alive, step) in alive.iter().rev().zip(block.steps.iter().map(Some).chain([None])) {
            let there = alive.iter().filter(|number| !reader.kept[**number].1 || by_now.contains(*number));
            most = most.max(there.map(|number| reader.kept[*number].0).sum());
            by_now.extend(step.map(entries).unwrap_or_default());
        }
    }
    Ok(most.div_ceil(2))
}

/// More than this does not fit. Arm's GPUs have 64 registers, and a few of them hold what the GPU itself has to say:
/// which corner of what this is, or which pixel. (Mesa's compiler for two of these GPUs kept all of a program with 58
/// in registers, and not all of one with 74. Of one with 56 it wrote two numbers to memory, on one of the two. So
/// just below this it depends on the program, too.)
pub const ROOM: usize = 60;
/// With so many or fewer a program leaves room for two corners or pixels, and these GPUs work on both side by side.
/// Each of the two has 32 registers then, and how many numbers a compiler can keep in them depends on the program.
/// So this was found by trying: of 270 programs all with up to 20 numbers had room for two, of those with 23 to 28
/// some, all with 30 to 38, and none with 48 or more (docs/PHONES.md).
pub const ROOM_FOR_TWO: usize = 20;

/// What is wrong with programs that keep so much. One that keeps more than [`ROOM_FOR_TWO`] has to be among the
/// exceptions, with that very number. So nobody makes one worse without knowing it, and whoever makes one better has
/// to say so.
pub fn judge(programs: &[(&str, usize)], exceptions: &[(&str, usize)]) -> Vec<String> {
    let mut wrong = Vec::new();
    for (program, keeps) in programs {
        let what = format!("{program} keeps {keeps} numbers at a time");
        match exceptions.iter().find(|(name, _)| name == program) {
            None if *keeps > ROOM => wrong.push(format!("{what}, more than the {ROOM} that there is room for")),
            None if *keeps > ROOM_FOR_TWO => wrong.push(format!("{what}, more than {ROOM_FOR_TWO}")),
            Some(_) if *keeps <= ROOM_FOR_TWO => wrong.push(format!("{what}: it is no exception any more")),
            Some((_, known)) if known != keeps => wrong.push(format!("{what}, not {known}")),
            _ => {}
        }
    }
    let nobody = exceptions.iter().filter(|(name, _)| !programs.iter().any(|(program, _)| program == name));
    wrong.extend(nobody.map(|(name, _)| format!("there is no {name}")));
    wrong
}

#[cfg(test)]
mod tests {
    use super::*;

    type Op<'a> = (u16, &'a [u32]);

    // Ids that every program here has: types, constants, and what it is connected with.
    const FLOAT: u32 = 4;
    const UINT: u32 = 5;
    const BOOL: u32 = 6;
    const VEC4: u32 = 7;
    const EIGHT_FLOATS: u32 = 9;
    /// Pointers to a variable of the program's own, or to an entry of one.
    const OWN_ARRAY: u32 = 10;
    const OWN_FLOAT: u32 = 11;
    /// A pointer to a number in the push constants.
    const PUSHED: u32 = 12;
    const ZERO: u32 = 13;
    const ONE: u32 = 14;
    const EIGHT: u32 = 15;
    const HALF: u32 = 16;
    /// Four numbers that arrive, a place for one that is handed on, and a number of each kind in push constants.
    const IN: u32 = 17;
    const OUT: u32 = 18;
    const PUSH: u32 = 19;

    // Instructions, by number.
    const LOAD: u16 = 61;
    const STORE: u16 = 62;
    const VARIABLE: u16 = 59;
    const ENTRY: u16 = 65;
    const PART: u16 = 81;
    const ADD: u16 = 129;
    const TIMES: u16 = 133;
    const PHI: u16 = 245;
    const LABEL: u16 = 248;
    const GO: u16 = 249;
    const DECIDE: u16 = 250;
    const DONE: Op = (253, &[]);

    fn words(instructions: &[Op]) -> Vec<u32> {
        instructions.iter().flat_map(|(op, w)| [&[(w.len() as u32 + 1) << 16 | u32::from(*op)], *w].concat()).collect()
    }

    /// How many numbers a program with this body keeps. `about` is said about it before all else.
    fn keeps(about: &[Op], body: &[Op]) -> Result<usize, String> {
        most_alive(&program(about, body))
    }

    fn program(about: &[Op], body: &[Op]) -> Vec<u32> {
        let known: &[Op] = &[
            (19, &[2]),
            (33, &[3, 2]),
            (22, &[FLOAT, 32]),
            (21, &[UINT, 32, 0]),
            (20, &[BOOL]),
            (23, &[VEC4, FLOAT, 4]),
            (43, &[UINT, ZERO, 0]),
            (43, &[UINT, ONE, 1]),
            (43, &[UINT, EIGHT, 8]),
            (43, &[FLOAT, HALF, 0x3f00_0000]),
            (28, &[EIGHT_FLOATS, FLOAT, EIGHT]),
            (32, &[OWN_ARRAY, 7, EIGHT_FLOATS]),
            (32, &[OWN_FLOAT, 7, FLOAT]),
            (32, &[20, 1, VEC4]),
            (32, &[21, 3, FLOAT]),
            (30, &[22, UINT, FLOAT]),
            (32, &[23, 9, 22]),
            (32, &[PUSHED, 9, UINT]),
            (59, &[20, IN, 1]),
            (59, &[21, OUT, 3]),
            (59, &[23, PUSH, 9]),
            (54, &[2, 1, 0, 3]),
            (LABEL, &[30]),
        ];
        [&[0x0723_0203, 0x0001_0300, 0, 1000, 0][..], &words(about), &words(known), &words(body), &words(&[(56, &[])])].concat()
    }

    /// Four numbers arrive, 40; and these are the parts of it.
    const ARRIVES: Op = (LOAD, &[VEC4, 40, IN]);
    const X: Op = (PART, &[FLOAT, 41, 40, 0]);
    const Y: Op = (PART, &[FLOAT, 42, 40, 1]);

    #[test]
    fn numbers_count_one_by_one_and_only_if_they_are_needed() {
        let sum: &[Op] = &[ARRIVES, X, Y, (ADD, &[FLOAT, 43, 41, 42]), (STORE, &[OUT, 43]), DONE];
        assert_eq!(keeps(&[], sum), Ok(2), "two of four are never needed");
        // vec4(x, y, y, x), with another x in it, turned around: always the same two numbers. All are for one.
        let copies: &[Op] = &[
            ARRIVES,
            X,
            Y,
            (80, &[VEC4, 50, 41, 42, 42, 41]),
            (82, &[VEC4, 51, 41, 50, 3]),
            (79, &[VEC4, 52, 51, 50, 3, 2, 5, 4]),
            (148, &[FLOAT, 53, 52, 50]),
            (STORE, &[OUT, 53]),
            DONE,
        ];
        assert_eq!(keeps(&[], copies), Ok(2));
        let all: &[Op] = &[ARRIVES, (148, &[FLOAT, 53, 40, 40]), (STORE, &[OUT, 53]), DONE];
        assert_eq!(keeps(&[], all), Ok(4));
        // What nobody hands on does not have to be worked out at all.
        assert_eq!(keeps(&[], &[ARRIVES, (148, &[FLOAT, 53, 40, 40]), DONE]), Ok(0));
        // Constants, and what is read where it is. (The product of two has to be kept.)
        let pushed: &[Op] = &[
            (ENTRY, &[PUSHED, 50, PUSH, ONE]),
            (LOAD, &[FLOAT, 51, 50]),
            (STORE, &[OUT, 51]),
            (STORE, &[OUT, HALF]),
            (TIMES, &[FLOAT, 52, 51, HALF]),
            (STORE, &[OUT, 52]),
            DONE,
        ];
        assert_eq!((keeps(&[], &pushed[..4]), keeps(&[], pushed)), (Ok(0), Ok(1)));
    }

    #[test]
    fn what_is_packed_in_a_word_is_one_number_until_it_is_unpacked() {
        // OpExtInstImport, and one of its functions: vec4 v = unpackUnorm4x8(word); out = dot(v, v); out = float(word);
        let about: &[Op] = &[(11, &[60, 0])];
        let body: &[Op] = &[
            (ENTRY, &[PUSHED, 50, PUSH, ZERO]),
            (LOAD, &[UINT, 51, 50]),
            (128, &[UINT, 52, 51, EIGHT]),
            (12, &[VEC4, 53, 60, 64, 52]),
            (148, &[FLOAT, 54, 53, 53]),
            (STORE, &[OUT, 54]),
            (112, &[FLOAT, 55, 52]),
            (STORE, &[OUT, 55]),
            DONE,
        ];
        assert_eq!(keeps(about, body), Ok(5), "four numbers, and the word for later");
        assert_eq!(keeps(about, &[&body[..6], &[DONE]].concat()), Ok(4));
        assert_eq!(keeps(about, &[&body[..3], &body[6..]].concat()), Ok(1));
        // Only the fourth, and later: the word waits for that while four others come and go.
        let late: &[Op] = &[ARRIVES, (148, &[FLOAT, 54, 40, 40]), (STORE, &[OUT, 54]), body[3], (PART, &[FLOAT, 55, 53, 3])];
        assert_eq!(keeps(about, &[&body[..3], late, &body[7..]].concat()), Ok(5));
    }

    #[test]
    fn half_a_number_is_half_of_one() {
        let sum: &[Op] = &[ARRIVES, (148, &[FLOAT, 53, 40, 40]), (STORE, &[OUT, 53]), DONE];
        assert_eq!(keeps(&[(71, &[40, 0])], sum), Ok(2));
        // (Another decoration, which says something else.)
        assert_eq!(keeps(&[(71, &[40, 14])], sum), Ok(4));
    }

    #[test]
    fn an_image_is_asked_with_a_place_and_how_sharp() {
        const SAMPLED: u32 = 60;
        const IMAGE: u32 = 61;
        const VEC2: u32 = 62;
        // OpTypeImage, OpTypeSampledImage, and one of these.
        let about: &[Op] = &[
            (25, &[63, FLOAT, 1, 0, 0, 0, 1, 0]),
            (27, &[SAMPLED, 63]),
            (32, &[64, 0, SAMPLED]),
            (59, &[64, IMAGE, 0]),
            (23, &[VEC2, FLOAT, 2]),
        ];
        // out = textureLod(image, in.xy, in.z).x, or without the sharpness.
        let asks = |op: u16, more: &[u32]| {
            let ask = [&[VEC4, 53, 51, 50], more].concat();
            let first: &[Op] = &[ARRIVES, (79, &[VEC2, 50, 40, 40, 0, 1]), (PART, &[FLOAT, 43, 40, 2]), (LOAD, &[SAMPLED, 51, IMAGE])];
            keeps(about, &[first, &[(op, &ask), (PART, &[FLOAT, 54, 53, 0]), (STORE, &[OUT, 54]), DONE]].concat())
        };
        assert_eq!(asks(87, &[]), Ok(2));
        assert_eq!(asks(88, &[2, 43]), Ok(3));
        // And textureGather(image, in.xy).
        assert_eq!(asks(96, &[ZERO]), Ok(2));
        assert_eq!(asks(96, &[ZERO, 2, 43]), Ok(3));
    }

    #[test]
    fn how_large_an_image_is_takes_as_many_numbers_as_it_has_sides() {
        const IMAGE: u32 = 61;
        const SIZE: u32 = 65;
        // OpTypeImage, OpTypeSampledImage, and a pair of whole numbers.
        let about: &[Op] = &[
            (25, &[63, FLOAT, 1, 0, 0, 0, 1, 0]),
            (27, &[60, 63]),
            (32, &[64, 0, 60]),
            (59, &[64, IMAGE, 0]),
            (21, &[UINT, 32, 0]),
            (23, &[SIZE, UINT, 2]),
        ];
        // size = textureSize(image, level); out = size.x; out = size.y;
        let asks = |first: &[Op], level: u32| {
            let ask: &[Op] = &[(LOAD, &[60, 51, IMAGE]), (100, &[63, 52, 51]), (103, &[SIZE, 53, 52, level])];
            let then: &[Op] = &[(PART, &[UINT, 54, 53, 0]), (STORE, &[OUT, 54]), (PART, &[UINT, 55, 53, 1]), (STORE, &[OUT, 55]), DONE];
            keeps(about, &[first, ask, then].concat())
        };
        assert_eq!(asks(&[], ZERO), Ok(2), "both sides");
        // (What arrives has four numbers, and one of them is the level.)
        assert_eq!(asks(&[ARRIVES, (PART, &[FLOAT, 41, 40, 0]), (124, &[UINT, 50, 41])], 50), Ok(2));
        assert_eq!(asks(&[ARRIVES, (PART, &[FLOAT, 41, 40, 0]), (124, &[UINT, 50, 41]), (STORE, &[OUT, 40])], 50), Ok(4));
    }

    /// `own[0..n] = 0.5; out = own[index];`
    fn asks_an_array(entries: u32, index: u32) -> Result<usize, String> {
        let constants: Vec<Vec<u32>> = (0..entries).map(|n| vec![UINT, 100 + n, n]).collect();
        let places: Vec<Vec<u32>> = (0..entries).map(|n| vec![OWN_FLOAT, 200 + n, 50, 100 + n]).collect();
        let stores: Vec<Vec<u32>> = (0..entries).map(|n| vec![200 + n, HALF]).collect();
        let (which, at) = ([OWN_FLOAT, 60, 50, index], [FLOAT, 61, 60]);
        let mut body: Vec<Op> = vec![(VARIABLE, &[OWN_ARRAY, 50, 7]), (ENTRY, &[PUSHED, 51, PUSH, ZERO]), (LOAD, &[UINT, 52, 51])];
        for n in 0..entries as usize {
            body.extend([(43, &constants[n][..]), (ENTRY, &places[n]), (STORE, &stores[n])]);
        }
        body.extend([(ENTRY, &which[..]), (LOAD, &at), (STORE, &[OUT, 61]), DONE]);
        // (Constants stand before the function.)
        let (about, body): (Vec<Op>, Vec<Op>) = body.into_iter().partition(|(op, _)| *op == 43);
        let uint: &[Op] = &[(21, &[UINT, 32, 0])];
        keeps(&[uint, &about].concat(), &body)
    }

    #[test]
    fn an_array_is_kept_as_a_whole_if_nobody_knows_which_entry_is_wanted() {
        const WORKED_OUT: u32 = 52;
        assert_eq!(asks_an_array(8, WORKED_OUT), Ok(8));
        assert_eq!(asks_an_array(8, ONE), Ok(1), "only one of them is ever needed");
        assert_eq!(asks_an_array(3, WORKED_OUT), Ok(3), "nothing is kept for those that nobody has written");
    }

    #[test]
    fn what_a_loop_needs_is_alive_all_the_way_round() {
        // sum = 0.5; for (n = 0; n < 8; ++n) { a = sum * x; b = a * y; c = a + b; sum = c * b + c; } out = sum;
        // In the middle of a round: n, two of a, b and c, and x and y for the next one.
        let body: &[Op] = &[
            ARRIVES,
            X,
            Y,
            (GO, &[31]),
            (LABEL, &[31]),
            (PHI, &[UINT, 50, ZERO, 30, 58, 32]),
            (PHI, &[FLOAT, 51, HALF, 30, 57, 32]),
            (176, &[BOOL, 52, 50, EIGHT]),
            (246, &[33, 32, 0]),
            (DECIDE, &[52, 32, 33]),
            (LABEL, &[32]),
            (TIMES, &[FLOAT, 53, 51, 41]),
            (TIMES, &[FLOAT, 54, 53, 42]),
            (ADD, &[FLOAT, 55, 53, 54]),
            (TIMES, &[FLOAT, 56, 55, 54]),
            (ADD, &[FLOAT, 57, 56, 55]),
            (128, &[UINT, 58, 50, ONE]),
            (GO, &[31]),
            (LABEL, &[33]),
            (STORE, &[OUT, 51]),
            DONE,
        ];
        assert_eq!(keeps(&[], body), Ok(5));
    }

    #[test]
    fn what_a_part_that_is_off_leaves_of_a_choice_is_a_copy() {
        // that = x < y ? one : other; a = x + y; out = that * a; out = x * y;
        let fork: &[Op] =
            &[(184, &[BOOL, 50, 41, 42]), (247, &[33, 0]), (DECIDE, &[50, 31, 32]), (LABEL, &[31]), (GO, &[33]), (LABEL, &[32])];
        let chosen = |fork: &[Op], ways: &[u32]| {
            let that = [&[FLOAT, 51], ways].concat();
            let join: &[Op] = &[(GO, &[33]), (LABEL, &[33]), (PHI, &that), (ADD, &[FLOAT, 52, 41, 42]), (TIMES, &[FLOAT, 53, 51, 52])];
            let end: &[Op] = &[(STORE, &[OUT, 53]), (TIMES, &[FLOAT, 54, 41, 42]), (STORE, &[OUT, 54]), DONE];
            keeps(&[], &[&[ARRIVES, X, Y], fork, join, end].concat())
        };
        assert_eq!(chosen(fork, &[42, 31, 41, 32]), Ok(4), "a real choice: that, a, x and y");
        assert_eq!(chosen(fork, &[41, 31, 41, 32]), Ok(3), "x either way");
        assert_eq!(chosen(fork, &[HALF, 31, HALF, 32]), Ok(3), "a constant either way");
        assert_eq!(chosen(&[], &[41, 30]), Ok(3), "x, and no other way");
    }

    #[test]
    fn only_one_side_of_a_branch_is_there_at_a_time() {
        // c = x < y; if (c) { a = x * x; b = a * y; out = a + b; } else { the same } out = y;
        let side = |at: u32| {
            [
                (LABEL, vec![at]),
                (TIMES, vec![FLOAT, at + 1, 41, 41]),
                (TIMES, vec![FLOAT, at + 2, at + 1, 42]),
                (ADD, vec![FLOAT, at + 3, at + 1, at + 2]),
                (STORE, vec![OUT, at + 3]),
                (GO, vec![33]),
            ]
        };
        let (one, other) = (side(60), side(70));
        let sides: Vec<Op> = one.iter().chain(&other).map(|(op, w)| (*op, &w[..])).collect();
        let first: &[Op] = &[ARRIVES, X, Y, (184, &[BOOL, 50, 41, 42]), (247, &[33, 0]), (DECIDE, &[50, 60, 70])];
        let body = [first, &sides, &[(LABEL, &[33]), (STORE, &[OUT, 42]), DONE]].concat();
        assert_eq!(keeps(&[], &body), Ok(3));
    }

    /// A place for where the corner is, 72, and one for four numbers more that are handed on, with a pointer to each.
    const CORNER: &[Op] = &[
        (22, &[FLOAT, 32]),
        (23, &[VEC4, FLOAT, 4]),
        (72, &[70, 0, 11, 0]),
        (30, &[70, VEC4]),
        (32, &[71, OUTPUT, 70]),
        (32, &[73, OUTPUT, VEC4]),
        (59, &[71, 72, OUTPUT]),
        (59, &[73, 74, OUTPUT]),
    ];
    const TO: [Op; 4] =
        [(ENTRY, &[73, 75, 72, ZERO]), (ENTRY, &[21, 76, 74, ZERO]), (ENTRY, &[21, 77, 74, ONE]), (ENTRY, &[21, 78, 74, 79])];

    fn halves(body: &[Op]) -> [usize; 3] {
        let program = program(&[CORNER, &[(21, &[UINT, 32, 0]), (43, &[UINT, 79, 2])]].concat(), &[&TO, body].concat());
        [most_alive(&program), most_alive_in(Half::Place, &program), most_alive_in(Half::Rest, &program)].map(Result::unwrap)
    }

    #[test]
    fn each_half_of_a_program_for_corners_keeps_what_it_needs_itself() {
        // more.x = x + y; more.y = x * y; corner = in * in; more.z = dot(in, in);
        let body: &[Op] = &[
            ARRIVES,
            X,
            Y,
            (ADD, &[FLOAT, 50, 41, 42]),
            (STORE, &[76, 50]),
            (TIMES, &[FLOAT, 51, 41, 42]),
            (STORE, &[77, 51]),
            (TIMES, &[VEC4, 52, 40, 40]),
            (STORE, &[75, 52]),
            (148, &[FLOAT, 53, 40, 40]),
            (STORE, &[78, 53]),
            DONE,
        ];
        // Whole: `in`, and what is made of all of it. The first half needs no more than `in`. In the second one what was ready
        // first waits: two of them and `in`.
        assert_eq!(halves(body), [8, 4, 6]);
        // The place itself is written first or last: to the second half it is nothing. And if there is nothing else there is none.
        assert_eq!(halves(&[&body[..3], &body[7..9], &body[3..7], &body[9..]].concat())[2], 6);
        let alone = program(
            &CORNER[..7],
            &[
                &TO[..1],
                &[ARRIVES, X, (184, &[BOOL, 50, 41, 41]), (247, &[33, 0]), (DECIDE, &[50, 32, 33])],
                &[(LABEL, &[32]), (GO, &[33]), (LABEL, &[33]), (STORE, &[75, 40]), DONE],
            ]
            .concat(),
        );
        assert_eq!([Half::Place, Half::Rest].map(|half| most_alive_in(half, &alone)), [Ok(5), Ok(0)]);
    }

    #[test]
    fn what_is_handed_on_is_kept_from_where_it_is_no_constant() {
        // more.xy = vec2(0.5); if (x < y) { more.x = x * y; more.y = x + y; } more.z = dot(in, in); and without what is in the `if`.
        // At the end there are both of these and `in`. Before the `if` there are `in` and whether x < y.
        let ends = |inside: &[Op]| {
            let first: &[Op] = &[ARRIVES, X, Y, (STORE, &[76, HALF]), (STORE, &[77, HALF])];
            let fork: &[Op] = &[(184, &[BOOL, 50, 41, 42]), (247, &[33, 0]), (DECIDE, &[50, 32, 33]), (LABEL, &[32])];
            let last: &[Op] = &[(GO, &[33]), (LABEL, &[33]), (148, &[FLOAT, 53, 40, 40]), (STORE, &[78, 53]), DONE];
            halves(&[first, fork, inside, last].concat())[2]
        };
        let other: &[Op] = &[(TIMES, &[FLOAT, 51, 41, 42]), (STORE, &[76, 51]), (ADD, &[FLOAT, 52, 41, 42]), (STORE, &[77, 52])];
        assert_eq!((ends(other), ends(&[])), (6, 5));
        // for (n = 0; n < 8; ++n) { more.x = x * y; } When a round begins there are n, whether it is one more, x, y, and what
        // the last one has left. (The first half has n and that question. It might leave out the loop, but this does not see it.)
        let round: &[Op] = &[
            ARRIVES,
            X,
            Y,
            (STORE, &[76, HALF]),
            (GO, &[31]),
            (LABEL, &[31]),
            (PHI, &[UINT, 50, ZERO, 30, 58, 32]),
            (176, &[BOOL, 52, 50, EIGHT]),
            (246, &[33, 32, 0]),
            (DECIDE, &[52, 32, 33]),
            (LABEL, &[32]),
            (TIMES, &[FLOAT, 53, 41, 42]),
            (STORE, &[76, 53]),
            (128, &[UINT, 58, 50, ONE]),
            (GO, &[31]),
            (LABEL, &[33]),
            DONE,
        ];
        assert_eq!(halves(round), [4, 2, 5]);
    }

    #[test]
    fn what_this_does_not_know_is_an_error() {
        assert_eq!(most_alive_in(Half::Place, &program(&[], &[DONE])), Err("this does not say where a corner is".into()));
        assert_eq!(most_alive(&[1, 2, 3, 4, 5]), Err("not a SPIR-V module".into()));
        assert_eq!(keeps(&[(50, &[UINT, 90, 1])], &[DONE]), Err("a program with settings: it has to be cut first".into()));
        // OpImageDrefGather, and a number of 16 bits.
        assert_eq!(keeps(&[], &[(97, &[VEC4, 90, 91, 92, 93]), DONE]), Err("this does not know instruction 97".into()));
        assert_eq!(keeps(&[(22, &[90, 16])], &[DONE]), Err("this does not know instruction 22".into()));
    }

    #[test]
    fn too_much_is_an_error_unless_it_is_named() {
        // (These were 60 and 61 for corners and 32 and 33 for pixels, until it was found by trying that there may be no
        // room for two with 23: see `ROOM_FOR_TWO`. Whatever had to be named then has to be named now.)
        let named = [("a.vert", 61), ("b.frag", 21)];
        assert_eq!(judge(&[("a.vert", 61), ("b.frag", 21), ("c.vert", 20), ("d.frag", 20)], &named), [""; 0]);
        let programs = [("a.vert", 20), ("b.frag", 22), ("c.vert", 61), ("d.frag", 21), ("f.vert", 21), ("g.frag", 60)];
        let expected = [
            "a.vert keeps 20 numbers at a time: it is no exception any more",
            "b.frag keeps 22 numbers at a time, not 21",
            "c.vert keeps 61 numbers at a time, more than the 60 that there is room for",
            "d.frag keeps 21 numbers at a time, more than 20",
            "f.vert keeps 21 numbers at a time, more than 20",
            "g.frag keeps 60 numbers at a time, more than 20",
            "there is no e",
        ];
        let wrong = judge(&programs, &[&named[..], &[("e", 99)]].concat());
        assert_eq!(wrong, expected);
    }
}
