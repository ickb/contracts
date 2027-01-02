//! How much stack a script can use, from its bytes alone.
//!
//! From the entry point on, every function is followed along all its paths. Of each register this keeps only what
//! decides the question: where `sp` and pointers into the frame stand, the return address, and known numbers, as far as
//! jumps and syscalls need them. A function is whatever a call leads to. Code behind a jump belongs to the function that
//! jumps, so a tail call needs no rule of its own.
//!
//! It gives up, which fails the check, where it can't be sure: a target it can't name, a function that calls itself over
//! any number of others, `sp` changed by anything but a known number, paths that meet with different frames, a return
//! with `sp` or the return address not as they were.
//!
//! Taken for granted:
//!
//! - A store through an address worked out while running hits no return address on the stack.
//! - An index into a table of jumps is one of its entries, as nothing at the jump checks it. Each script has one such
//!   jump, in `Error::from(SysError)`, and the proofs of the functions that lead there find only its five kinds of errors.
use super::decode::{Instruction, Op};
use super::exec::{Elf, A0, A7, RA, SP};
use super::terms::{alu, Alu};
use std::collections::{BTreeMap, BTreeSet};

const EXIT: u64 = 93;

/// What is known of a register. Offsets count from `sp` at the start of the function.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Known {
    Nothing,
    Number(u64),
    Stack(i64),
    /// The address the function returns to.
    Return,
    /// Somewhere in a table of constants that starts here.
    InTable(u64),
    /// Some entry of the table that starts here.
    Entry(u64),
}
use Known::*;

/// The registers, and which words of the stack hold the return address.
#[derive(Clone, PartialEq)]
struct State {
    regs: [Known; 32],
    saved: BTreeSet<i64>,
}

/// What a call of a function needs.
#[derive(Clone, Debug)]
pub struct Function {
    /// The bytes below `sp` at the call, all further calls included.
    pub depth: u64,
    /// The bytes it takes itself where it is deepest, and the function it calls there.
    pub own: u64,
    pub calls: Option<u64>,
    /// Some path comes back.
    returns: bool,
}

pub struct Stack {
    pub functions: BTreeMap<u64, Function>,
    /// Every instruction that can run.
    pub reached: BTreeSet<u64>,
    /// The jumps through a table, with the targets of each.
    pub tables: BTreeMap<u64, Vec<u64>>,
    /// The functions being followed, each called by the one before.
    open: Vec<u64>,
}

impl Stack {
    /// The stack a script needs from its entry point on, or why that isn't known.
    pub fn of(elf: &Elf, entry: u64) -> Result<Stack, String> {
        let mut stack =
            Stack { functions: BTreeMap::new(), reached: BTreeSet::new(), tables: BTreeMap::new(), open: vec![] };
        stack.follow(elf, entry)?;
        Ok(stack)
    }

    /// The calls that go deepest from this function on, each with the bytes the function takes itself.
    pub fn deepest(&self, from: u64) -> Vec<(u64, u64)> {
        let next = |at: &u64| self.functions[at].calls;
        std::iter::successors(Some(from), next).map(|at| (at, self.functions[&at].own)).collect()
    }

    fn follow(&mut self, elf: &Elf, entry: u64) -> Result<Function, String> {
        if let Some(known) = self.functions.get(&entry) {
            return Ok(known.clone());
        }
        if let Some(first) = self.open.iter().position(|f| *f == entry) {
            let circle: Vec<String> = self.open[first..].iter().map(|f| format!("{f:#x}")).collect();
            return Err(format!("recursion: {} calls {entry:#x}", circle.join(" calls ")));
        }
        self.open.push(entry);
        let mut regs = [Nothing; 32];
        (regs[0], regs[RA], regs[SP]) = (Number(0), Return, Stack(0));
        let mut states = BTreeMap::from([(entry, State { regs, saved: BTreeSet::new() })]);
        let mut left = vec![entry];
        let mut found = Function { depth: 0, own: 0, calls: None, returns: false };
        while let Some(at) = left.pop() {
            for (to, state) in self.step(elf, at, states[&at].clone(), &mut found)? {
                let met = match states.get(&to) {
                    Some(before) => before.meet(&state).ok_or(format!("two frames meet at {to:#x}"))?,
                    None => state,
                };
                if states.get(&to) != Some(&met) {
                    states.insert(to, met);
                    left.push(to);
                }
            }
        }
        self.open.pop();
        self.functions.insert(entry, found.clone());
        Ok(found)
    }

    /// Where an instruction leads to within the function.
    fn step(&mut self, elf: &Elf, at: u64, mut s: State, f: &mut Function) -> Result<Vec<(u64, State)>, String> {
        let wrong = |what: &str| Err(format!("{what} at {at:#x}"));
        let Some(bytes) = elf.constant(at, 2).filter(|_| is_code(elf, at)) else { return wrong("no code") };
        let Instruction { op, rd, rs1, rs2, imm, length } = elf.instruction(at);
        self.reached.insert(at);
        let (a, b, next) = (s.regs[rs1], s.regs[rs2], at + length);
        let result = match op {
            Op::Alu(op) => compute(elf, op, a, b),
            Op::AluImm(op) => compute(elf, op, a, Number(imm as u64)),
            Op::Lui => Number(imm as u64),
            Op::Auipc => Number(at.wrapping_add_signed(imm)),
            Op::Load { bytes, .. } => match add(elf, a, Number(imm as u64)) {
                Stack(place) if place < s.sp() => return wrong("a load below sp"),
                Stack(place) if bytes == 8 && s.saved.contains(&place) => Return,
                InTable(table) if bytes == 8 => Entry(table),
                _ => Nothing,
            },
            Op::Store { bytes } => {
                if let Stack(place) = add(elf, a, Number(imm as u64)) {
                    if place < s.sp() {
                        return wrong("a store below sp");
                    }
                    if place + bytes > 0 {
                        return wrong("a store into the frame of the caller");
                    }
                    s.saved.retain(|word| word + 8 <= place || place + bytes <= *word);
                    if bytes == 8 && b == Return {
                        s.saved.insert(place);
                    }
                }
                return Ok(vec![(next, s)]);
            }
            Op::Branch(_) => return Ok(vec![(at.wrapping_add_signed(imm), s.clone()), (next, s)]),
            Op::Jal => return self.jump(elf, vec![at.wrapping_add_signed(imm)], rd, next, s, f),
            Op::Jalr => {
                let targets = match add(elf, a, Number(imm as u64)) {
                    Return if rd != 0 => return wrong("a call of the return address"),
                    Return if s.sp() != 0 => return wrong(&format!("a return with sp off by {}", s.sp())),
                    Return => {
                        f.returns = true;
                        return Ok(vec![]);
                    }
                    Number(to) => vec![to & !1],
                    Entry(table) => {
                        // A table ends where something else than an address of code stands.
                        let words = (table..).step_by(8).map_while(|at| elf.constant(at, 8));
                        let words = words.map(|word| u64::from_le_bytes(word.try_into().unwrap()));
                        let targets: Vec<u64> = words.take_while(|to| is_code(elf, *to)).collect();
                        self.tables.insert(at, targets.clone());
                        targets
                    }
                    _ => vec![],
                };
                if targets.is_empty() {
                    return wrong("a jump to an unknown place");
                }
                return self.jump(elf, targets, rd, next, s, f);
            }
            Op::Ecall => {
                // the exit syscall ends the script, all others answer
                let exits = s.regs[A7] == Number(EXIT);
                s.regs[A0] = Nothing;
                return Ok(if exits { vec![] } else { vec![(next, s)] });
            }
            // the padding behind a call that doesn't return stops the VM
            Op::Unknown if bytes == [0, 0] => return Ok(vec![]),
            Op::Unknown => return wrong("an instruction the decoder doesn't know"),
        };
        if rd == SP {
            let Stack(sp) = result else { return wrong("sp changed by an unknown number") };
            let own = sp.min(0).unsigned_abs();
            if own > f.depth {
                (f.depth, f.own, f.calls) = (own, own, None);
            }
        }
        if rd != 0 {
            s.regs[rd] = result;
        }
        Ok(vec![(next, s)])
    }

    /// A jump stays in the function. A call comes back, if the function called ever does, with `sp` as it was.
    fn jump(
        &mut self,
        elf: &Elf,
        targets: Vec<u64>,
        rd: usize,
        next: u64,
        mut s: State,
        f: &mut Function,
    ) -> Result<Vec<(u64, State)>, String> {
        if rd == 0 {
            return Ok(targets.into_iter().map(|to| (to, s.clone())).collect());
        }
        if rd != RA {
            return Err(format!("a call that keeps its return address in register {rd}, before {next:#x}"));
        }
        let own = s.sp().min(0).unsigned_abs();
        let mut returns = false;
        for to in targets {
            let called = self.follow(elf, to)?;
            returns |= called.returns;
            if own + called.depth > f.depth {
                (f.depth, f.own, f.calls) = (own + called.depth, own, Some(to));
            }
        }
        let sp = s.regs[SP];
        s.regs = [Nothing; 32];
        (s.regs[0], s.regs[SP]) = (Number(0), sp);
        Ok(if returns { vec![(next, s)] } else { vec![] })
    }
}

impl State {
    fn sp(&self) -> i64 {
        let Stack(sp) = self.regs[SP] else { unreachable!("step lets nothing else into sp") };
        sp
    }

    /// What holds in both. Nothing if the frames differ.
    fn meet(&self, other: &State) -> Option<State> {
        let both = |r: usize| if self.regs[r] == other.regs[r] { self.regs[r] } else { Nothing };
        let saved = self.saved.intersection(&other.saved).copied().collect();
        (self.sp() == other.sp()).then(|| State { regs: std::array::from_fn(both), saved })
    }
}

fn is_code(elf: &Elf, at: u64) -> bool {
    let code = elf.code();
    at.is_multiple_of(2) && (code.start..code.start + code.data.len() as u64).contains(&at)
}

fn compute(elf: &Elf, op: Alu, a: Known, b: Known) -> Known {
    match (op, a, b) {
        (Alu::Add, ..) => add(elf, a, b),
        (_, Number(a), Number(b)) => alu(op, &a.into(), &b.into()).known().map_or(Nothing, Number),
        _ => Nothing,
    }
}

fn add(elf: &Elf, a: Known, b: Known) -> Known {
    match (a, b) {
        (Number(a), Number(b)) => Number(a.wrapping_add(b)),
        (known, Number(0)) | (Number(0), known) => known,
        (Stack(offset), Number(n)) | (Number(n), Stack(offset)) => Stack(offset.wrapping_add_unsigned(n)),
        // an index into constants
        (Nothing, Number(table)) | (Number(table), Nothing) if elf.constant(table, 8).is_some() => InTable(table),
        _ => Nothing,
    }
}
