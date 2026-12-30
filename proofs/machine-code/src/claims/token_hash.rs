//! The routine that hashes the script of the token in iCKB Logic is BLAKE2b-256 with the personalization
//! "ckb-default-hash", for any 89 bytes, the length of that script.
//!
//! Code and reference run over the same unknown message. Every sum and every exclusive or gets one name per set of
//! operands, whatever the order, so two results are the same term only if they are the same function of the message.
//! The reference itself is checked against another implementation, for every length a block can have.
use crate::checks::random::Random;
use crate::engine::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// The bytes of the token script.
pub const LENGTH: usize = 89;
pub const PERSONALIZATION: &[u8; 16] = b"ckb-default-hash";

/// A sum or an exclusive or: how often each operand occurs in it, by the number of its term, and a constant.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Sum {
    op: Alu,
    operands: BTreeMap<usize, u64>,
    constant: u64,
}

/// The names given so far. All terms are kept, so that their numbers stay theirs.
#[derive(Default)]
struct Names {
    of: HashMap<Sum, Bv>,
    meaning: HashMap<usize, Sum>,
    terms: HashMap<usize, Bv>,
}

impl Names {
    /// An operand as a sum. One named before is taken apart again.
    fn parts(&mut self, op: Alu, v: &Value) -> Sum {
        let Value::Term(t) = v else { return Sum { op, operands: BTreeMap::new(), constant: v.known().unwrap() } };
        match self.meaning.get(&id(t)) {
            Some(sum) if sum.op == op => sum.clone(),
            _ => {
                self.terms.insert(id(t), t.clone());
                Sum { op, operands: [(id(t), 1)].into(), constant: 0 }
            }
        }
    }

    fn name(&mut self, op: Alu, a: &Value, b: &Value) -> Value {
        let (mut sum, other) = (self.parts(op, a), self.parts(op, b));
        sum.constant =
            if op == Alu::Add { sum.constant.wrapping_add(other.constant) } else { sum.constant ^ other.constant };
        for (t, n) in other.operands {
            *sum.operands.entry(t).or_default() += n;
        }
        if op == Alu::Xor {
            sum.operands.retain(|_, n| *n % 2 == 1);
            sum.operands.values_mut().for_each(|n| *n = 1);
        }
        match (sum.constant, sum.operands.iter().next()) {
            (constant, None) => return constant.into(),
            (0, Some((t, 1))) if sum.operands.len() == 1 => return Value::Term(self.terms[t].clone()),
            _ => {}
        }
        if let Some(name) = self.of.get(&sum) {
            return Value::Term(name.clone());
        }
        let name = unknown(format!("{op:?}{}", self.of.len()), 64);
        self.meaning.insert(id(&name), sum.clone());
        self.terms.insert(id(&name), name.clone());
        self.of.insert(sum, name.clone());
        Value::Term(name)
    }
}

type Shared = Rc<RefCell<Names>>;

fn numbered(names: &Shared, op: Alu, a: &Value, b: &Value) -> Option<Value> {
    let number = |v: &Value| matches!(v, Value::Known(_) | Value::Term(_));
    let both_known = a.known().is_some() && b.known().is_some();
    let ours = matches!(op, Alu::Add | Alu::Xor) && number(a) && number(b) && !both_known;
    ours.then(|| names.borrow_mut().name(op, a, b))
}

const IV: [u64; 8] = [
    0x6a09e667f3bcc908,
    0xbb67ae8584caa73b,
    0x3c6ef372fe94f82b,
    0xa54ff53a5f1d36f1,
    0x510e527fade682d1,
    0x9b05688c2b3e6c1f,
    0x1f83d9abfb41bd6b,
    0x5be0cd19137e2179,
];
const SIGMA: [[usize; 16]; 10] = [
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
    [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
    [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
    [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
    [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
    [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
    [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
    [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
    [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
    [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];
/// The columns and diagonals a round mixes.
const MIXED: [[usize; 4]; 8] = [
    [0, 4, 8, 12],
    [1, 5, 9, 13],
    [2, 6, 10, 14],
    [3, 7, 11, 15],
    [0, 5, 10, 15],
    [1, 6, 11, 12],
    [2, 7, 8, 13],
    [3, 4, 9, 14],
];

/// RFC 7693 for a message of one block: 32 bytes of output, no key, the personalization in the parameters.
fn blake2b_256(names: &Shared, message: &[Cell]) -> Vec<Value> {
    let op = |op: Alu, a: &Value, b: &Value| numbered(names, op, a, b).unwrap_or_else(|| alu(op, a, b));
    let (add, xor) = (|a: &Value, b: &Value| op(Alu::Add, a, b), |a: &Value, b: &Value| op(Alu::Xor, a, b));
    let rotate = |v: Value, n: u64| alu(Alu::Or, &alu(Alu::Srl, &v, &n.into()), &alu(Alu::Sll, &v, &(64 - n).into()));
    let block = Block::new("message");
    let mut s = State::<()>::new(0);
    s.put(&block.at(0), message.iter().cloned().chain(std::iter::repeat_n(Cell::Byte(0), 128 - message.len())));
    let m: Vec<Value> = (0..16).map(|i| s.word(&block.at(8 * i))).collect();
    let mut h = IV;
    h[0] ^= 0x0101_0000 ^ 32;
    h[6] ^= u64::from_le_bytes(PERSONALIZATION[..8].try_into().unwrap());
    h[7] ^= u64::from_le_bytes(PERSONALIZATION[8..].try_into().unwrap());
    let mut v = [h, IV].concat();
    v[12] ^= message.len() as u64;
    v[14] ^= u64::MAX;
    let mut v: Vec<Value> = v.into_iter().map(Value::Known).collect();
    for round in 0..12 {
        let sigma = SIGMA[round % 10];
        for (i, [a, b, c, d]) in MIXED.into_iter().enumerate() {
            for (word, [first, second]) in [(sigma[2 * i], [32, 24]), (sigma[2 * i + 1], [16, 63])] {
                v[a] = add(&add(&v[a], &v[b]), &m[word]);
                v[d] = rotate(xor(&v[d], &v[a]), first);
                v[c] = add(&v[c], &v[d]);
                v[b] = rotate(xor(&v[b], &v[c]), second);
            }
        }
    }
    (0..4).map(|i| xor(&xor(&h[i].into(), &v[i]), &v[i + 8])).collect()
}

/// The hash of CKB, from a crate the scripts don't use.
pub fn ckb_hash(message: &[u8]) -> [u8; 32] {
    let hash = blake2b_simd::Params::new().hash_length(32).personal(PERSONALIZATION).hash(message);
    hash.as_bytes().try_into().unwrap()
}

pub fn prove(files: &Files) -> Vec<Statement> {
    let mut random = Random::new(1, "message");
    let names = Shared::default();
    for n in 0..=128 {
        let message = random.bytes(n);
        let words = blake2b_256(&names, &message.iter().copied().map(Cell::Byte).collect::<Vec<_>>());
        let ours: Vec<u8> = words.iter().flat_map(|w| w.known().unwrap().to_le_bytes()).collect();
        assert_eq!(ours, ckb_hash(&message), "the reference");
    }

    let code = Code::new(files, Script::IckbLogic);
    let mut ex = code.exec_with_c::<()>();
    ex.max_steps = 100_000;
    let shared = names.clone();
    ex.arithmetic = Some(Rc::new(move |op, a, b| numbered(&shared, op, a, b)));
    let (out, message) = (Block::new("out"), Block::new("message"));
    let mut s = enter(code.at.blake2b_256, [out.at(0).into(), message.at(0).into(), LENGTH.into()]);
    // the initialization vector lies in writable data
    let loaded = Rc::new(Loaded { elf: code.elf.clone(), read: Default::default() });
    s.content(&Block::globals()).loaded = Some(loaded.clone());
    let bytes: Vec<Cell> = (0..LENGTH as i64).map(|o| Cell::Term(message.untouched(o))).collect();
    let e = ex.run_to_one(s);
    returned_writing(&e, &[&out]);
    assert_eq!(e.written(&out), (0..32).collect());
    for (i, word) in (0..).zip(blake2b_256(&names, &bytes)) {
        assert!(e.word(&out.at(8 * i)).same(word), "word {i}");
    }
    let text = "iCKB Logic: the hash routine is BLAKE2b-256 personalized with ckb-default-hash, for any 89 bytes";
    let mut statement = Statement::new("hash", text).with(code.script, [&ex]);
    statement.reads = loaded.read.take();
    vec![statement]
}
