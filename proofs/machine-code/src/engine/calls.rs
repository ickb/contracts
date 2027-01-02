//! Calls that stand for what is proven of a function, instead of running its code again.
use super::exec::*;
use super::terms::*;
use z3::ast::Bool;

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, serde::Serialize, serde::Deserialize)]
pub enum Routine {
    Memcpy,
    Memset,
    Memcmp,
    Memmove,
}

/// The length of a call in a proof that doesn't know it. claims/any_length.rs proves every length at once.
pub const ANY_LENGTH: u64 = u64::MAX;

type States<N> = Vec<State<N>>;

/// Back from a call with these results. Every other register the function may change holds anything.
pub fn back<N: Clone + Default + 'static>(ex: &mut Exec<N>, mut s: State<N>, results: &[Value]) -> State<N> {
    let Some(to) = s.regs[RA].known() else { unsupported("an unknown return address") };
    for r in CALLER_SAVED {
        s.regs[r] = Value::Term(ex.fresh("any", 64));
    }
    for (i, v) in results.iter().enumerate() {
        s.regs[A0 + i] = v.clone();
    }
    s.pc = to;
    s
}

pub fn panics<N>(_: &mut Exec<N>, mut s: State<N>) -> States<N> {
    s.pc = PANIC;
    vec![s]
}

/// The known length a routine is called with. The summary checks that claims/c_routines.rs proves it.
fn length<N: Clone + Default + 'static>(ex: &mut Exec<N>, s: &State<N>, routine: Routine) -> usize {
    let Some(n) = s.regs[A2].known() else { unsupported("an unknown length") };
    ex.lengths.insert((routine, 0, n));
    n as usize
}

/// What callers use of the result of memcmp, proven in claims/c_routines.rs: it fits an int, is 0 only if all bytes are
/// equal, and negative only if x comes first in byte order.
pub fn memcmp_facts(x: &[Bv], y: &[Bv], v: &Bv) -> Vec<Bool> {
    let (x, y) = (big_endian(x), big_endian(y));
    vec![v.eq(v.extract(31, 0).sign_ext(32)), v.eq(0).eq(x.eq(&y)), v.bvslt(0).eq(x.bvult(&y))]
}

fn terms(cells: Vec<Cell>) -> Vec<Bv> {
    cells.iter().map(Cell::term).collect()
}

pub fn memcmp<N: Clone + Default + 'static>(ex: &mut Exec<N>, mut s: State<N>) -> States<N> {
    let n = length(ex, &s, Routine::Memcmp);
    assert!(n == 4 || n == 32, "memcmp_facts is proven for these lengths");
    let [x, y] = [A0, A1].map(|r| terms(ex.cells(&s, &ex.place_in(&s, r), n)));
    let v = ex.fresh("memcmp", 64);
    s.path.extend(memcmp_facts(&x, &y, &v));
    vec![back(ex, s, &[Value::Term(v)])]
}

/// `[u8; 32] == [u8; 32]`, proven in claims/ickb_cells.rs.
pub fn array_eq<N: Clone + Default + 'static>(ex: &mut Exec<N>, s: State<N>) -> States<N> {
    let [x, y] = [A0, A1].map(|r| little_endian(&terms(ex.cells(&s, &ex.place_in(&s, r), 32))));
    let equal = yes_or_no(&x.eq(y));
    vec![back(ex, s, &[equal.into()])]
}

fn copy<N: Clone + Default + 'static>(
    ex: &mut Exec<N>,
    mut s: State<N>,
    to: Place,
    from: Place,
    n: usize,
) -> States<N> {
    let cells = ex.cells(&s, &from, n);
    if to.block == Block::globals() {
        ex.write_global(to.offset as u64, n);
    }
    s.put(&to, cells);
    vec![back(ex, s, &[to.into()])]
}

pub fn memcpy<N: Clone + Default + 'static>(ex: &mut Exec<N>, s: State<N>) -> States<N> {
    let n = length(ex, &s, Routine::Memcpy);
    let (to, from) = (ex.place_in(&s, A0), ex.place_in(&s, A1));
    if to.block == from.block && to.offset.abs_diff(from.offset) < n as u64 {
        unsupported("memcpy between places that overlap");
    }
    copy(ex, s, to, from, n)
}

pub fn memmove<N: Clone + Default + 'static>(ex: &mut Exec<N>, s: State<N>) -> States<N> {
    let (to, from) = (ex.place_in(&s, A0), ex.place_in(&s, A1));
    if to.block != from.block {
        return memcpy(ex, s); // memmove hands such blocks over to memcpy
    }
    let Some(n) = s.regs[A2].known() else { unsupported("an unknown length") };
    ex.lengths.insert((Routine::Memmove, to.offset - from.offset, n));
    copy(ex, s, to, from, n as usize)
}

pub fn memset<N: Clone + Default + 'static>(ex: &mut Exec<N>, mut s: State<N>) -> States<N> {
    let (n, to) = (length(ex, &s, Routine::Memset), ex.place_in(&s, A0));
    if to.block == Block::globals() {
        ex.write_global(to.offset as u64, n);
    }
    let byte = cells_of(&s.regs[A1]).swap_remove(0);
    s.put(&to, vec![byte; n]);
    vec![back(ex, s, &[to.into()])]
}
