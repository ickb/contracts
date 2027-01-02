//! memcpy and memset at any length, for callers that don't know it, as with the args of a script.
//!
//! c_routines.rs runs them whole, length by length. Here the length n is unknown. Both run a few instructions, then a
//! loop, then a few more. So there are three kinds of runs: from the entry to the loop, one turn from a state where any
//! number of bytes is done, and from the end of the loop to the return. The memory around the place a turn has reached
//! is a block of its own. That the pieces lie end to end is argued by hand: a run starts where the one before it ends.
use super::c_routines::shared;
use crate::engine::*;
use std::collections::BTreeSet;
use std::ops::Range;

/// Somewhere inside a routine: the frame of the caller, these registers, all else unknown.
fn inside(pc: u64, registers: &[(usize, Value)], path: Vec<Bool>) -> State {
    let mut s = enter(pc, []);
    s.path = path;
    registers.iter().for_each(|(r, v)| s.regs[*r] = v.clone());
    s
}

/// What no instruction of a routine touches, and no writes but to these blocks.
fn frame_kept(s: &State, returns: &Value, blocks: &[&Block]) {
    assert!(s.regs[A0].same(returns), "what it returns");
    assert!(s.regs[RA].same(RETURN) && s.regs[SP].same(Block::stack().at(0)), "the way back");
    assert!(S.iter().all(|r| s.regs[*r] == saved(*r)) && s.written(&Block::stack()).is_empty(), "registers and stack");
    assert!(s.memory.keys().all(|b| blocks.contains(&b) || s.written(b).is_empty()), "writes to another block");
}

fn registers_hold(s: &State, registers: &[(usize, Value)], what: &str) {
    let same: Vec<Bool> = registers.iter().map(|(r, v)| s.regs[*r].eq(v)).collect();
    holds(&all(&same), &s.path, what);
}

/// Wrote these bytes of `to`, each from the same place of `from`, and nothing else.
fn copied(s: &State, to: &Block, from: &Block, bytes: Range<i64>) {
    let n = (bytes.end - bytes.start) as usize;
    assert!(s.written(to) == bytes.clone().collect() && s.written(from).is_empty(), "writes bytes {bytes:?}");
    assert!(
        same_cells(&s.cells(&to.at(bytes.start), n), &s.cells(&from.at(bytes.start), n)),
        "the bytes of the source"
    );
}

// --- memcpy ----------------------------------------------------------------------------------------------------------

/// A loop for a destination that isn't aligned to 4: it first writes the `ahead` bytes up to the next such place, then
/// puts each word together from two words of the source.
struct Shifted {
    ahead: i64,
    /// The first instruction of a turn, and the one behind the loop.
    turn: u64,
    over: u64,
    /// Another turn if more bytes than this are left.
    more: u64,
}

fn prove_memcpy(code: &Code) -> Statement {
    let at = code.at.memcpy;
    // the loop over aligned words: its test, and the instruction behind it
    let (test, over) = (at + 0x52, at + 0x5a);
    let shifted = [(3, 0xf4, 0x148, 0x10), (2, 0x29c, 0x2f0, 0x11), (1, 0x316, 0x36a, 0x12)]
        .map(|(ahead, turn, over, more)| Shifted { ahead, turn: at + turn, over: at + over, more });
    let [f, t, n, k] = ["from", "to", "n", "k"].map(|name| unknown(name, 64));
    let (from, to) = (Block::new("source"), Block::new("target"));
    let returns = Value::from(unknown("returns", 64));
    let stops = [test, over].into_iter().chain(shifted.iter().flat_map(|l| [l.turn, l.over]));
    let mut ex = code.exec().stop_at(stops);

    // from the entry to a loop, or to the end if there is little to copy
    for (to_remainder, from_remainder) in (0..4).flat_map(|a| (0..4).map(move |b| (a, b))) {
        let (to, from) = (Block::aligned("to", to_remainder, 4), Block::aligned("from", from_remainder, 4));
        for s in ex.run(enter(at, [to.at(0).into(), from.at(0).into(), (&n).into()])) {
            let written = s.written(&to).len() as i64;
            copied(&s, &to, &from, 0..written);
            if s.pc == RETURN {
                returned_writing(&s, &[&to, &from]);
                assert!(s.regs[A0].same(to.at(0)), "memcpy returns the destination");
                holds(&n.eq(written as u64), &s.path, "all bytes");
                case("no loop");
                continue;
            }
            frame_kept(&s, &to.at(0).into(), &[&to, &from]);
            holds(&n.bvuge(written as u64), &s.path, "no more than all bytes");
            let l = shifted.iter().find(|l| l.turn == s.pc);
            // the loop goes by where the source is aligned
            let first = written - l.map_or(0, |l| l.ahead);
            let (f, t, n) = (Value::from(from.at(first)), Value::from(to.at(first)), Value::from(&n - first as u64));
            let plus = |a: &Value, b: &Value| alu(Alu::Add, a, b);
            registers_hold(&s, &[(A1, f.clone()), (A2, n.clone())], "where the loop starts");
            if let Some(l) = l {
                let now = plus(&t, &l.ahead.into());
                let word = s.load(&from.at(first), 4, true);
                let rest = [(T1, now.clone()), (A4, now), (A5, plus(&f, &4.into())), (A7, plus(&t, &n)), (A6, word)];
                registers_hold(&s, &rest, "where the loop starts");
                registers_hold(&s, &[(T3, l.more.into())], "where the loop starts");
                holds(&(n.term() - l.ahead).bvugt(l.more), &s.path, "enough for a first turn");
                case("to a loop over shifted words");
            } else {
                assert_eq!(s.pc, test);
                let rest = [(A5, t.clone()), (A3, t), (A4, f.clone()), (T1, plus(&f, &n)), (A6, 15.into())];
                registers_hold(&s, &rest, "where the loop starts");
                case("to the loop over words");
            }
        }
    }

    // the loops, after k bytes: a multiple of 16
    let k16 = (&k + 16u64).simplify();
    let whole = (&k & 15u64).eq(0);
    let places = vec![(&f + &k, from.at(0)), (&t + &k, to.at(0))];
    let bases = [(A0, returns.clone()), (A1, (&f).into()), (A2, (&n).into())];

    // over words
    let fixed = [&bases[..], &[(A5, (&t).into()), (T1, (&f + &n).into()), (A6, 15.into())]].concat();
    let cursor = |k: &Bv| [(A4, (&f + k).into()), (A3, (&t + k).into())];
    ex.places = places.clone();
    for s in ex.run(inside(test, &[&fixed[..], &cursor(&k)].concat(), vec![whole.clone(), k.bvule(&n)])) {
        frame_kept(&s, &returns, &[&to, &from]);
        registers_hold(&s, &fixed, "what a turn leaves alone");
        if s.pc == test {
            registers_hold(&s, &cursor(&k16), "16 bytes on");
            holds(&all(&[(&n - &k).bvuge(16u64), k16.bvule(&n)]), &s.path, "no more than all bytes");
            copied(&s, &to, &from, 0..16);
            case("a turn over words");
        } else {
            assert_eq!(s.pc, over);
            holds(&(&n - &k).bvult(16u64), &s.path, "less than 16 bytes left");
            copied(&s, &to, &from, 0..0);
            case("the loop over words ends");
        }
    }
    // the last bytes: the code finds its place again from the length
    let back = alu(Alu::Mul, &alu(Alu::Srl, &(&n).into(), &4.into()), &(-16i64).into());
    let path = vec![whole.clone(), k.bvule(&n), (&n - &k).bvult(16u64)];
    ex.places = vec![];
    for (base, block) in [(&f, &from), (&t, &to)] {
        let place = alu(Alu::Sub, &base.into(), &back).term();
        holds(&place.eq(base + &k), &path, "the place found again");
        ex.places.push((place, block.at(0)));
    }
    for s in ex.run(inside(over, &fixed, path)) {
        returned_writing(&s, &[&to]);
        frame_kept(&s, &returns, &[&to, &from]);
        let written = s.written(&to).len() as i64;
        copied(&s, &to, &from, 0..written);
        holds(&(&n - &k).eq(written as u64), &s.path, "the last bytes");
        case("the last bytes after words");
    }

    // over shifted words
    for l in &shifted {
        let ahead = l.ahead as u64;
        let left = |k: &Bv| (&n - k - ahead).simplify();
        let in_range = |k: &Bv| all(&[k.bvule(&n), (&n - k).bvuge(ahead)]);
        let fixed = [&bases[..], &[(T1, (&t + ahead).into())]].concat();
        let turning = [&fixed[..], &[(A7, (&t + &n).into()), (T3, l.more.into())]].concat();
        let cursor = |k: &Bv| [(A5, (&f + k + 4u64).into()), (A4, (&t + k + ahead).into())];
        let path = vec![whole.clone(), in_range(&k), left(&k).bvugt(l.more)];
        let mut s = inside(l.turn, &[&turning[..], &cursor(&k)].concat(), path);
        s.regs[A6] = s.load(&from.at(0), 4, true);
        ex.places = places.clone();
        for s in ex.run(s) {
            frame_kept(&s, &returns, &[&to, &from]);
            registers_hold(&s, &fixed, "what a turn leaves alone");
            copied(&s, &to, &from, l.ahead..l.ahead + 16);
            holds(&in_range(&k16), &s.path, "no more than all bytes");
            if s.pc == l.turn {
                registers_hold(&s, &turning, "what a turn leaves alone");
                registers_hold(&s, &cursor(&k16), "16 bytes on");
                registers_hold(&s, &[(A6, s.load(&from.at(16), 4, true))], "the word read last");
                holds(&left(&k16).bvugt(l.more), &s.path, "enough for another turn");
                case("a turn over shifted words");
            } else {
                assert_eq!(s.pc, l.over);
                holds(&left(&k16).bvule(l.more), &s.path, "not enough for another turn");
                case("a loop over shifted words ends");
            }
        }
        // the last bytes: k counts the last turn too
        let last_turn = (&k - 16u64).simplify();
        let path =
            vec![whole.clone(), k.bvuge(16u64), in_range(&k), left(&last_turn).bvugt(l.more), left(&k).bvule(l.more)];
        let turns = alu(Alu::Srl, &alu(Alu::Add, &(&n).into(), &(-20).into()), &4.into());
        let done = alu(Alu::Sll, &alu(Alu::Add, &turns, &1.into()), &4.into());
        // each sum in the order of the code: the executor finds a place by rewriting alone
        let plus = |a: &Value, b: &Value| alu(Alu::Add, a, b);
        let (from_at, to_at) = (plus(&(&f).into(), &plus(&done, &ahead.into())), plus(&done, &(&t + ahead).into()));
        ex.places = vec![];
        for (base, place, block) in [(&f, from_at, &from), (&t, to_at, &to)] {
            holds(&place.eq(base + &k + ahead), &path, "the place found again");
            ex.places.push((place.term(), block.at(l.ahead)));
        }
        for s in ex.run(inside(l.over, &fixed, path)) {
            returned_writing(&s, &[&to]);
            frame_kept(&s, &returns, &[&to, &from]);
            let end = l.ahead + s.written(&to).len() as i64;
            copied(&s, &to, &from, l.ahead..end);
            holds(&(&n - &k).eq(end as u64), &s.path, "the last bytes");
            case("the last bytes after shifted words");
        }
    }
    let text =
        "copies exactly n bytes and returns the destination, for all contents, every n, all addresses, blocks apart";
    let mut statement = Statement::new("memcpy_any", text).with(code.script, [&ex]);
    statement.proves.insert((Routine::Memcpy, 0, ANY_LENGTH));
    statement
}

// --- memset ----------------------------------------------------------------------------------------------------------

/// The loop of memset leaves out up to this many bytes at the end: they are written before it.
const LAST: u64 = 28;

fn prove_memset(code: &Code) -> Statement {
    let (at, test) = (code.at.memset, code.at.memset + 0xa8);
    let [n, c, j] = ["n", "c", "j"].map(|name| unknown(name, 64));
    let byte = c.extract(7, 0);
    let pattern = little_endian(&vec![byte.clone(); 8]);
    let mut ex = code.exec().stop_at([test]);
    let all_set = |s: &State, block: &Block| -> BTreeSet<i64> {
        let cells = s.written(block);
        cells.iter().for_each(|o| holds(&s.cell(&block.at(*o)).term().eq(&byte), &s.path, "the byte"));
        cells
    };

    for remainder in 0..8u64 {
        // some stores go by the end, others by the last multiple of 4 before it. These stretches may overlap: that
        // changes nothing, since every store writes the same byte and memset reads none.
        let (to, end, words_end) = (Block::aligned("to", remainder, 8), Block::new("end"), Block::new("words_end"));
        let skipped = remainder.wrapping_neg() & 3;
        let words = alu(Alu::And, &alu(Alu::Sub, &(&n).into(), &skipped.into()), &(-4).into());
        let words_at = (words.term() + skipped).simplify();
        let end_of_words = alu(Alu::Add, &to.at(skipped as i64).into(), &words).term();
        ex.places = vec![(to.address() + &n, end.at(0)), (end_of_words.clone(), words_end.at(0))];
        for s in ex.run(enter(at, [to.at(0).into(), (&c).into(), (&n).into()])) {
            // the bytes written, by their distance from the start
            let mut written = vec![];
            for (block, start) in [(&to, number(0, 64)), (&end, n.clone()), (&words_end, words_at.clone())] {
                for o in all_set(&s, block) {
                    let place = (&start + o as u64).simplify();
                    holds(&place.bvult(&n), &s.path, "no byte outside");
                    written.push(place);
                }
            }
            let here = any(&written.iter().map(|o| j.eq(o)).collect::<Vec<_>>());
            if s.pc == RETURN {
                returned_writing(&s, &[&to, &end, &words_end]);
                assert!(s.regs[A0].same(to.at(0)), "memset returns the destination");
                holds(&j.bvult(&n).implies(here), &s.path, "every byte");
                case("no loop");
                continue;
            }
            frame_kept(&s, &to.at(0).into(), &[&to, &end, &words_end]);
            let first = skipped + 24 + ((remainder + skipped) & 4);
            holds(&end_of_words.eq(to.address() + &words_at), &[], "the end of the words");
            let rest = [(A5, (&end_of_words).into()), (A3, 31.into()), (A1, (&pattern).into())];
            registers_hold(&s, &rest, "where the loop starts");
            registers_hold(&s, &[(A4, to.at(first as i64).into())], "where the loop starts");
            let sizes = [words_at.bvuge(first), ((&words_at - first) & 3u64).eq(0), words_at.bvule(&n)];
            holds(&all(&sizes), &s.path, "whole words, no more than all bytes");
            let in_loop = all(&[j.bvuge(first), j.bvult(&words_at - LAST)]);
            holds(&j.bvult(&n).implies(any(&[here, in_loop])), &s.path, "every byte but those of the loop");
            case("to the loop");
        }
    }

    // one turn, with any number of bytes left up to the last whole word
    let ([now, left], here) = (["now", "left"].map(|name| unknown(name, 64)), Block::new("here"));
    let returns = Value::from(unknown("returns", 64));
    let fixed = [(A5, (&now + &left).into()), (A3, 31.into()), (A1, (&pattern).into())];
    ex.places = vec![(now.clone(), here.at(0))];
    let start = [&fixed[..], &[(A4, (&now).into()), (A0, returns.clone())]].concat();
    for s in ex.run(inside(test, &start, vec![(&left & 3u64).eq(0)])) {
        frame_kept(&s, &returns, &[&here]);
        let written = all_set(&s, &here);
        if s.pc == RETURN {
            returned_writing(&s, &[]);
            holds(&left.bvule(LAST), &s.path, "only bytes written before the loop are left");
            case("the loop ends");
        } else {
            registers_hold(&s, &fixed, "what a turn leaves alone");
            registers_hold(&s, &[(A4, (&now + 32u64).into())], "32 bytes on");
            assert!(written == (0..32).collect(), "writes 32 bytes a turn");
            holds(&left.bvuge(32u64), &s.path, "no byte outside");
            case("a turn");
        }
    }
    let text = "sets exactly n bytes and returns the destination, for all values, every n, all addresses";
    let mut statement = Statement::new("memset_any", text).with(code.script, [&ex]);
    statement.proves.insert((Routine::Memset, 0, ANY_LENGTH));
    statement
}

pub fn prove(files: &Files) -> Vec<Statement> {
    prove_one(&shared(files))
}

/// For one script alone: a control changes only one.
pub fn prove_one(code: &Code) -> Vec<Statement> {
    vec![prove_memcpy(code), prove_memset(code)]
}
