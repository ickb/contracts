//! memcpy, memset, memcmp and memmove, which the other proofs take as given, at the lengths they are used with.
//!
//! The routines look at addresses only through their alignment, their order and their distance. So a block at an
//! unknown address with a known remainder stands for all addresses with that remainder: a run that looked at more would
//! fork and fail. The bytes of the routines are the same in the three scripts, so one run covers all.
use crate::engine::*;
use std::collections::BTreeMap;

/// memcpy and memset: every length up to here.
const LONGEST: usize = 360;
/// memcmp: every length up to here.
const COMPARED: usize = 64;
/// memcpy: the state of the hash, and the values of Limit Order, one and 4 to 6 in a split.
const LONG: [usize; 6] = [384, 616, 624, 2496, 3120, 3744];
/// memmove in general: every length up to here, at eight fixed addresses.
const SMALL_MOVES: i64 = 48;

/// A map makes room for one entry: k entries of this size, keys, values or children, move up by one.
fn moves() -> impl Iterator<Item = (usize, usize)> {
    [8, 16, 32, 48, 624].into_iter().flat_map(|size| (1..12).map(move |k| (size, size * k)))
}

struct Routines {
    at: At,
    copy: Exec,
    fill: Exec,
    compare: Exec,
    shift: Exec,
}

/// One script for all three: their routines are the same.
pub fn shared(files: &Files) -> Code {
    let codes = SCRIPTS.map(|script| Code::new(files, script));
    let [first, others @ ..] = codes.each_ref().map(|c| {
        let n = c.at.after_memmove - c.at.memset;
        c.elf.constant(c.at.memset, n as usize).unwrap()
    });
    assert!(others.iter().all(|bytes| *bytes == first), "the same bytes in the three scripts");
    let [code, ..] = codes;
    code
}

fn routines(files: &Files) -> Routines {
    let code = shared(files);
    let ex = || {
        let mut ex = code.exec();
        ex.max_steps = 1 << 20;
        ex
    };
    Routines { at: code.at, copy: ex(), fill: ex(), compare: ex(), shift: ex() }
}

fn unknown_bytes(name: &str, n: usize) -> Vec<Bv> {
    (0..n).map(|i| unknown(format!("{name}{i}"), 8)).collect()
}

fn holds_bytes(s: &State, p: &Place, bytes: &[Bv]) -> bool {
    s.cells(p, bytes.len()).iter().zip(bytes).all(|(c, b)| c.same(&Cell::Term(b.clone())))
}

fn range(n: usize) -> std::collections::BTreeSet<i64> {
    (0..n as i64).collect()
}

/// memcpy between two blocks apart: exactly n bytes, the source left alone.
fn copies(r: &mut Routines, n: usize) {
    let data = unknown_bytes("byte", n);
    for (to_remainder, from_remainder) in (0..8).flat_map(|a| (0..4).map(move |b| (a, b))) {
        let (to, from) = (Block::aligned("to", to_remainder, 8), Block::aligned("from", from_remainder, 4));
        let mut s = enter(r.at.memcpy, [to.at(0).into(), from.at(0).into(), n.into()]);
        s.put_bytes(&from.at(0), &data);
        let e = r.copy.run_to_one(s);
        returned_writing(&e, &[&to, &from]);
        assert!(e.path.is_empty() && e.regs[A0].same(to.at(0)), "memcpy returns the destination");
        assert!(e.written(&to) == range(n) && holds_bytes(&e, &to.at(0), &data), "memcpy {n}");
        assert!(e.written(&from) == range(n) && holds_bytes(&e, &from.at(0), &data), "memcpy leaves its source alone");
    }
}

/// The moves the maps make and the long copies, at every address.
pub fn prove_moves(files: &Files) -> Vec<Statement> {
    let r = &mut routines(files);
    for (size, n) in moves() {
        let data = unknown_bytes("byte", n);
        for remainder in 0..8 {
            let node = Block::aligned("node", remainder, 8);
            let mut s = enter(r.at.memmove, [node.at(size as i64).into(), node.at(0).into(), n.into()]);
            s.put_bytes(&node.at(0), &data);
            let e = r.shift.run_to_one(s);
            returned_writing(&e, &[&node]);
            assert!(e.regs[A0].same(node.at(size as i64)) && e.written(&node) == range(size + n), "memmove {size} {n}");
            assert!(holds_bytes(&e, &node.at(size as i64), &data), "memmove {size} {n}: moved");
            assert!(holds_bytes(&e, &node.at(0), &data[..size]), "memmove {size} {n}: the first entry stays");
        }
    }
    // blocks apart: memmove hands over to memcpy
    const BY_ITSELF: u64 = 0x16e24;
    let code = Code::new(files, Script::IckbLogic);
    let mut to_memcpy = code.exec::<()>().stop_at([r.at.memcpy, BY_ITSELF]);
    let [x, y, n] = ["x", "y", "n"].map(|name| unknown(name, 64));
    let in_memory = |v: &Bv| v.bvult(1u64 << 22);
    let apart = any(&[(&x + &n).bvule(&y), (&y + &n).bvule(&x)]);
    let mut s = enter(r.at.memmove, [&x, &y, &n].map(Value::from));
    s.path = [&x, &y, &n].map(in_memory).into();
    for e in to_memcpy.run(s) {
        match e.pc {
            RETURN => holds(&x.eq(&y), &e.path, "the same place"),
            BY_ITSELF => {
                holds(&any(&[apart.not(), n.eq(0)]), &e.path, "by itself only if they overlap, or for no bytes")
            }
            _ => assert!(
                [&x, &y, &n].iter().zip(&e.regs[A0..]).all(|(v, r)| *r == Value::Term((*v).clone()))
                    && e.regs[RA] == RETURN.into()
                    && S.iter().all(|r| e.regs[*r] == saved(*r))
                    && e.memory.is_empty(),
                "hands its arguments on"
            ),
        }
    }
    let mut s = enter(r.at.memmove, [(&x).into(), (&y).into(), 0.into()]);
    s.path = [&x, &y].map(in_memory).into();
    for e in r.shift.run(s) {
        returned_writing(&e, &[]);
        holds(&e.regs[A0].eq(&x), &e.path, "memmove of nothing");
    }
    LONG.iter().for_each(|n| copies(r, *n));
    let text = "memmove for each move the maps make, and memcpy of the longer lengths, at every address";
    let mut statement = Statement::new("moves", text).with(Script::IckbLogic, [&r.copy, &r.shift, &to_memcpy]);
    statement.proves.extend(moves().map(|(size, n)| (Routine::Memmove, size as i64, n as u64)));
    statement.proves.extend(LONG.map(|n| (Routine::Memcpy, 0, n as u64)));
    vec![statement]
}

/// What memcmp returns: the difference of the first differing pair, else 0.
fn first_difference(xs: &[Bv], ys: &[Bv]) -> Bv {
    let pairs = xs.iter().zip(ys).rev();
    pairs.fold(number(0, 64), |rest, (x, y)| x.eq(y).ite(&rest, &(wide(x, 64) - wide(y, 64))))
}

pub const PARTS: usize = 6;

pub fn prove(files: &Files, part: usize, parts: usize) -> Vec<Statement> {
    let r = &mut routines(files);
    let script = Script::IckbLogic;
    let lengths = || (part..=LONGEST).step_by(parts);
    let proves = |mut s: Statement, routine, lengths: &mut dyn Iterator<Item = usize>| {
        s.proves.extend(lengths.map(|n| (routine, 0, n as u64)));
        s
    };

    lengths().for_each(|n| copies(r, n));
    let text = format!("copies exactly n bytes and returns the destination, for all contents, n <= {LONGEST}, all addresses, blocks apart");
    let copy = proves(Statement::new("memcpy", text).with(script, [&r.copy]), Routine::Memcpy, &mut lengths());

    let (byte, mut set) = (unknown("c", 64), vec![]);
    for n in lengths() {
        for remainder in 0..8 {
            let to = Block::aligned("to", remainder, 8);
            let e = r.fill.run_to_one(enter(r.at.memset, [to.at(0).into(), (&byte).into(), n.into()]));
            returned_writing(&e, &[&to]);
            assert!(e.regs[A0].same(to.at(0)) && e.written(&to) == range(n), "memset {n}");
            for c in e.cells(&to.at(0), n) {
                if !set.contains(&c) {
                    holds(&c.term().eq(byte.extract(7, 0)), &e.path, format!("memset {n}"));
                    set.push(c);
                }
            }
        }
    }
    let text = format!("sets exactly n bytes, for all values, n <= {LONGEST}, all addresses");
    let fill = proves(Statement::new("memset", text).with(script, [&r.fill]), Routine::Memset, &mut lengths());

    let compared = || (part..=COMPARED).step_by(parts);
    for n in compared() {
        let (a, b, xs, ys) = (Block::new("a"), Block::new("b"), unknown_bytes("x", n), unknown_bytes("y", n));
        let mut s = enter(r.at.memcmp, [a.at(0).into(), b.at(0).into(), n.into()]);
        s.put_bytes(&a.at(0), &xs);
        s.put_bytes(&b.at(0), &ys);
        let ends = r.compare.run(s);
        assert_eq!(ends.len(), n + 1, "one path per place of the first difference");
        for e in ends {
            returned_writing(&e, &[&a, &b]);
            holds(&e.regs[A0].eq(first_difference(&xs, &ys)), &e.path, format!("memcmp {n}"));
        }
    }
    if part == 0 {
        for n in [4, 32] {
            let (xs, ys) = (unknown_bytes("x", n), unknown_bytes("y", n));
            holds(&all(&memcmp_facts(&xs, &ys, &first_difference(&xs, &ys))), &[], "what callers use of memcmp");
        }
    }
    let text =
        format!("first difference of unsigned bytes, 0 only if all n are equal, for all contents and n <= {COMPARED}");
    let compare = proves(Statement::new("memcmp", text).with(script, [&r.compare]), Routine::Memcmp, &mut compared());

    let globals = Block::globals();
    for n in (part as i64..=SMALL_MOVES).step_by(parts) {
        let distances: Vec<i64> = if n < 20 {
            (-n - 1..=n + 1).collect()
        } else {
            [&[-n - 1, -n, -n + 1, -17, -9, -8, -7, -3, -1, 0, 1, 2, 7, 8, 9, 16, 33, n - 1, n, n + 1][..]].concat()
        };
        let data = unknown_bytes("byte", n as usize);
        for (to, distance) in (0x20_0000i64..0x20_0008).flat_map(|to| distances.iter().map(move |d| (to, *d))) {
            let from = to + distance;
            let mut s = enter(r.at.memmove, [to.into(), from.into(), n.into()]);
            s.put_bytes(&globals.at(from), &data);
            let e = r.shift.run_to_one(s);
            returned_writing(&e, &[&globals]);
            let mut after: BTreeMap<i64, &Bv> = (from..).zip(&data).collect();
            after.extend((to..).zip(&data));
            assert!(
                e.regs[A0].same(to) && e.written(&globals) == after.keys().copied().collect(),
                "memmove {n} {distance}"
            );
            let right = |(o, b): (&i64, &&Bv)| holds_bytes(&e, &globals.at(*o), std::slice::from_ref(*b));
            assert!(after.iter().all(right), "memmove {n} {distance}");
        }
    }
    let text =
        format!("moves n <= {SMALL_MOVES} bytes between blocks that overlap either way, at eight fixed addresses");
    vec![copy, fill, compare, Statement::new("memmove", text).with(script, [&r.shift])]
}
