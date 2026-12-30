//! Values the machine code works on, and the terms of the solver they are made of.
use std::fmt;
use std::rc::Rc;
use z3::ast::{Ast, Bool, Int};
use z3::{FuncDecl, Sort};

pub type Bv = z3::ast::BV;

/// An unknown number of this many bits. The same name is the same number.
pub fn unknown(name: impl Into<String>, bits: u32) -> Bv {
    Bv::new_const(name.into(), bits)
}

pub fn number(v: u128, bits: u32) -> Bv {
    match u64::try_from(v) {
        Ok(v) => Bv::from_u64(v, bits),
        Err(_) => Bv::from_str(bits, &v.to_string()).unwrap(),
    }
}

/// `v` with zeros in front, so that it has `bits` bits.
pub fn wide(v: &Bv, bits: u32) -> Bv {
    v.zero_ext(bits - v.get_size())
}

pub fn yes_or_no(c: &Bool) -> Bv {
    c.ite(&number(1, 64), &number(0, 64))
}

pub fn all<'a>(cs: impl IntoIterator<Item = &'a Bool>) -> Bool {
    Bool::and(&cs.into_iter().cloned().collect::<Vec<_>>())
}

pub fn any<'a>(cs: impl IntoIterator<Item = &'a Bool>) -> Bool {
    Bool::or(&cs.into_iter().cloned().collect::<Vec<_>>())
}

/// Bytes, the lowest first, as one number.
pub fn little_endian(bytes: &[Bv]) -> Bv {
    let mut bytes = bytes.iter().rev();
    let first = bytes.next().unwrap().clone();
    bytes.fold(first, |high, low| high.concat(low)).simplify()
}

pub fn big_endian(bytes: &[Bv]) -> Bv {
    let bytes: Vec<Bv> = bytes.iter().rev().cloned().collect();
    little_endian(&bytes)
}

pub fn is_true(c: &Bool) -> bool {
    c.simplify().as_bool() == Some(true)
}

/// 2^k over the integers.
pub fn power(k: u32) -> Int {
    (0..k / 63).fold(Int::from_u64(1 << (k % 63)), |p, _| p * Int::from_u64(1 << 63))
}

/// A block of memory somewhere, apart from all others. Its address is unknown, but for the lowest bits where a proof
/// fixes them. A block is its name.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Block {
    pub name: Rc<str>,
    /// The address modulo a power of two: (remainder, modulus).
    aligned: Option<(u64, u64)>,
}

impl Block {
    pub fn new(name: impl AsRef<str>) -> Block {
        Block { name: name.as_ref().into(), aligned: None }
    }

    pub fn aligned(name: &str, remainder: u64, modulus: u64) -> Block {
        Block { name: name.into(), aligned: Some((remainder, modulus)) }
    }

    /// The writable data of the script itself, where offsets are addresses.
    pub fn globals() -> Block {
        Block::new("globals")
    }

    pub fn stack() -> Block {
        Block::new("stack")
    }

    pub fn at(&self, offset: i64) -> Place {
        Place { block: self.clone(), offset }
    }

    pub fn address(&self) -> Bv {
        unknown(format!("&{}", self.name), 64)
    }

    /// The byte at this offset if nobody wrote it.
    pub fn untouched(&self, offset: i64) -> Bv {
        unknown(format!("{}[{}]", self.name, offset), 8)
    }

    /// The number in `n` bytes at this offset if nobody wrote them.
    pub fn untouched_number(&self, offset: i64, n: i64) -> Bv {
        little_endian(&(offset..offset + n).map(|o| self.untouched(o)).collect::<Vec<_>>())
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Place {
    pub block: Block,
    pub offset: i64,
}

impl Place {
    pub fn plus(&self, offset: i64) -> Place {
        self.block.at(self.offset + offset)
    }
}

impl fmt::Debug for Place {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}{:+#x}", self.block.name, self.offset)
    }
}

/// What a register holds.
#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Known(u64),
    /// 64 bits.
    Term(Bv),
    At(Place),
    /// Only the lowest bits are known, as in minus an address: (their value, modulus).
    LowBits(u64, u64),
}
use Value::*;

impl Value {
    /// A term as a value, a plain number if it is one.
    pub fn of(term: Bv) -> Value {
        let term = term.simplify();
        assert_eq!(term.get_size(), 64);
        term.as_u64().map_or(Term(term), Known)
    }

    pub fn term(&self) -> Bv {
        match self {
            Known(v) => number(*v as u128, 64),
            Term(t) => t.clone(),
            At(p) => p.block.address() + p.offset,
            LowBits(..) => unsupported("a value of which only the lowest bits are known"),
        }
    }

    pub fn known(&self) -> Option<u64> {
        if let Known(v) = self {
            Some(*v)
        } else {
            None
        }
    }

    /// Equal whatever the unknowns are, as far as rewriting shows without a search.
    pub fn same(&self, other: impl Into<Value>) -> bool {
        let other = other.into();
        match (self, &other) {
            _ if *self == other => true,
            (Known(_), Known(_)) | (LowBits(..), _) | (_, LowBits(..)) | (At(_), At(_)) => false,
            _ => is_true(&self.eq(other)),
        }
    }

    pub fn eq(&self, other: impl Into<Value>) -> Bool {
        match (self, other.into()) {
            (At(a), At(b)) if a.block == b.block => Bool::from_bool(a.offset == b.offset),
            (a, b) => a.term().eq(b.term()),
        }
    }
}

macro_rules! into_value {
    ($($from:ty: $v:ident => $value:expr),* $(,)?) => {
        $(impl From<$from> for Value { fn from($v: $from) -> Value { $value } })*
    };
}
into_value!(
    u64: v => Known(v), i64: v => Known(v as u64), i32: v => Known(v as i64 as u64), usize: v => Known(v as u64),
    Bv: v => Value::of(v), &Bv: v => Value::of(v.clone()), Place: v => At(v), &Place: v => At(v.clone()),
    &Value: v => v.clone(),
);

/// What the executor can't decide stops the proof: it never guesses.
#[derive(Debug)]
pub struct Unsupported(pub String);

pub fn unsupported(what: impl Into<String>) -> ! {
    std::panic::panic_any(Unsupported(what.into()))
}

// --- arithmetic ------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Alu {
    Add,
    Sub,
    And,
    Or,
    Xor,
    Sll,
    Srl,
    Sra,
    Slt,
    Sltu,
    Mul,
    Mulhu,
    Divu,
    Remu,
    Addw,
    Subw,
    Sllw,
    Srlw,
    Sraw,
    Mulw,
}

/// Which products and quotients are left as one unknown per pair of operands, for proofs that bring their own lemmas.
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Opaque {
    pub products: Products,
    pub quotients: bool,
}

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Products {
    #[default]
    Exact,
    OfUnknowns,
    All,
}

fn opaque(name: &str, a: &Bv, b: &Bv, bits: u32) -> Bv {
    let word = Sort::bitvector(64);
    FuncDecl::new(name, &[&word, &word], &Sort::bitvector(bits)).apply(&[a, b]).as_bv().unwrap()
}

/// All 128 bits of a * b.
pub fn product(a: &Value, b: &Value, how: Products) -> Bv {
    let both_unknown = a.known().is_none() && b.known().is_none();
    let (x, y) = (a.term(), b.term());
    match how {
        _ if a.known().is_some() && b.known().is_some() && how != Products::All => {
            number(a.known().unwrap() as u128 * b.known().unwrap() as u128, 128)
        }
        Products::Exact => wide(&x, 128) * wide(&y, 128),
        Products::OfUnknowns if !both_unknown => wide(&x, 128) * wide(&y, 128),
        // the same product whichever factor comes first
        _ if id(&x) <= id(&y) => opaque("product", &x, &y, 128),
        _ => opaque("product", &y, &x, 128),
    }
}

/// The same for equal terms, as long as one of them is in use: the solver keeps each term once.
pub fn id(t: &impl Ast) -> usize {
    t.get_z3_ast().as_ptr() as usize
}

pub fn quotient(a: &Bv, b: &Bv) -> Bv {
    opaque("quotient", a, b, 64)
}

pub fn low(v: &Bv) -> Bv {
    v.extract(63, 0).simplify()
}

pub fn high(v: &Bv) -> Bv {
    v.extract(127, 64).simplify()
}

pub fn alu(op: Alu, a: &Value, b: &Value) -> Value {
    compute(op, a, b, Opaque::default())
}

pub fn compute(op: Alu, a: &Value, b: &Value, how: Opaque) -> Value {
    if matches!(a, At(_)) || matches!(b, At(_)) {
        if let Some(v) = address_arithmetic(op, a, b) {
            return v;
        }
    }
    if matches!(a, LowBits(..)) || matches!(b, LowBits(..)) {
        if let (Alu::And, LowBits(v, modulus), Known(mask)) = (op, a, b) {
            if mask < modulus {
                return Known(v & mask);
            }
        }
        unsupported(format!("{op:?} on a value of which only the lowest bits are known"));
    }
    if let (Known(a), Known(b)) = (a, b) {
        return Known(plain(op, *a, *b));
    }
    use Alu::*;
    match (op, a, b) {
        (Add | Or | Xor, Known(0), _) => return b.clone(),
        (Add | Sub | Or | Xor | Sll | Srl | Sra, _, Known(0)) => return a.clone(),
        _ => {}
    }
    let (x, y) = (a.term(), b.term());
    let word = |v: Bv| v.sign_ext(32);
    let (x32, y32) = (x.extract(31, 0), y.extract(31, 0));
    let (by, by32) = (&y & 63u64, &y32 & 31u64);
    Value::of(match op {
        Add => x + y,
        Sub => x - y,
        And => x & y,
        Or => x | y,
        Xor => x ^ y,
        Sll => x << by,
        Srl => x.bvlshr(by),
        Sra => x.bvashr(by),
        Slt => yes_or_no(&x.bvslt(y)),
        Sltu => yes_or_no(&x.bvult(y)),
        Mul => product(a, b, how.products).extract(63, 0),
        Mulhu => product(a, b, how.products).extract(127, 64),
        // x / 0 is 2^64 - 1 for the solver too, and x % 0 is x
        Divu if how.quotients => quotient(&x, &y),
        Divu => x.bvudiv(y),
        Remu => x.bvurem(y),
        Addw => word(x32 + y32),
        Subw => word(x32 - y32),
        Mulw => word(x32 * y32),
        Sllw => word(x32 << by32),
        Srlw => word(x32.bvlshr(by32)),
        Sraw => word(x32.bvashr(by32)),
    })
}

fn plain(op: Alu, a: u64, b: u64) -> u64 {
    use Alu::*;
    let (shift, shift32, a32) = (b as u32 & 63, b as u32 & 31, a as u32);
    let word = |v: u32| v as i32 as i64 as u64;
    match op {
        Add => a.wrapping_add(b),
        Sub => a.wrapping_sub(b),
        And => a & b,
        Or => a | b,
        Xor => a ^ b,
        Sll => a << shift,
        Srl => a >> shift,
        Sra => (a as i64 >> shift) as u64,
        Slt => ((a as i64) < b as i64) as u64,
        Sltu => (a < b) as u64,
        Mul => a.wrapping_mul(b),
        Mulhu => ((a as u128 * b as u128) >> 64) as u64,
        Divu => a.checked_div(b).unwrap_or(u64::MAX),
        Remu => a.checked_rem(b).unwrap_or(a),
        Addw => word(a32.wrapping_add(b as u32)),
        Subw => word(a32.wrapping_sub(b as u32)),
        Mulw => word(a32.wrapping_mul(b as u32)),
        Sllw => word(a32 << shift32),
        Srlw => word(a32 >> shift32),
        Sraw => (a32 as i32 >> shift32) as i64 as u64,
    }
}

/// What holds for an address whatever it is: a block doesn't wrap around or start at 0. None: no shortcut.
fn address_arithmetic(op: Alu, a: &Value, b: &Value) -> Option<Value> {
    let remainder = |p: &Place| p.block.aligned.map(|(r, m)| (r.wrapping_add(p.offset as u64), m));
    match (op, a, b) {
        (Alu::Add, At(p), Known(n)) | (Alu::Add, Known(n), At(p)) => Some(At(p.plus(*n as i64))),
        (Alu::Sub, At(p), Known(n)) => Some(At(p.plus((*n as i64).wrapping_neg()))),
        (Alu::Sub, At(p), At(q)) if p.block == q.block => Some(Known((p.offset - q.offset) as u64)),
        (Alu::And, At(p), Known(u64::MAX)) | (Alu::And, Known(u64::MAX), At(p)) => Some(At(p.clone())),
        (Alu::And, At(p), Known(mask)) => remainder(p).filter(|(_, m)| mask < m).map(|(r, _)| Known(r & mask)),
        (Alu::Sltu, At(p), At(q)) if p.block == q.block => Some(Known((p.offset < q.offset) as u64)),
        (Alu::Sltu, At(_), Known(1)) => Some(Known(0)),
        (Alu::Sltu, Known(0), At(_)) => Some(Known(1)),
        (Alu::Xor, At(p), At(q)) if p == q => Some(Known(0)),
        (Alu::Xor, At(p), At(q)) if p.block == q.block => {
            remainder(p).zip(remainder(q)).map(|((r, m), (s, _))| LowBits((r ^ s) & (m - 1), m))
        }
        (Alu::Sub | Alu::Subw, Known(n), At(p)) => remainder(p).map(|(r, m)| LowBits(n.wrapping_sub(r) & (m - 1), m)),
        _ => None,
    }
}
