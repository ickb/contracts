//! Statements, and how a function is entered and left.
use super::calls::*;
use super::exec::*;
use super::scripts::*;
use super::terms::*;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Display;
use std::rc::Rc;
use z3::ast::{Ast, AstKind, Bool};
use z3::{Model, SatResult, Solver};

// --- the solver ------------------------------------------------------------------------------------------------------

/// A claim that doesn't hold, or that the solver ran out of time on.
#[derive(Debug)]
pub struct Failure {
    pub what: String,
    /// Values that break it, by the name of the unknown.
    pub counterexample: Option<BTreeMap<String, u64>>,
    /// The solver ran out of time.
    pub undecided: bool,
}

impl Failure {
    pub fn undecided(what: &str, why: &str) -> Failure {
        Failure { what: format!("{what}: undecided, {why}"), counterexample: None, undecided: true }
    }
}

/// Milliseconds for a question to the solver: far more than it needs, so a busy machine doesn't end a proof.
const LIMIT: u32 = 600_000;

pub enum Verdict {
    Proven,
    Counterexample(Model),
    Undecided(String),
}

/// Does the goal follow from what is given, for all values?
pub fn check(goal: &Bool, given: &[Bool]) -> Verdict {
    check_within(goal, given, LIMIT)
}

fn check_within(goal: &Bool, given: &[Bool], limit: u32) -> Verdict {
    let solver = if given.iter().chain([goal]).any(about_integers) { Solver::new() } else { solver(limit) };
    solver.set_params(&milliseconds(limit)).unwrap();
    given.iter().for_each(|c| solver.assert(c));
    solver.assert(goal.not());
    match solver.check() {
        SatResult::Unsat => Verdict::Proven,
        SatResult::Sat => Verdict::Counterexample(solver.get_model().unwrap()),
        SatResult::Unknown => Verdict::Undecided(solver.get_reason_unknown().unwrap_or_default()),
    }
}

/// The solver for bit-vectors doesn't take integers and quantifiers.
fn about_integers(c: &Bool) -> bool {
    let (mut seen, mut open) = (BTreeSet::new(), vec![z3::ast::Dynamic::from_ast(c)]);
    while let Some(t) = open.pop() {
        if t.kind() == AstKind::Quantifier || t.as_int().is_some() {
            return true;
        }
        if seen.insert(id(&t)) {
            open.extend(t.children());
        }
    }
    false
}

/// given => goal for all values, or the proof fails here.
pub fn holds(goal: &Bool, given: &[Bool], what: impl Display) {
    holds_within(goal, given, what, LIMIT);
}

pub fn holds_within(goal: &Bool, given: &[Bool], what: impl Display, limit: u32) {
    STEPS.with_borrow_mut(|n| *n += 1);
    if is_true(goal) {
        return;
    }
    match check_within(goal, given, limit) {
        Verdict::Proven => {}
        Verdict::Undecided(why) => std::panic::panic_any(Failure::undecided(&what.to_string(), &why)),
        Verdict::Counterexample(model) => {
            let numbers = model.iter().filter(|f| f.arity() == 0).filter_map(|f| {
                let value = model.eval(&f.apply(&[]).as_bv()?, true)?.as_u64()?;
                Some((f.name(), value))
            });
            let counterexample = Some(numbers.collect());
            std::panic::panic_any(Failure {
                what: format!("{what}: counterexample"),
                counterexample,
                undecided: false,
            });
        }
    }
}

// --- the record ------------------------------------------------------------------------------------------------------

thread_local! {
    // one process runs one proof
    static STEPS: RefCell<usize> = const { RefCell::new(0) };
    static CASES: RefCell<BTreeMap<String, usize>> = const { RefCell::new(BTreeMap::new()) };
    static FINISHED: RefCell<usize> = const { RefCell::new(0) };
}

/// How many statements are proven so far.
pub fn finished() -> usize {
    FINISHED.with_borrow(|n| *n)
}

/// Counts how a run ended. The log shows it, so that a reader sees which cases a proof met.
pub fn case(what: impl Display) {
    CASES.with_borrow_mut(|cases| *cases.entry(what.to_string()).or_default() += 1);
}

/// Something proven.
#[derive(Default, Debug, Serialize, Deserialize)]
pub struct Statement {
    pub name: String,
    pub text: String,
    pub steps: usize,
    pub cases: BTreeMap<String, usize>,
    /// The instructions its runs executed.
    pub ran: BTreeMap<Script, BTreeSet<u64>>,
    pub written: BTreeMap<Script, BTreeSet<u64>>,
    /// The calls of C routines it takes as given, and those it proves.
    pub uses: BTreeSet<(Routine, i64, u64)>,
    pub proves: BTreeSet<(Routine, i64, u64)>,
    /// The writable data it takes as the file has it.
    pub reads: BTreeSet<u64>,
}

impl Statement {
    pub fn new(name: impl Into<String>, text: impl Into<String>) -> Statement {
        let (name, text) = (name.into(), text.into());
        let (steps, cases) = (STEPS.take(), CASES.take());
        FINISHED.with_borrow_mut(|n| *n += 1);
        Statement { name, text, steps, cases, ..Default::default() }
    }

    /// Adds what these runs of a script did.
    pub fn with<'a, N: 'a>(mut self, script: Script, runs: impl IntoIterator<Item = &'a Exec<N>>) -> Statement {
        for ex in runs {
            self.ran.entry(script).or_default().extend(&ex.ran);
            self.written.entry(script).or_default().extend(&ex.written);
            self.uses.extend(&ex.lengths);
        }
        self
    }
}

// --- running a function ----------------------------------------------------------------------------------------------

/// One of the scripts, ready to run.
pub struct Code {
    pub script: Script,
    pub elf: Rc<Elf>,
    pub at: At,
}

impl Code {
    pub fn new(files: &Files, script: Script) -> Code {
        Code { script, elf: Rc::new(Elf::new(files.get(script))), at: script.functions() }
    }

    /// An executor in which every panic ends the run.
    pub fn exec<N: Clone + Default + 'static>(&self) -> Exec<N> {
        Exec::new(&self.elf).replace(self.at.panic, panics).replace(self.at.panic_fmt, panics)
    }

    /// The same, with the C routines replaced too.
    pub fn exec_with_c<N: Clone + Default + 'static>(&self) -> Exec<N> {
        let ex = self.exec().replace(self.at.memcpy, memcpy).replace(self.at.memset, memset);
        ex.replace(self.at.memcmp, memcmp).replace(self.at.memmove, memmove)
    }
}

/// What the caller has in a register it wants back.
pub fn saved(register: usize) -> Value {
    Value::Term(unknown(format!("saved_x{register}"), 64))
}

/// A call: unknown registers and stack, these arguments.
pub fn enter<N: Clone + Default>(at: u64, arguments: impl IntoIterator<Item = Value>) -> State<N> {
    let mut s = State::new(at);
    s.regs[RA] = RETURN.into();
    s.regs[SP] = Block::stack().at(0).into();
    for r in S {
        s.regs[r] = saved(r);
    }
    for (i, a) in arguments.into_iter().enumerate() {
        s.regs[A0 + i] = a;
    }
    s
}

/// The call came back: saved registers as they were, the stack of the caller untouched.
pub fn returned<N: Clone + Default>(s: &State<N>) {
    assert_eq!(s.pc, RETURN, "returns");
    assert!(s.regs[SP].same(Block::stack().at(0)) && S.iter().all(|r| s.regs[*r] == saved(*r)), "restores registers");
    assert!(s.written(&Block::stack()).iter().all(|o| *o < 0), "leaves the stack of the caller alone");
}

/// It came back and wrote to no other blocks than these.
pub fn returned_writing<N: Clone + Default>(s: &State<N>, blocks: &[&Block]) {
    returned(s);
    let other = s.memory.keys().find(|b| **b != Block::stack() && !blocks.contains(b) && !s.written(b).is_empty());
    assert!(other.is_none(), "writes to {}", &*other.unwrap().name);
}
