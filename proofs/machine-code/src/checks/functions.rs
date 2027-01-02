//! Whole functions of the deployed bytes in ckb-vm, both engines with fusion as on a node, against the same
//! specification the proofs use, written over plain numbers.
use super::random::Random;
use super::vm::{Answer, End, Run, Vm, ENGINES, STACK};
use super::Report;
use crate::claims::token_hash::ckb_hash;
use crate::engine::{Files, Script, LOAD_HEADER, SCRIPTS};
use std::collections::BTreeMap;
use std::fmt::Debug;

// free memory of the VM
pub const OUT: u64 = 0x3a_0000;
const A: u64 = 0x3a_1000;
const B: u64 = 0x3a_2000;
const MAP: u64 = 0x3a_3000;
const NODE: u64 = 0x3a_4000;
const KEY: u64 = 0x3a_8000;
const CKB: u64 = 100_000_000;

/// A counterexample of the solver: the values of the unknowns by name.
pub type Model = BTreeMap<String, u64>;

/// A function of a script, or a piece of one, that the proofs cover.
pub trait Subject {
    type Input: Debug + Clone;
    const SCRIPT: Script;

    /// An input, mostly near the limits.
    fn draw(&self, r: &mut Random) -> Self::Input;
    /// The input a counterexample stands for, where it has all of one.
    fn counterexample_input(&self, _: &Model) -> Option<Self::Input> {
        None
    }
    fn run(&self, x: &Self::Input) -> Run;
    /// Where else the code can go when it refuses the input.
    fn refusals(&self) -> Vec<u64> {
        let at = Self::SCRIPT.functions();
        vec![at.panic, at.panic_fmt]
    }
    /// What has to come out. None: it panics.
    fn wanted(&self, x: &Self::Input) -> Option<Vec<u8>>;
    fn got(&self, end: &End) -> Vec<u8>;
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An input that doesn't give what it must.
pub struct Wrong<I> {
    pub input: I,
    pub text: String,
}

pub fn wrong_inputs<S: Subject>(subject: &S, files: &Files, inputs: &[S::Input]) -> Vec<Wrong<S::Input>> {
    let mut vms = ENGINES.map(|engine| Vm::new(files.get(S::SCRIPT), 1, true, engine));
    let mut wrong = vec![];
    for x in inputs {
        let mut run = subject.run(x);
        let end_at = run.stops[0];
        run.stops.extend(subject.refusals());
        for vm in &mut vms {
            let end = vm.run(&run);
            let got = match &end.error {
                Some(e) => Err(format!("{e} at {:#x}", end.pc)),
                None if subject.refusals().contains(&end.pc) => Ok(None),
                None if end.pc == end_at && end.regs[2] == STACK => Ok(Some(subject.got(&end))),
                None => Err(format!("stops at {:#x}", end.pc)),
            };
            let want = subject.wanted(x);
            if got != Ok(want.clone()) {
                let shown = |out: &Option<Vec<u8>>| out.as_ref().map_or("a panic".into(), |bytes| hex(bytes));
                let got = got.as_ref().map_or_else(Clone::clone, shown);
                wrong.push(Wrong { input: x.clone(), text: format!("{x:?} gives {got}, not {}", shown(&want)) });
                break;
            }
        }
    }
    wrong
}

fn call(script: Script, f: u64, arguments: &[u64]) -> Run {
    Run::call(f, script.functions().main, arguments)
}

fn answer(data: &[u8]) -> Answer {
    Answer { code: 0, size: data.len() as u64, data: data.to_vec() }
}

// --- iCKB Logic ------------------------------------------------------------------------------------------------------

/// __udivti3 of a 128-bit number and a 64-bit divisor.
pub struct Division;

impl Subject for Division {
    type Input = (u128, u64);
    const SCRIPT: Script = Script::IckbLogic;

    fn draw(&self, r: &mut Random) -> (u128, u64) {
        let edges = [10, 1, u64::MAX, 1 << 32, u32::MAX as u64, (1 << 32) + 1, 1 << 63, 10u64.pow(16)];
        let d = if r.one_in(9) { (r.number(64) as u64).max(1) } else { r.pick(&edges) };
        let n = match r.below(3) {
            0 => r.number(128),
            // near a multiple of d
            1 => r.number(128).saturating_mul(d as u128).saturating_add(r.below(2) as u128 * (d as u128 - 1)),
            _ => r.number(64) * d as u128 + r.below(2) as u128 * (d as u128 - 1),
        };
        (n, d)
    }

    fn run(&self, (n, d): &(u128, u64)) -> Run {
        call(Self::SCRIPT, Self::SCRIPT.functions().udivti3, &[*n as u64, (n >> 64) as u64, *d, 0])
    }

    fn wanted(&self, (n, d): &(u128, u64)) -> Option<Vec<u8>> {
        Some((n / *d as u128).to_le_bytes().into())
    }

    fn got(&self, end: &End) -> Vec<u8> {
        [end.regs[10].to_le_bytes(), end.regs[11].to_le_bytes()].concat()
    }
}

/// deposit_to_ickb for an amount and a rate.
pub struct Conversion;

impl Subject for Conversion {
    type Input = (u64, u64);
    const SCRIPT: Script = Script::IckbLogic;

    fn draw(&self, r: &mut Random) -> (u64, u64) {
        let (one, cap) = (10u64.pow(16), 100_000 * CKB);
        let rate = match r.below(6) {
            0 => one,
            1 => one + r.below(one),
            2 => r.number(64) as u64,
            _ => r.pick(&[1, u64::MAX, 10_000_000]),
        };
        let near_cap = (cap as i64 + r.between(-20, 20)) as u128 * rate as u128 / one as u128;
        let amount = match r.below(4) {
            0 => r.number(64) as u64,
            1 => 1000 * CKB + r.below(999_000 * CKB),
            2 => near_cap as u64,
            _ => r.pick(&[u64::MAX, 0]),
        };
        (amount, rate)
    }

    fn counterexample_input(&self, model: &Model) -> Option<(u64, u64)> {
        let rate = (0..8).map(|i| model.get(&format!("data0[{i}]")).copied().unwrap_or(0) << (8 * i)).sum();
        Some((*model.get("amount")?, rate))
    }

    fn run(&self, (amount, rate): &(u64, u64)) -> Run {
        let mut run = call(Self::SCRIPT, Self::SCRIPT.functions().deposit_to_ickb, &[OUT, 3, 1, *amount]);
        run.reads = vec![(OUT, 32)];
        run.answers = vec![answer(&[&rate.to_le_bytes()[..], &[0; 32]].concat())];
        run
    }

    fn wanted(&self, (amount, rate): &(u64, u64)) -> Option<Vec<u8>> {
        let value = (*amount as u128 * 10u128.pow(16)).checked_div(*rate as u128)?;
        let cap = 100_000 * CKB as u128;
        let ickb = if value <= cap { value } else { value - (value - cap) / 10 };
        Some([&[0][..], &ickb.to_le_bytes()].concat())
    }

    fn got(&self, end: &End) -> Vec<u8> {
        assert_eq!(end.syscalls[0][..3], [LOAD_HEADER, 168, 3], "asks for the rate of this cell");
        [&end.memory[0][..1], &end.memory[0][16..]].concat()
    }
}

/// extract_receipt_data for the data of a cell.
pub struct Receipt;

impl Subject for Receipt {
    type Input = Vec<u8>;
    const SCRIPT: Script = Script::IckbLogic;

    fn draw(&self, r: &mut Random) -> Vec<u8> {
        let n = r.pick(&[0, 3, 4, 11, 12, 12, 12, 13, 40]);
        r.bytes(n)
    }

    fn counterexample_input(&self, model: &Model) -> Option<Vec<u8>> {
        Some((0..12).map(|i| model.get(&format!("data0[{i}]")).copied().unwrap_or(0) as u8).collect())
    }

    fn run(&self, data: &Vec<u8>) -> Run {
        let mut run = call(Self::SCRIPT, Self::SCRIPT.functions().extract_receipt_data, &[OUT, 2, 2]);
        run.reads = vec![(OUT, 24)];
        run.answers = vec![answer(data)];
        run
    }

    fn wanted(&self, data: &Vec<u8>) -> Option<Vec<u8>> {
        Some(if data.len() >= 12 { [&[0], &data[..12]].concat() } else { vec![1, 4] })
    }

    fn got(&self, end: &End) -> Vec<u8> {
        let m = &end.memory[0];
        if m[0] == 0 {
            [&m[..1], &m[8..12], &m[16..24]].concat()
        } else {
            m[..2].to_vec()
        }
    }
}

/// The piece of main that adds the tokens of an output to the total.
pub struct OutputTokens;

impl Subject for OutputTokens {
    type Input = (u128, u128);
    const SCRIPT: Script = Script::IckbLogic;

    fn draw(&self, r: &mut Random) -> (u128, u128) {
        let max = u64::MAX as u128;
        let tokens = [r.number(64), max, max + 1, r.number(128)];
        (r.number(128), r.pick(&tokens))
    }

    fn counterexample_input(&self, _: &Model) -> Option<(u128, u128)> {
        Some((0, 0))
    }

    fn run(&self, (total, tokens): &(u128, u128)) -> Run {
        let mut run = Run::call(0x15874, 0x1589c, &[]);
        (run.regs[18], run.regs[19]) = ((total >> 64) as u64, *total as u64);
        run.writes = vec![(STACK + 0x70, [&[0; 16][..], &tokens.to_le_bytes()].concat())];
        run
    }

    fn refusals(&self) -> Vec<u64> {
        vec![0x15b10, 0x15b5e]
    }

    fn wanted(&self, (total, tokens): &(u128, u128)) -> Option<Vec<u8>> {
        let sum = total.checked_add(*tokens).filter(|_| *tokens <= u64::MAX as u128)?;
        Some(sum.to_le_bytes().into())
    }

    fn got(&self, end: &End) -> Vec<u8> {
        [end.regs[19].to_le_bytes(), end.regs[18].to_le_bytes()].concat()
    }
}

/// inner_blake2b_256.
pub struct Blake2b;

impl Subject for Blake2b {
    type Input = Vec<u8>;
    const SCRIPT: Script = Script::IckbLogic;

    fn draw(&self, r: &mut Random) -> Vec<u8> {
        let n = if r.one_in(3) { r.between(1, 299) as usize } else { 89 };
        r.bytes(n)
    }

    fn run(&self, message: &Vec<u8>) -> Run {
        let mut run = call(Self::SCRIPT, Self::SCRIPT.functions().blake2b_256, &[OUT, A, message.len() as u64]);
        run.writes = vec![(A, message.clone())];
        run.reads = vec![(OUT, 32)];
        run
    }

    fn wanted(&self, message: &Vec<u8>) -> Option<Vec<u8>> {
        Some(ckb_hash(message).into())
    }

    fn got(&self, end: &End) -> Vec<u8> {
        end.memory[0].clone()
    }
}

// --- the 256-bit numbers of Limit Order ------------------------------------------------------------------------------

/// The lowest limb first.
type Limbs = [u64; 4];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Math {
    Add,
    Sub,
    Mul,
    Compare,
}

fn draw_limbs(r: &mut Random) -> (Limbs, Limbs) {
    // so many limbs that a product fits about half of the time
    let n = r.between(1, 4) as usize;
    let mut limbs = |n: usize| std::array::from_fn(|i| if i < n { r.edge() } else { 0 });
    let a = limbs(n);
    let ns = [4, 5 - n, 4 - n];
    let m = ns[(a[0] % 3) as usize];
    (a, limbs(m))
}

fn limb_bytes(v: &Limbs) -> Vec<u8> {
    v.iter().flat_map(|limb| limb.to_le_bytes()).collect()
}

/// The result and the carry or borrow out of the highest limb.
fn carry_through(a: &Limbs, b: &Limbs, op: fn(u64, u64) -> (u64, bool)) -> (Limbs, bool) {
    let mut carry = false;
    let limbs = std::array::from_fn(|i| {
        let ((v, first), more) = (op(a[i], b[i]), carry as u64);
        let (v, second) = op(v, more);
        carry = first || second;
        v
    });
    (limbs, carry)
}

fn multiply(a: &Limbs, b: &Limbs) -> [u64; 8] {
    let mut out = [0u64; 8];
    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let v = a[i] as u128 * b[j] as u128 + out[i + j] as u128 + carry;
            (out[i + j], carry) = (v as u64, v >> 64);
        }
        out[i + 4] = carry as u64;
    }
    out
}

impl Subject for Math {
    type Input = (Limbs, Limbs);
    const SCRIPT: Script = Script::LimitOrder;

    fn draw(&self, r: &mut Random) -> (Limbs, Limbs) {
        draw_limbs(r)
    }

    fn counterexample_input(&self, model: &Model) -> Option<(Limbs, Limbs)> {
        let limb = |name: &str, i: usize| -> u64 {
            (0..8).map(|j| model.get(&format!("{name}[{}]", 8 * i + j)).copied().unwrap_or(0) << (8 * j)).sum()
        };
        Some((std::array::from_fn(|i| limb("a", i)), std::array::from_fn(|i| limb("b", i))))
    }

    fn run(&self, (a, b): &(Limbs, Limbs)) -> Run {
        let at = Self::SCRIPT.functions();
        let f = [at.add, at.sub, at.mul, at.partial_cmp][*self as usize];
        let mut run = call(Self::SCRIPT, f, if *self == Math::Compare { &[A, B] } else { &[OUT, A, B] });
        run.writes = vec![(A, limb_bytes(a)), (B, limb_bytes(b))];
        run.reads = vec![(OUT, 32)];
        run
    }

    fn wanted(&self, (a, b): &(Limbs, Limbs)) -> Option<Vec<u8>> {
        let (limbs, over) = match self {
            Math::Add => carry_through(a, b, u64::overflowing_add),
            Math::Sub => carry_through(a, b, u64::overflowing_sub),
            Math::Mul => {
                let whole = multiply(a, b);
                (whole[..4].try_into().unwrap(), whole[4..] != [0; 4])
            }
            Math::Compare => return Some(vec![a.iter().rev().cmp(b.iter().rev()) as i8 as u8]),
        };
        (!over).then(|| limb_bytes(&limbs))
    }

    fn got(&self, end: &End) -> Vec<u8> {
        if *self == Math::Compare {
            vec![end.regs[10] as u8]
        } else {
            end.memory[0].clone()
        }
    }
}

/// The piece of main that refuses a match when the value after it is lower than before.
pub struct ValueCheck;

impl Subject for ValueCheck {
    type Input = (Limbs, Limbs);
    const SCRIPT: Script = Script::LimitOrder;

    fn draw(&self, r: &mut Random) -> (Limbs, Limbs) {
        let (a, b) = draw_limbs(r);
        if r.one_in(2) {
            (a, a)
        } else {
            (a, b)
        }
    }

    fn run(&self, (before, after): &(Limbs, Limbs)) -> Run {
        let mut run = Run::call(0x14e4e, 0x14e70, &[]);
        run.writes = vec![(STACK + 0x9b0, limb_bytes(before)), (STACK + 0x9d0, limb_bytes(after))];
        run
    }

    fn refusals(&self) -> Vec<u64> {
        vec![0x15100]
    }

    fn wanted(&self, (before, after): &(Limbs, Limbs)) -> Option<Vec<u8>> {
        before.iter().rev().le(after.iter().rev()).then(Vec::new)
    }

    fn got(&self, _: &End) -> Vec<u8> {
        vec![]
    }
}

// --- the search in a map of meta points ------------------------------------------------------------------------------

/// None or the transaction hash, and the index: ordered as Rust orders them.
pub type Point = (Option<[u8; 32]>, i64);

pub fn point_bytes((hash, index): &Point) -> Vec<u8> {
    [&index.to_le_bytes()[..], &[hash.is_some() as u8], &hash.unwrap_or_default(), &[0; 7]].concat()
}

/// BTreeMap::entry on a map that holds one key: our key, the key there.
pub struct Search<const LIMIT_ORDER: bool>;

impl<const LIMIT_ORDER: bool> Subject for Search<LIMIT_ORDER> {
    type Input = (Point, Point);
    const SCRIPT: Script = if LIMIT_ORDER { Script::LimitOrder } else { Script::OwnedOwner };

    /// Mostly equal but for one place.
    fn draw(&self, r: &mut Random) -> (Point, Point) {
        let mut hash = [0; 32];
        hash.iter_mut().for_each(|b| *b = r.pick(&[0, 0, 7]));
        let index = if r.one_in(7) { r.below(1 << 33) as i64 } else { r.pick(&[0, 1, 5, 1 << 32, (1 << 32) + 1, -1]) };
        let some = r.one_in(2);
        let ours = (some.then_some(hash), index);
        let flipped = |i: usize| {
            let mut other = hash;
            other[i] ^= 1;
            (some.then_some(other), index)
        };
        let theirs = [
            ours,
            ((!some).then_some(hash), index),
            (ours.0, index + r.pick(&[1, -1, 1 << 32])),
            flipped(31),
            flipped(0),
        ];
        (ours, r.pick(&theirs))
    }

    fn counterexample_input(&self, model: &Model) -> Option<(Point, Point)> {
        let get = |name: String| model.get(&name).copied().unwrap_or(0);
        let point = |who: &str| {
            let hash = std::array::from_fn(|i| get(format!("{who}hash{i}")) as u8);
            ((get(format!("{who}tag")) == 1).then_some(hash), get(format!("{who}index")) as i64)
        };
        Some((point(""), point("their_")))
    }

    fn run(&self, (ours, theirs): &(Point, Point)) -> Run {
        let mut run = call(Self::SCRIPT, Self::SCRIPT.functions().map_entry, &[OUT, MAP, KEY]);
        let length = NODE + crate::engine::nodes::layout(Self::SCRIPT).length as u64;
        let root = [&NODE.to_le_bytes()[..], &[0; 16]].concat();
        run.writes = vec![
            (MAP, root),
            (KEY, point_bytes(ours)),
            (NODE, point_bytes(theirs)),
            (length, vec![1, 0]),
            (OUT, vec![0; 0x60]),
        ];
        run.reads = vec![(OUT, 0x50)];
        run
    }

    /// "there", or the position our key goes to.
    fn wanted(&self, (ours, theirs): &(Point, Point)) -> Option<Vec<u8>> {
        Some(vec![match ours.cmp(theirs) {
            std::cmp::Ordering::Equal => 2,
            order => (order == std::cmp::Ordering::Greater) as u8,
        }])
    }

    fn got(&self, end: &End) -> Vec<u8> {
        let m = &end.memory[0];
        vec![if m[8] == 2 { 2 } else { m[0x48] }]
    }
}

// --- the args of a script and of the locks of the outputs ------------------------------------------------------------

/// Code hash, hash type, args.
#[derive(Clone, Debug)]
pub struct ScriptData(pub [u8; 32], pub u8, pub Vec<u8>);

impl ScriptData {
    pub fn molecule(&self) -> Vec<u8> {
        let ScriptData(code_hash, hash_type, args) = self;
        let u32s = [53 + args.len() as u32, 16, 48, 49].map(u32::to_le_bytes).concat();
        [&u32s[..], code_hash, &[*hash_type], &(args.len() as u32).to_le_bytes(), args].concat()
    }
}

// What the heap has room for: one block of 2^18 bytes is the largest. The script takes 53 bytes more than its args.
/// For this script, and for a lock with its code, a copy of the args and their length lies next to it. Above this length
/// of args both need the largest block.
const LONGEST_COPIED: usize = (1 << 17) - 4;
/// Above this one the script alone doesn't fit.
const LONGEST_LOADED: usize = (1 << 18) - 53;

/// has_empty_args of one of the scripts, for this script and the locks of the outputs.
pub struct EmptyArgs<const SCRIPT: usize>;

impl<const N: usize> Subject for EmptyArgs<N> {
    type Input = (ScriptData, Vec<ScriptData>);
    const SCRIPT: Script = SCRIPTS[N];

    /// Mostly the same code, so that one bit or the args decide.
    fn draw(&self, r: &mut Random) -> (ScriptData, Vec<ScriptData>) {
        let (code, kind) = (r.hash(), r.below(4) as u8);
        let args = |r: &mut Random| {
            let n = r.pick(&[0, 0, 0, 1, 20, 36, 203, 204, 300]);
            r.bytes(n)
        };
        let lock = |r: &mut Random| {
            let mut other = code;
            other[r.below(32) as usize] ^= 1 << r.below(8);
            match r.below(5) {
                0 => ScriptData(other, kind, args(r)),
                1 => ScriptData(code, kind ^ 1, args(r)),
                2 => ScriptData(code, kind, args(r)),
                _ => ScriptData(code, kind, vec![]),
            }
        };
        let locks = (0..r.below(4)).map(|_| lock(r)).collect();
        let own = if r.one_in(5) { args(r) } else { vec![] };
        (ScriptData(code, kind, own), locks)
    }

    fn run(&self, (own, locks): &(ScriptData, Vec<ScriptData>)) -> Run {
        let mut run = call(Self::SCRIPT, Self::SCRIPT.functions().has_empty_args, &[OUT]);
        run.reads = vec![(OUT, 9)];
        run.steps = 1 << 24; // long args take a million
        for s in [own].into_iter().chain(locks) {
            // what doesn't fit in the first 256 bytes comes with a second call
            let data = s.molecule();
            let first = data.len().min(256);
            run.answers.push(Answer { code: 0, size: data.len() as u64, data: data[..first].to_vec() });
            if first < data.len() {
                run.answers.push(answer(&data[first..]));
            }
        }
        run.answers.push(Answer { code: 1, ..Default::default() });
        run
    }

    fn refusals(&self) -> Vec<u64> {
        let at = Self::SCRIPT.functions();
        vec![at.panic, at.panic_fmt, at.out_of_memory]
    }

    fn wanted(&self, (own, locks): &(ScriptData, Vec<ScriptData>)) -> Option<Vec<u8>> {
        let same = |l: &ScriptData| (l.0, l.1) == (own.0, own.1);
        // it looks at one script after the other, up to the first that decides
        for (i, l) in [own].into_iter().chain(locks).enumerate() {
            if l.2.len() > if same(l) { LONGEST_COPIED } else { LONGEST_LOADED } {
                return None;
            }
            if same(l) && !l.2.is_empty() && (i == 0 || own.2.is_empty()) {
                return Some(vec![5, 0, 0, 0, 0, 0, 0, 0, 0]);
            }
        }
        Some(vec![5, 0, 0, 0, 0, 0, 0, 0, 1])
    }

    fn got(&self, end: &End) -> Vec<u8> {
        end.memory[0].clone()
    }
}

// --- memcpy and memset -----------------------------------------------------------------------------------------------

// free memory with room for the longest args
const FROM: u64 = 0x10_0000;
const TO: u64 = 0x20_0000;
/// So many bytes before and behind the destination have to stay as they were.
const AROUND: u64 = 16;

/// Where the bytes go and come from, next to a multiple of 8, and how many.
type Bytes = (u64, u64, usize);

fn draw_bytes(r: &mut Random) -> Bytes {
    (r.below(8), r.below(8), r.below(120) as usize)
}

/// A call that writes `n` bytes, with what it returns and the memory around them.
fn writes(f: u64, (to, _, n): &Bytes, second: u64) -> Run {
    let mut run = call(Script::IckbLogic, f, &[TO + to, second, *n as u64]);
    let all = *n + 2 * AROUND as usize;
    run.writes = vec![(TO + to - AROUND, vec![0xee; all])];
    run.reads = vec![(TO + to - AROUND, all)];
    run.steps = 1 << 24;
    run
}

fn written((to, _, _): &Bytes, bytes: Vec<u8>) -> Option<Vec<u8>> {
    let around = [0xee; AROUND as usize];
    Some([&(TO + to).to_le_bytes()[..], &around, &bytes, &around].concat())
}

fn what_it_wrote(end: &End) -> Vec<u8> {
    [&end.regs[10].to_le_bytes()[..], &end.memory[0]].concat()
}

pub struct Copy;

impl Copy {
    /// No two stretches of 8 bytes that are near each other are equal.
    fn source(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 + i / 251) as u8).collect()
    }
}

impl Subject for Copy {
    type Input = Bytes;
    const SCRIPT: Script = Script::IckbLogic;

    fn draw(&self, r: &mut Random) -> Bytes {
        draw_bytes(r)
    }

    fn run(&self, x: &Bytes) -> Run {
        let mut run = writes(Self::SCRIPT.functions().memcpy, x, FROM + x.1);
        run.writes.push((FROM + x.1, Copy::source(x.2)));
        run
    }

    fn wanted(&self, x: &Bytes) -> Option<Vec<u8>> {
        written(x, Copy::source(x.2))
    }

    fn got(&self, end: &End) -> Vec<u8> {
        what_it_wrote(end)
    }
}

/// The second number is the byte here.
pub struct Fill;

impl Subject for Fill {
    type Input = Bytes;
    const SCRIPT: Script = Script::IckbLogic;

    fn draw(&self, r: &mut Random) -> Bytes {
        draw_bytes(r)
    }

    fn run(&self, x: &Bytes) -> Run {
        // only the lowest byte counts
        writes(Self::SCRIPT.functions().memset, x, 0xabcd_ef00 + x.1)
    }

    fn wanted(&self, x: &Bytes) -> Option<Vec<u8>> {
        written(x, vec![x.1 as u8; x.2])
    }

    fn got(&self, end: &End) -> Vec<u8> {
        what_it_wrote(end)
    }
}

/// The places where the code takes another way as the args grow, from both sides: the first read is full, a script or
/// its args need a larger block, the memory runs out. In between nothing but the turns of memcpy and memset changes.
fn lengths_of_args() -> Vec<usize> {
    let blocks = (6..20).flat_map(|k| [53, 4].map(|rest| (1usize << k) - rest));
    let edges = blocks.chain([203, 300, 596_000]);
    edges.flat_map(|n| n - 1..=n + 2).chain(0..10).collect::<std::collections::BTreeSet<_>>().into_iter().collect()
}

pub const LENGTH_PARTS: usize = 4;

/// The functions whose proofs leave a length unknown, at known lengths.
pub fn check_lengths(files: &Files, part: usize) -> Report {
    let mut wrong = vec![];
    let lengths = lengths_of_args();
    let Some(script) = part.checked_sub(1) else {
        // all short lengths at all addresses, then the long ones
        let short = (0..8).flat_map(|to| (0..8).flat_map(move |from| (0..140).map(move |n| (to, from, n))));
        let long = lengths
            .iter()
            .filter(|n| **n >= 140)
            .flat_map(|n| [(0, 0), (4, 4), (1, 0), (2, 3), (7, 1)].map(|(to, from)| (to, from, *n)));
        let inputs: Vec<Bytes> = short.chain(long).collect();
        wrong.extend(wrong_inputs(&Copy, files, &inputs).iter().map(|w| format!("memcpy: {:?}", w.input)));
        wrong.extend(wrong_inputs(&Fill, files, &inputs).iter().map(|w| format!("memset: {:?}", w.input)));
        return Report::new(
            format!("memcpy and memset: {} lengths and addresses each, in both engines", inputs.len()),
            wrong,
        );
    };
    let mut inputs = vec![];
    for n in &lengths {
        let (none, some) = (ScriptData([7; 32], 1, vec![]), ScriptData([7; 32], 1, vec![9; *n]));
        let other = ScriptData([7; 32], 0, vec![9; *n]);
        inputs.extend([
            (some.clone(), vec![]),
            (none.clone(), vec![some.clone()]),
            (none.clone(), vec![other.clone()]),
            // the memory of one lock is free again for the next
            (none.clone(), vec![other.clone(), none.clone(), other.clone(), some]),
        ]);
    }
    fn one<const N: usize>(files: &Files, inputs: &[(ScriptData, Vec<ScriptData>)]) -> Vec<String> {
        // each on a new machine: a panic leaves the heap as it is
        let wrong = inputs.iter().filter(|x| !wrong_inputs(&EmptyArgs::<N>, files, std::slice::from_ref(x)).is_empty());
        let show = |s: &ScriptData| format!("hash type {} with {} bytes", s.1, s.2.len());
        wrong.map(|(own, locks)| format!("{}, {:?}", show(own), locks.iter().map(show).collect::<Vec<_>>())).collect()
    }
    wrong.extend([one::<0>, one::<1>, one::<2>][script](files, &inputs));
    let text = format!(
        "{}: has_empty_args at {} lengths of args, up to {LONGEST_COPIED} bytes on this script or its code and {LONGEST_LOADED} on \
        other locks, above that a panic",
        SCRIPTS[script],
        lengths.len()
    );
    Report::new(text, wrong)
}

pub fn check(files: &Files, runs: usize) -> Report {
    let mut wrong = vec![];
    fn one<S: Subject>(subject: S, name: &str, files: &Files, runs: usize, wrong: &mut Vec<String>) {
        let mut r = Random::new(runs as u64, name);
        let inputs: Vec<S::Input> = (0..runs).map(|_| subject.draw(&mut r)).collect();
        wrong.extend(wrong_inputs(&subject, files, &inputs).into_iter().map(|w| format!("{name}: {}", w.text)));
    }
    one(Division, "division", files, runs, &mut wrong);
    one(Conversion, "conversion", files, runs, &mut wrong);
    one(Receipt, "receipt", files, runs, &mut wrong);
    one(OutputTokens, "output tokens", files, runs, &mut wrong);
    for math in [Math::Add, Math::Sub, Math::Mul, Math::Compare] {
        one(math, "math", files, runs, &mut wrong);
    }
    one(ValueCheck, "value check", files, runs, &mut wrong);
    one(Search::<true>, "search", files, runs, &mut wrong);
    one(Search::<false>, "search", files, runs, &mut wrong);
    let slow = runs / 10; // thousands of instructions a call
    one(EmptyArgs::<0>, "args", files, slow, &mut wrong);
    one(EmptyArgs::<1>, "args", files, slow, &mut wrong);
    one(EmptyArgs::<2>, "args", files, slow, &mut wrong);
    one(Blake2b, "hash", files, slow, &mut wrong);
    Report::new(format!("15 functions and pieces of the scripts: {runs} or {slow} inputs each, in both engines"), wrong)
}
