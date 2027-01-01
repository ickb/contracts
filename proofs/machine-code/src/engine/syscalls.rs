//! What a CKB node answers.
use super::exec::*;
use super::terms::*;
use z3::ast::{Ast, Bool};

pub const LOAD_SCRIPT: u64 = 2052;
pub const LOAD_SCRIPT_HASH: u64 = 2062;
pub const LOAD_HEADER: u64 = 2072;
pub const LOAD_CELL_FIELD: u64 = 2081;
pub const LOAD_INPUT_FIELD: u64 = 2083;
pub const LOAD_CELL_DATA: u64 = 2092;
// fields of a cell
pub const CAPACITY: u64 = 0;
pub const LOCK: u64 = 2;
pub const LOCK_HASH: u64 = 3;
pub const TYPE_HASH: u64 = 5;
pub const OCCUPIED_CAPACITY: u64 = 6;
/// A field of an input.
pub const OUT_POINT: u64 = 0;

/// A syscall and its answer.
#[derive(Clone)]
pub struct Syscall {
    pub number: Value,
    pub offset: Value,
    pub index: Value,
    pub source: Value,
    pub field: Value,
    /// The size of the buffer the script offers.
    pub room: usize,
    pub code: Bv,
    /// The size of the data from the offset on.
    pub size: Bv,
    pub data: Vec<Bv>,
}

/// Partial loading (RFC 9): a0 = buffer, a1 = &length, a2 = offset, a3 = index, a4 = source, a5 = field, a7 = number.
/// On success the node sets the length to the size from the offset on, and fills the buffer up to its room.
///
/// The answer is unknown, and each kind of answer is a path of its own: success with exactly the room offered, success
/// with another size, code 1 (index out of bound), 2 (item missing), or another code. A field of a cell always fills
/// its room: that a node answers hashes with 32 bytes and capacities with 8 is assumed. Each call is noted, so that a
/// statement can name its answer.
pub fn node_answers<N: Clone + Default + 'static>(ex: &mut Exec<N>, s: State<N>) -> Vec<State<N>> {
    let (buffer, length) = (ex.place_in(&s, A0), ex.place_in(&s, A1));
    let Some(room) = s.word(&length).known() else { unsupported("an unknown length") };
    let k = s.syscalls.len();
    let data: Vec<Bv> = (0..room).map(|i| unknown(format!("data{k}[{i}]"), 8)).collect();
    let (other_code, other_size) = (unknown(format!("code{k}"), 64), unknown(format!("size{k}"), 64));
    let answer = |code: Bv, size: Bv, condition: Option<Bool>| {
        let mut t = s.clone();
        t.path.extend(condition);
        let r = &s.regs;
        let [number, offset, index, source, field] = [A7, A2, A3, A4, A5].map(|i| r[i].clone());
        t.regs[A0] = (&code).into();
        t.syscalls.push(Syscall {
            number,
            offset,
            index,
            source,
            field,
            room: room as usize,
            code,
            size,
            data: data.clone(),
        });
        t
    };
    let code = |c: u64| number(c as u128, 64);
    let mut exact = answer(code(0), code(room), None);
    exact.put_bytes(&buffer, &data);
    let mut outs = vec![exact];
    if s.regs[A7].known() != Some(LOAD_CELL_FIELD) {
        let mut t = answer(code(0), other_size.clone(), Some(other_size.eq(room).not()));
        // a byte past the end of the data keeps what the buffer held
        let kept = s.cells(&buffer, room as usize);
        let bytes =
            (0u64..).zip(&data).zip(kept).map(|((i, new), old)| other_size.bvugt(i).ite(new, &old.term()).simplify());
        t.put_bytes(&buffer, &bytes.collect::<Vec<_>>());
        t.store(&length, &other_size, 8);
        outs.push(t);
    }
    outs.extend([1, 2].map(|c| answer(code(c), other_size.clone(), None)));
    outs.push(answer(other_code.clone(), other_size, Some(other_code.bvugt(2u64))));
    outs
}
