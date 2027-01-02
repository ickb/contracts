//! Runs machine code on unknown values, along every path it can take.
use super::decode::{decode, Condition, Instruction, Op};
use super::terms::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use z3::ast::{Ast, Bool};
use z3::{Params, SatResult, Solver};

// Places outside the code, where a run ends.
/// Where the function under proof returns to.
pub const RETURN: u64 = 0xffff_0000;
/// The code gave up. claims/stops.rs proves that the script then ends with -1.
pub const PANIC: u64 = 0xffff_0010;

/// The registers a called function may change, and those it has to restore.
pub const CALLER_SAVED: [usize; 16] = [RA, T0, T1, T2, T3, T4, T5, T6, A0, A1, A2, A3, A4, A5, A6, A7];
pub const S: [usize; 12] = [8, 9, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27];
macro_rules! registers {
    ($($name:ident = $n:expr),*) => { $(pub const $name: usize = $n;)* };
}
registers!(RA = 1, SP = 2, T0 = 5, T1 = 6, T2 = 7, S0 = 8, S1 = 9, A0 = 10, A1 = 11, A2 = 12, A3 = 13, A4 = 14);
registers!(A5 = 15, A6 = 16, A7 = 17, S2 = 18, S3 = 19, S4 = 20, S5 = 21, S6 = 22, S7 = 23, S8 = 24, S9 = 25);
registers!(S10 = 26, S11 = 27, T3 = 28, T4 = 29, T5 = 30, T6 = 31);

// --- the binary ------------------------------------------------------------------------------------------------------

pub struct Segment {
    pub start: u64,
    pub data: Vec<u8>,
    /// Its size in memory: what `data` doesn't fill is zero.
    pub size: u64,
    pub writable: bool,
    pub code: bool,
}

pub struct Elf {
    pub segments: Vec<Segment>,
}

impl Elf {
    pub fn new(file: &[u8]) -> Elf {
        let int = |at: usize, n: usize| file[at..at + n].iter().rev().fold(0u64, |v, b| v << 8 | *b as u64);
        let (headers, count) = (int(32, 8) as usize, int(56, 2) as usize);
        let segments = (0..count).map(|i| headers + 56 * i).filter(|h| int(*h, 4) == 1).map(|h| {
            let (flags, offset, start) = (int(h + 4, 4), int(h + 8, 8) as usize, int(h + 16, 8));
            let data = file[offset..offset + int(h + 32, 8) as usize].to_vec();
            Segment { start, data, size: int(h + 40, 8), writable: flags & 2 != 0, code: flags & 1 != 0 }
        });
        Elf { segments: segments.collect() }
    }

    pub fn code(&self) -> &Segment {
        self.segments.iter().find(|s| s.code).unwrap()
    }

    pub fn writable(&self) -> &Segment {
        self.segments.iter().find(|s| s.writable).unwrap()
    }

    /// Bytes nothing can write to: code and constants.
    pub fn constant(&self, at: u64, n: usize) -> Option<&[u8]> {
        let s = self.segments.iter().find(|s| !s.writable && s.start <= at && at < s.start + s.data.len() as u64)?;
        s.data.get((at - s.start) as usize..)?.get(..n)
    }

    pub fn instruction(&self, at: u64) -> Instruction {
        let code = self.code();
        let bytes = at.checked_sub(code.start).and_then(|o| code.data.get(o as usize..)).unwrap_or(&[]);
        match bytes {
            [a, b, c, d, ..] => decode(u32::from_le_bytes([*a, *b, *c, *d])),
            [a, b] => decode(u16::from_le_bytes([*a, *b]) as u32),
            _ => unsupported(format!("{at:#x} is outside the code")),
        }
    }

    /// All instructions, one behind the other.
    pub fn instructions(&self) -> BTreeMap<u64, Instruction> {
        let (mut at, end) = (self.code().start, self.code().start + self.code().data.len() as u64);
        std::iter::from_fn(|| (at < end).then(|| (at, self.instruction(at))).inspect(|(_, i)| at += i.length)).collect()
    }
}

// --- memory ----------------------------------------------------------------------------------------------------------

#[derive(Clone, PartialEq, Debug)]
pub enum Cell {
    Byte(u8),
    /// 8 bits.
    Term(Bv),
    /// Byte i of a word, so that a word that was stored whole is loaded whole.
    Part(Value, u8),
}

impl Cell {
    pub fn term(&self) -> Bv {
        match self {
            Cell::Byte(b) => number(*b as u128, 8),
            Cell::Term(t) => t.clone(),
            Cell::Part(word, i) => word.term().extract(8 * *i as u32 + 7, 8 * *i as u32).simplify(),
        }
    }

    pub fn known(&self) -> Option<u8> {
        if let Cell::Byte(b) = self {
            Some(*b)
        } else {
            self.term().as_u64().map(|b| b as u8)
        }
    }

    pub fn same(&self, other: &Cell) -> bool {
        self == other || is_true(&self.term().eq(other.term()))
    }
}

pub fn same_cells(a: &[Cell], b: &[Cell]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b))
}

/// The bytes of a word.
pub fn cells_of(word: impl Into<Value>) -> Vec<Cell> {
    match word.into() {
        Value::Known(v) => v.to_le_bytes().map(Cell::Byte).to_vec(),
        Value::LowBits(..) => unsupported("a store of a value of which only the lowest bits are known"),
        word => (0..8).map(|i| Cell::Part(word.clone(), i)).collect(),
    }
}

/// The number in these bytes, the lowest first.
fn number_in(bytes: &[u8], signed: bool) -> Value {
    let (v, spare) = (bytes.iter().rev().fold(0u64, |v, b| v << 8 | *b as u64), 64 - 8 * bytes.len() as u32);
    if signed {
        ((v << spare) as i64 >> spare).into()
    } else {
        v.into()
    }
}

/// What the writable data of a script holds when it starts.
pub struct Loaded {
    pub elf: Rc<Elf>,
    /// The offsets read before anything was written there.
    pub read: RefCell<BTreeSet<u64>>,
}

/// The content of one block. Offsets that are missing were never written.
#[derive(Clone, Default)]
pub struct Content {
    pub cells: BTreeMap<i64, Cell>,
    pub loaded: Option<Rc<Loaded>>,
    /// The block was freed: whatever it held is unknown again, under this name.
    forgotten: Option<Block>,
}

impl Content {
    fn initial(&self, offset: i64) -> Option<Cell> {
        let loaded = self.loaded.as_ref()?;
        let (segment, at) = (loaded.elf.writable(), offset as u64);
        let i = at.checked_sub(segment.start).filter(|i| *i < segment.size)?;
        loaded.read.borrow_mut().insert(at);
        Some(Cell::Byte(segment.data.get(i as usize).copied().unwrap_or(0)))
    }
}

/// A point on one path: what registers and memory hold, and the conditions that led there. `N` is what a proof notes on
/// the way.
#[derive(Clone)]
pub struct State<N = ()> {
    pub pc: u64,
    pub regs: [Value; 32],
    pub memory: BTreeMap<Block, Rc<Content>>,
    pub path: Vec<Bool>,
    pub syscalls: Vec<super::syscalls::Syscall>,
    pub notes: N,
    pub steps: usize,
}

impl<N: Clone + Default> State<N> {
    /// Nothing is known but where the code goes on.
    pub fn new(pc: u64) -> State<N> {
        let regs = std::array::from_fn(|i| if i == 0 { 0.into() } else { unknown(format!("x{i}"), 64).into() });
        let (memory, path, syscalls) = Default::default();
        State { pc, regs, memory, path, syscalls, notes: N::default(), steps: 0 }
    }

    pub fn content(&mut self, block: &Block) -> &mut Content {
        Rc::make_mut(self.memory.entry(block.clone()).or_default())
    }

    /// A freed block holds anything.
    pub fn forget(&mut self, ex: &mut Exec<N>, block: &Block)
    where
        N: 'static,
    {
        ex.fresh += 1;
        *self.content(block) =
            Content { forgotten: Some(Block::new(format!("freed#{}", ex.fresh))), ..Default::default() };
    }

    /// From this place on, the block holds anything.
    pub fn forget_from(&mut self, ex: &mut Exec<N>, p: &Place)
    where
        N: 'static,
    {
        let mut kept = self.content(&p.block).cells.clone();
        kept.retain(|o, _| *o < p.offset);
        self.forget(ex, &p.block);
        self.content(&p.block).cells = kept;
    }

    /// The offsets of this block somebody wrote to.
    pub fn written(&self, block: &Block) -> BTreeSet<i64> {
        self.memory.get(block).map(|m| m.cells.keys().copied().collect()).unwrap_or_default()
    }

    pub fn cell(&self, p: &Place) -> Cell {
        let content = self.memory.get(&p.block);
        let cell = content.and_then(|m| m.cells.get(&p.offset).cloned().or_else(|| m.initial(p.offset)));
        let name = content.and_then(|m| m.forgotten.as_ref()).unwrap_or(&p.block);
        cell.unwrap_or_else(|| Cell::Term(name.untouched(p.offset)))
    }

    pub fn cells(&self, p: &Place, n: usize) -> Vec<Cell> {
        (0..n as i64).map(|i| self.cell(&p.plus(i))).collect()
    }

    pub fn put(&mut self, p: &Place, cells: impl IntoIterator<Item = Cell>) {
        self.content(&p.block).cells.extend((p.offset..).zip(cells));
    }

    /// `n` bytes as one term.
    pub fn number(&self, p: &Place, n: usize) -> Bv {
        little_endian(&self.cells(p, n).iter().map(Cell::term).collect::<Vec<_>>())
    }

    pub fn put_bytes(&mut self, p: &Place, bytes: &[Bv]) {
        self.put(p, bytes.iter().cloned().map(Cell::Term));
    }

    pub fn store(&mut self, p: &Place, v: impl Into<Value>, n: usize) {
        self.put(p, cells_of(v).into_iter().take(n));
    }

    pub fn store_words<V: Into<Value>>(&mut self, p: &Place, words: impl IntoIterator<Item = V>) {
        for (i, v) in (0..).zip(words) {
            self.store(&p.plus(8 * i), v, 8);
        }
    }

    pub fn word(&self, p: &Place) -> Value {
        self.load(p, 8, false)
    }

    pub fn load(&self, p: &Place, n: usize, signed: bool) -> Value {
        let cells = self.cells(p, n);
        if let (8, Cell::Part(word, 0)) = (n, &cells[0]) {
            if (0..).zip(&cells).all(|(i, c)| matches!(c, Cell::Part(w, j) if *j == i && w == word)) {
                return word.clone();
            }
        }
        let bits = 8 * n as u32;
        let byte = |c: &Cell| if let Cell::Byte(b) = c { Some(*b) } else { None };
        if let Some(bytes) = cells.iter().map(byte).collect::<Option<Vec<u8>>>() {
            return number_in(&bytes, signed);
        }
        let v = little_endian(&cells.iter().map(Cell::term).collect::<Vec<_>>());
        Value::of(if signed { v.sign_ext(64 - bits) } else { v.zero_ext(64 - bits) })
    }
}

// --- running ---------------------------------------------------------------------------------------------------------

/// What stands in for a called function: from the state at its entry to those after its return.
pub type Call<N> = Rc<dyn Fn(&mut Exec<N>, State<N>) -> Vec<State<N>>>;
/// Arithmetic of its own for a proof that names terms in its own way. None: as usual.
pub type Arithmetic = Rc<dyn Fn(Alu, &Value, &Value) -> Option<Value>>;

pub struct Exec<N = ()> {
    pub elf: Rc<Elf>,
    pub calls: HashMap<u64, Call<N>>,
    pub stops: BTreeSet<u64>,
    pub syscall: Option<Call<N>>,
    pub opaque: Opaque,
    pub arithmetic: Option<Arithmetic>,
    pub max_steps: usize,
    /// Addresses a proof knows to be a place in a block, though the code computes them from unknowns.
    pub places: Vec<(Bv, Place)>,
    /// The instructions that ran.
    pub ran: BTreeSet<u64>,
    /// The writable addresses of the script itself that were written.
    pub written: BTreeSet<u64>,
    /// How the C routines were called.
    pub lengths: BTreeSet<(super::calls::Routine, i64, u64)>,
    fresh: u32,
}

impl<N: Clone + Default + 'static> Exec<N> {
    pub fn new(elf: &Rc<Elf>) -> Exec<N> {
        Exec {
            elf: elf.clone(),
            calls: HashMap::new(),
            stops: [RETURN, PANIC].into(),
            syscall: None,
            opaque: Opaque::default(),
            arithmetic: None,
            max_steps: 20_000,
            places: vec![],
            ran: BTreeSet::new(),
            written: BTreeSet::new(),
            lengths: BTreeSet::new(),
            fresh: 0,
        }
    }

    /// Runs `call` where the code calls the function at this address.
    pub fn replace(mut self, at: u64, call: impl Fn(&mut Exec<N>, State<N>) -> Vec<State<N>> + 'static) -> Self {
        self.calls.insert(at, Rc::new(call));
        self
    }

    /// Ends a run here too.
    pub fn stop_at(mut self, stops: impl IntoIterator<Item = u64>) -> Self {
        self.stops.extend(stops);
        self
    }

    pub fn answer_syscalls(mut self, call: impl Fn(&mut Exec<N>, State<N>) -> Vec<State<N>> + 'static) -> Self {
        self.syscall = Some(Rc::new(call));
        self
    }

    pub fn opaque(mut self, products: Products, quotients: bool) -> Self {
        self.opaque = Opaque { products, quotients };
        self
    }

    pub fn fresh(&mut self, name: &str, bits: u32) -> Bv {
        self.fresh += 1;
        unknown(format!("{name}#{}", self.fresh), bits)
    }

    /// Can this path be taken? A solver that ran out of time counts as yes, so no path is dropped without a proof.
    pub fn feasible(&self, path: &[Bool], condition: Option<&Bool>) -> bool {
        let solver = solver(5_000);
        path.iter().chain(condition).for_each(|c| solver.assert(c));
        solver.check() != SatResult::Unsat
    }

    /// The place an address points to. None: it takes a look at its possible values.
    pub fn place(&self, v: &Value) -> Option<Place> {
        match v {
            Value::At(p) => Some(p.clone()),
            Value::Known(at) => Some(Block::globals().at(*at as i64)),
            _ => self.places.iter().find_map(|(address, p)| {
                let distance = (v.term() - address).simplify().as_u64()?;
                Some(p.plus(distance as i64))
            }),
        }
    }

    pub fn place_in(&self, s: &State<N>, register: usize) -> Place {
        self.place(&s.regs[register]).unwrap_or_else(|| unsupported(format!("an address in x{register}")))
    }

    /// Follows every path from `s` to a stop.
    pub fn run(&mut self, s: State<N>) -> Vec<State<N>> {
        let (mut open, mut ends, mut first) = (vec![s], vec![], true);
        while let Some(mut s) = open.pop() {
            loop {
                if self.stops.contains(&s.pc) && !first {
                    ends.push(s);
                    break;
                }
                first = false;
                if let Some(call) = self.calls.get(&s.pc).cloned() {
                    open.extend(call(self, s));
                    break;
                }
                if !self.step(&mut s, &mut open) {
                    break;
                }
            }
        }
        ends
    }

    /// The only end of a run.
    pub fn run_to_one(&mut self, s: State<N>) -> State<N> {
        let mut ends = self.run(s);
        assert_eq!(ends.len(), 1, "one path");
        ends.pop().unwrap()
    }

    /// Runs one instruction. Other paths go to `open`. False: this one ends here.
    pub fn step(&mut self, s: &mut State<N>, open: &mut Vec<State<N>>) -> bool {
        let at = s.pc;
        let Instruction { op, rd, rs1, rs2, imm, length } = self.elf.instruction(at);
        self.ran.insert(at);
        s.steps += 1;
        if s.steps > self.max_steps {
            unsupported("too many steps");
        }
        let (a, b, next) = (s.regs[rs1].clone(), s.regs[rs2].clone(), at + length);
        let result = match op {
            Op::Alu(op) => self.compute(op, &a, &b),
            Op::AluImm(op) => self.compute(op, &a, &imm.into()),
            Op::Lui => imm.into(),
            Op::Auipc => (at as i64 + imm).into(),
            Op::Load { bytes, signed } => {
                let address = alu(Alu::Add, &a, &imm.into());
                let Some(p) = self.place(&address) else {
                    // a look-up in a table of constants
                    for (known, mut t) in self.cases(s, &address) {
                        t.regs[rd] = self.load(&t, &Block::globals().at(known as i64), bytes, signed);
                        t.pc = next;
                        open.push(t);
                    }
                    return false;
                };
                self.load(s, &p, bytes, signed)
            }
            Op::Store { bytes } => {
                let address = alu(Alu::Add, &a, &imm.into());
                let Some(p) = self.place(&address) else {
                    unsupported(format!("a store to an unknown address at {at:#x}"))
                };
                if p.block == Block::globals() {
                    self.write_global(p.offset as u64, bytes as usize);
                }
                s.store(&p, b, bytes as usize);
                s.pc = next;
                return true;
            }
            Op::Branch(condition) => return self.branch(s, open, condition, &a, &b, (at as i64 + imm) as u64, next),
            Op::Jal => {
                s.pc = (at as i64 + imm) as u64;
                next.into()
            }
            Op::Jalr => {
                let target = alu(Alu::Add, &a, &imm.into());
                if matches!(target, Value::At(_)) {
                    unsupported(format!("a jump into data at {at:#x}"));
                }
                let targets = match target {
                    Value::Known(to) => vec![(to, s.clone())],
                    _ => self.cases(s, &target),
                };
                for (to, mut t) in targets {
                    if rd != 0 {
                        t.regs[rd] = next.into();
                    }
                    t.pc = to & !1;
                    open.push(t);
                }
                return false;
            }
            Op::Ecall => {
                let Some(call) = self.syscall.clone() else { unsupported(format!("a syscall at {at:#x}")) };
                s.pc = next;
                open.extend(call(self, s.clone()));
                return false;
            }
            Op::Unknown => unsupported(format!("the instruction at {at:#x}")),
        };
        if rd != 0 {
            s.regs[rd] = result;
        }
        if op != Op::Jal {
            s.pc = next;
        }
        true
    }

    fn compute(&self, op: Alu, a: &Value, b: &Value) -> Value {
        let own = self.arithmetic.as_ref().and_then(|f| f(op, a, b));
        own.unwrap_or_else(|| compute(op, a, b, self.opaque))
    }

    pub fn write_global(&mut self, at: u64, n: usize) {
        if self.elf.constant(at, 1).is_some() {
            unsupported(format!("a store to constant data at {at:#x}"));
        }
        self.written.extend(at..at + n as u64);
    }

    pub fn load(&self, s: &State<N>, p: &Place, n: i64, signed: bool) -> Value {
        match self.constants(p, n as usize) {
            Some(bytes) => number_in(bytes, signed),
            None => s.load(p, n as usize, signed),
        }
    }

    /// The bytes there if they are code or constants.
    fn constants(&self, p: &Place, n: usize) -> Option<&[u8]> {
        (p.block == Block::globals()).then(|| self.elf.constant(p.offset as u64, n))?
    }

    pub fn cells(&self, s: &State<N>, p: &Place, n: usize) -> Vec<Cell> {
        match self.constants(p, n) {
            Some(bytes) => bytes.iter().copied().map(Cell::Byte).collect(),
            None => s.cells(p, n),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn branch(
        &self,
        s: &mut State<N>,
        open: &mut Vec<State<N>>,
        how: Condition,
        a: &Value,
        b: &Value,
        then: u64,
        next: u64,
    ) -> bool {
        use Condition::*;
        let (base, negated) = match how {
            Eq | Ne => (self.equal(a, b), how == Ne),
            Lt | Ge => (alu(Alu::Slt, a, b).eq(1), how == Ge),
            Ltu | Geu => (alu(Alu::Sltu, a, b).eq(1), how == Geu),
        };
        let condition = if negated { base.not() } else { base }.simplify();
        let otherwise = condition.not();
        let (yes, no) = match condition.as_bool() {
            Some(known) => (known, !known),
            None => (self.feasible(&s.path, Some(&condition)), self.feasible(&s.path, Some(&otherwise))),
        };
        if yes && no {
            let mut other = s.clone();
            other.path.push(otherwise);
            other.pc = next;
            open.push(other);
            s.path.push(condition);
        }
        s.pc = if yes { then } else { next };
        yes || no
    }

    fn equal(&self, a: &Value, b: &Value) -> Bool {
        match (a, b) {
            // two blocks don't start at the same address, and none starts at 0
            (Value::At(p), Value::At(q)) if p.block != q.block && p.offset == 0 && q.offset == 0 => {
                Bool::from_bool(false)
            }
            (Value::At(_), Value::Known(0)) | (Value::Known(0), Value::At(_)) => Bool::from_bool(false),
            _ => a.eq(b),
        }
    }

    /// A path for each value an unknown can have.
    fn cases(&self, s: &State<N>, v: &Value) -> Vec<(u64, State<N>)> {
        let (solver, v, mut found) = (Solver::new(), v.term(), vec![]);
        solver.set_params(&milliseconds(5_000)).unwrap();
        s.path.iter().for_each(|c| solver.assert(c));
        while found.len() < 16 && solver.check() == SatResult::Sat {
            let known = solver.get_model().unwrap().eval(&v, true).unwrap().as_u64().unwrap();
            solver.assert(v.eq(known).not());
            let mut t = s.clone();
            t.path.push(v.eq(known));
            found.push((known, t));
        }
        if solver.check() != SatResult::Unsat {
            unsupported(format!("a jump or an address with many values at {:#x}: {v}", s.pc));
        }
        found
    }
}

pub fn milliseconds(limit: u32) -> Params {
    let mut params = Params::new();
    params.set_u32("timeout", limit);
    params
}

/// A solver for bit-vectors and opaque functions.
pub fn solver(limit: u32) -> Solver {
    let solver = Solver::new_for_logic("QF_UFBV").unwrap();
    solver.set_params(&milliseconds(limit)).unwrap();
    solver
}
