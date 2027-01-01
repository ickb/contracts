//! The source next to the machine code: a statement follows the decisions of the source on each path of the code.
use super::exec::*;
use super::proof::*;
use super::syscalls::*;
use super::terms::*;
use std::collections::VecDeque;
use z3::ast::{Ast, Bool};
use z3::SatResult;

/// Why a statement stops following the source on a path.
pub enum Stop {
    /// The source is done here, and the code agrees.
    Done,
    /// The path leaves this condition open, since the code may merge or reorder tests: both sides are looked at apart.
    Split(Bool),
}

/// Takes a decision of the source on a path: what the path says about the condition.
pub fn decide(path: &[Bool], condition: &Bool) -> Result<bool, Stop> {
    let condition = condition.simplify();
    if let Some(known) = condition.as_bool() {
        return Ok(known);
    }
    for (known, goal) in [(true, condition.clone()), (false, condition.not())] {
        match check(&goal, path) {
            Verdict::Proven => return Ok(known),
            Verdict::Counterexample(_) => {}
            Verdict::Undecided(why) => std::panic::panic_any(Failure::undecided("a decision of the source", &why)),
        }
    }
    Err(Stop::Split(condition))
}

/// `follow` on every case of this path that the source tells apart. `given` holds on all of them.
pub fn by_source<N: Clone + Default>(
    s: &State<N>,
    given: &[Bool],
    mut follow: impl FnMut(State<N>) -> Result<(), Stop>,
) {
    let mut open = vec![vec![]];
    while let Some(case) = open.pop() {
        let mut t = s.clone();
        t.path.extend(given.iter().chain(&case).cloned());
        let solver = solver(0xffff_ffff);
        t.path.iter().for_each(|c| solver.assert(c));
        if solver.check() == SatResult::Unsat {
            continue;
        }
        if let Err(Stop::Split(condition)) = follow(t) {
            for side in [condition.clone(), condition.not()] {
                open.push([&case[..], &[side]].concat());
            }
        }
    }
}

/// The syscalls one path made, in order. Each has to be the one the source makes next, for this cell.
pub struct Requests {
    left: VecDeque<Syscall>,
    path: Vec<Bool>,
    index: Bv,
    source: Bv,
}

impl Requests {
    pub fn new<N: Clone + Default>(s: &State<N>, index: &Bv, source: impl Into<Value>) -> Requests {
        let left = s.syscalls.clone().into();
        Requests { left, path: s.path.clone(), index: index.clone(), source: source.into().term() }
    }

    fn next(&mut self, number: u64, room: usize, offset: u64) -> Syscall {
        let c = self.left.pop_front().expect("a syscall the source makes");
        assert_eq!(c.room, room, "room for the answer");
        let same = [c.number.eq(number), c.offset.eq(offset), c.index.eq(&self.index), c.source.eq(&self.source)];
        holds(&all(&same), &self.path, "the syscall the source makes");
        c
    }

    pub fn load(&mut self, number: u64, room: usize) -> Syscall {
        self.next(number, room, 0)
    }

    pub fn load_from(&mut self, number: u64, offset: u64, room: usize) -> Syscall {
        self.next(number, room, offset)
    }

    pub fn load_field(&mut self, number: u64, field: u64, room: usize) -> Syscall {
        let c = self.next(number, room, 0);
        holds(&c.field.eq(field), &self.path, "the field the source loads");
        c
    }

    pub fn over(&self) {
        assert!(self.left.is_empty(), "a syscall the source doesn't make");
    }
}
