//! The main function of iCKB Logic: outputs, deposits against receipts, inputs, the balance equation, each loop one
//! turn at a time.
//!
//! The cells and their amounts come from ickb_cells.rs, the hash of the token from identity.rs.
use crate::engine::mains::*;
use crate::engine::*;

// the loop heads
const OUTPUT: u64 = 0x1577e;
const OUTPUTS_DONE: u64 = 0x158ae;
const ENTRY: u64 = 0x158d0;
const INPUT: u64 = 0x15950;
const INPUTS_DONE: u64 = 0x15aa4;
/// What the cell iterator returns after the last cell.
const NO_MORE: u64 = (1 << 56) + 3;
/// Where main keeps the cell iterator in its frame, and later that of the map.
const ITER: i64 = 0x98;
const CKB: u64 = 100_000_000;
/// The unused capacity a deposit may have.
const LEAST: u64 = 1_000 * CKB;
const MOST: u64 = 1_000_000 * CKB;

/// What the calls only this script makes gave.
#[derive(Clone)]
enum Call {
    /// cell_type_iter: the side, and the hash of the script.
    Scan(Value, Bv),
    Next,
    /// A value read from a cell (index, source).
    Loaded(What, [Value; 2], Bv),
    Receipt([Value; 2], Bv, Bv),
    /// The amount, and its worth in iCKB.
    Converted([Value; 2], Bv, Bv),
    Failed([Value; 2], SysError),
    /// The call gives the exit code itself.
    Refused([Value; 2], Bv),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Unused,
    Tokens,
}

type State = crate::engine::State<Notes<Call>>;
type Ex = Exec<Notes<Call>>;

/// A kind of cell, as the iterator numbers them, or its error.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Error,
    Unknown,
    Deposit,
    Receipt,
    Tokens,
}
const KINDS: [Kind; 5] = [Kind::Error, Kind::Unknown, Kind::Deposit, Kind::Receipt, Kind::Tokens];

fn cell_type_next(ex: &mut Ex, s: State) -> Vec<State> {
    let (out, iter) = (ex.place_in(&s, A0), ex.place_in(&s, A1));
    let source = ex.fresh("source", 64);
    let answers =
        [(NO_MORE.into(), None), (0.into(), None), ((&source).into(), Some(any(&[source.eq(1), source.eq(2)])))];
    let one = |(tag, condition): (Value, Option<Bool>)| {
        let mut t = s.clone();
        t.notes.own.push(Call::Next);
        scramble(ex, &mut t, &out, 24);
        scramble(ex, &mut t, &iter, 80);
        t.store(&out, tag, 8);
        t.path.extend(condition);
        back(ex, t, &[])
    };
    answers.map(one).into()
}

fn cell_type_iter(ex: &mut Ex, mut s: State) -> Vec<State> {
    let hash = s.number(&ex.place_in(&s, A2), 32);
    s.notes.own.push(Call::Scan(s.regs[A1].clone(), hash));
    let out = ex.place_in(&s, A0);
    scramble(ex, &mut s, &out, 80);
    vec![back(ex, s, &[])]
}

fn cell_of(s: &State) -> [Value; 2] {
    [s.regs[A1].clone(), s.regs[A2].clone()]
}

fn store_128(s: &mut State, p: &Place, v: &Bv) {
    s.store_words(p, [low(v), high(v)]);
}

/// A value of this cell, or a SysError.
fn load(ex: &mut Ex, mut s: State, what: What) -> Vec<State> {
    let (p, mut bad, cell) = (ex.place_in(&s, A0), s.clone(), cell_of(&s));
    let v = if what == What::Unused {
        let v = ex.fresh("unused", 64);
        s.store_words(&p, [5.into(), Value::from(&v)]);
        v
    } else {
        let v = ex.fresh("tokens", 128);
        s.store(&p, 0, 8);
        store_128(&mut s, &p.plus(16), &v);
        bad.store(&p, 1, 8);
        v
    };
    s.notes.own.push(Call::Loaded(what, cell.clone(), v));
    let kind = sys_error(ex, &mut bad, &p.plus(if what == What::Unused { 0 } else { 8 }));
    bad.notes.own.push(Call::Failed(cell, kind));
    vec![back(ex, s, &[]), back(ex, bad, &[])]
}

/// The call refuses the cell with an exit code of 1 to 4.
fn refused(ex: &mut Ex, mut s: State) -> State {
    let (p, code) = (ex.place_in(&s, A0), ex.fresh("error", 8));
    s.path.extend([code.bvuge(1), code.bvule(4)]);
    s.store(&p, 1, 1);
    s.put_bytes(&p.plus(1), std::slice::from_ref(&code));
    s.notes.own.push(Call::Refused(cell_of(&s), wide(&code, 64)));
    back(ex, s, &[])
}

fn extract_receipt_data(ex: &mut Ex, mut s: State) -> Vec<State> {
    let bad = refused(ex, s.clone());
    let (p, quantity, amount) = (ex.place_in(&s, A0), ex.fresh("quantity", 32), ex.fresh("amount", 64));
    s.store(&p, 0, 1);
    s.store(&p.plus(8), wide(&quantity, 64), 4);
    s.store(&p.plus(16), &amount, 8);
    s.notes.own.push(Call::Receipt(cell_of(&s), quantity, amount));
    vec![back(ex, s, &[]), bad]
}

fn deposit_to_ickb(ex: &mut Ex, mut s: State) -> Vec<State> {
    let bad = refused(ex, s.clone());
    let (p, worth) = (ex.place_in(&s, A0), ex.fresh("ickb", 128));
    s.store(&p, 0, 1);
    store_128(&mut s, &p.plus(16), &worth);
    s.notes.own.push(Call::Converted(cell_of(&s), s.regs[A3].term(), worth));
    vec![back(ex, s, &[]), bad]
}

// --- totals in pairs of registers ------------------------------------------------------------------------------------

/// The registers of a 128-bit total: high half, low half.
type Pair = [usize; 2];
const TOTAL: Pair = [S2, S3];
const DEPOSITS: Pair = [S5, S7];
const RECEIPTS: Pair = [S9, S10];
const TOKENS: Pair = [S8, S11];

fn get(s: &State, [h, l]: Pair) -> Bv {
    s.regs[h].term().concat(s.regs[l].term())
}

fn set([h, l]: Pair, v: &Bv) -> [(usize, Value); 2] {
    [(h, high(v).into()), (l, low(v).into())]
}

/// a + b < 2^128.
fn fits(a: &Bv, b: &Bv) -> Bool {
    b.bvule(a.bvnot())
}

struct Proof {
    main: Main,
    index: Bv,
    source: Bv,
    error: Bv,
    runs: Vec<Ex>,
}

impl Proof {
    fn run(&mut self, s: State, stops: &[u64]) -> Vec<State> {
        let at = self.main.code.at;
        let ex = self.main.exec(self.main.code.exec());
        let mut ex = ex
            .replace(at.cell_type_next, cell_type_next)
            .replace(at.cell_type_iter, cell_type_iter)
            .replace(at.extract_unused_capacity, |ex, s| load(ex, s, What::Unused))
            .replace(at.extract_udt_amount, |ex, s| load(ex, s, What::Tokens))
            .replace(at.extract_receipt_data, extract_receipt_data)
            .replace(at.deposit_to_ickb, deposit_to_ickb)
            .opaque(Products::OfUnknowns, false)
            .stop_at(stops.iter().copied());
        let ends = ex.run(s);
        self.runs.push(ex);
        ends
    }

    /// A loop head holding a cell of this kind.
    fn cell_at(&self, pc: u64, kind: Kind, side: u64, found_at: i64, known: &[(usize, Value)]) -> State {
        let mut s: State = self.main.turn(pc, known);
        let p = self.main.sp(found_at);
        if kind == Kind::Error {
            s.store(&p, 0, 8);
            s.put_bytes(&p.plus(8), std::slice::from_ref(&self.error));
            s.path.extend([self.error.bvuge(1), self.error.bvule(12)]);
        } else {
            s.store_words(&p, [&self.source, &self.index]);
            s.store(&p.plus(16), kind as u64 - 1, 1);
            s.path.push(self.source.eq(side));
        }
        s
    }

    /// What the iterator tells of this cell first: its side, or 0 for an error.
    fn tag(&self, kind: Kind) -> Value {
        if kind == Kind::Error {
            0.into()
        } else {
            (&self.source).into()
        }
    }

    /// Calls of the cell are for this very cell. If one failed or the iterator had an error, main ends as the source
    /// does.
    fn ended_early(&self, s: &State, kind: Kind) -> bool {
        if kind == Kind::Error {
            self.main.exits(s, wide(&self.error, 64), "misused script");
            case("misused script");
            return true;
        }
        let mut early = false;
        for call in &s.notes.own {
            assert!(!early, "a call after one that failed");
            let cell = match call {
                Call::Loaded(_, cell, _) | Call::Receipt(cell, ..) | Call::Converted(cell, ..) => cell,
                Call::Failed(cell, kind) => {
                    self.main.failed(s, kind);
                    early = true;
                    cell
                }
                Call::Refused(cell, code) => {
                    self.main.exits(s, code, "error code");
                    case("load error");
                    early = true;
                    cell
                }
                Call::Scan(..) | Call::Next => continue,
            };
            holds(&all(&[cell[0].eq(&self.index), cell[1].eq(&self.source)]), &s.path, "of this very cell");
        }
        early
    }

    /// Asks for the next cell once, with the iterator it has.
    fn goes_on(&self, s: &State, kept: &[(usize, Value)]) {
        let asked = s.notes.own.iter().filter(|c| matches!(c, Call::Next)).count();
        assert!(asked == 1 && kept.iter().all(|(r, v)| s.regs[*r].same(v)), "loop registers");
        self.main.keeps_hash(s);
    }

    /// A scan of all cells of a side with the hash of this script begins.
    fn scans(&self, s: &State, side: u64) {
        let scan =
            s.notes.own.iter().find_map(|c| if let Call::Scan(side, hash) = c { Some((side, hash)) } else { None });
        let (of, hash) = scan.expect("a scan");
        holds(&all(&[of.eq(side), hash.eq(script_hash())]), &s.path, "all cells of this side");
    }

    fn key_is(&self, s: &State, amount: &Bv) -> Bool {
        let Key::Number(key) = s.key() else { panic!("a number") };
        key.eq(amount)
    }

    fn outputs(&mut self, total: &Bv) {
        let kept: Vec<(usize, Value)> = vec![
            (S1, NO_MORE.into()),
            (S4, 2.into()),
            (S5, 1.into()),
            (S6, 5.into()),
            (S7, LEAST.into()),
            (S8, MOST.into()),
        ];
        for s in self.run(enter(self.main.code.at.main, []), &[OUTPUT, ENTRY]) {
            if s.pc == RETURN || s.pc == PANIC {
                self.main.refused(&s);
                continue;
            }
            s.args_are_empty();
            self.scans(&s, 2);
            self.main.keeps_hash(&s);
            holds(&get(&s, TOTAL).eq(0), &s.path, "the total starts at 0");
            if s.pc == OUTPUT {
                assert!(kept.iter().all(|(r, v)| s.regs[*r].same(v)) && s.regs[A2].same(s.word(&self.main.sp(0x58))));
                case("first output");
            } else {
                holds(&s.word(&self.main.sp(ITER)).eq(0), &s.path, "an empty map to walk");
                case("no output");
            }
        }
        let [deposited, receipted] = [0, 16].map(|o| value().untouched_number(o, 16));
        for kind in KINDS {
            let known = [&kept[..], &set(TOTAL, total), &[(A2, self.tag(kind))]].concat();
            for s in self.run(self.cell_at(OUTPUT, kind, 2, 0x58, &known), &[OUTPUT, OUTPUTS_DONE]) {
                if self.ended_early(&s, kind) {
                    continue;
                }
                let on = s.pc != RETURN && s.pc != PANIC;
                if on {
                    self.goes_on(&s, &kept);
                    assert!(s.pc != OUTPUT || s.regs[A2].same(s.word(&self.main.sp(0x58))));
                }
                let counts = || [0, 16].map(|o| s.number(&value().at(o), 16));
                let is = |goal: &[Bool], what: &str| holds(&all(goal), &s.path, what);
                match (kind, s.notes.own.first()) {
                    (Kind::Unknown, Some(Call::Next)) => {
                        is(&[get(&s, TOTAL).eq(total)], "an unknown cell changes nothing")
                    }
                    (Kind::Deposit, Some(Call::Loaded(What::Unused, _, unused))) => {
                        let allowed = all(&[unused.bvuge(LEAST), unused.bvule(MOST)]);
                        if s.pc == RETURN {
                            let code = unused.bvult(LEAST).ite(&number(7, 64), &number(8, 64));
                            self.main.exits(&s, code, "deposit too small or too big");
                            is(&[allowed.not()], "deposit bounds");
                            case("deposit too small or too big: 7 or 8");
                            continue;
                        }
                        is(&[allowed, self.key_is(&s, unused)], "counted under its unused capacity");
                        let last = deposited.eq(number(u128::MAX, 128));
                        if !on {
                            is(&[last], "the count of deposits overflows");
                            case("the count of deposits overflows: panic");
                            continue;
                        }
                        let [d, r] = counts();
                        let same = [r.eq(&receipted), get(&s, TOTAL).eq(total)];
                        is(&[last.not(), d.eq(&deposited + 1u64), all(&same)], "one more deposit");
                    }
                    (Kind::Receipt, Some(Call::Receipt(_, quantity, amount))) => {
                        if s.pc == RETURN {
                            self.main.exits(&s, 9, "empty receipt");
                            is(&[quantity.eq(0)], "empty receipt");
                            case("empty receipt: 9");
                            continue;
                        }
                        is(&[quantity.eq(0).not(), self.key_is(&s, amount)], "counted under its amount");
                        let more = wide(quantity, 128);
                        if !on {
                            is(&[fits(&receipted, &more).not()], "the count of receipts overflows");
                            case("the count of receipts overflows: panic");
                            continue;
                        }
                        let [d, r] = counts();
                        let same = [d.eq(&deposited), get(&s, TOTAL).eq(total)];
                        is(
                            &[fits(&receipted, &more), r.eq(&receipted + &more), all(&same)],
                            "that many more receipted",
                        );
                    }
                    (Kind::Tokens, Some(Call::Loaded(What::Tokens, _, tokens))) => {
                        let allowed = tokens.bvule(u64::MAX);
                        if s.pc == RETURN {
                            self.main.exits(&s, 12, "amount above u64::MAX");
                            is(&[allowed.not()], "amount above u64::MAX");
                            case("amount above u64::MAX: 12");
                            continue;
                        }
                        if !on {
                            is(&[allowed, fits(total, tokens).not()], "the total overflows");
                            case("the total overflows: panic");
                            continue;
                        }
                        is(&[allowed, fits(total, tokens), get(&s, TOTAL).eq(total + tokens)], "tokens added");
                        assert!(s.written(&value()).is_empty());
                    }
                    _ => panic!("another call than the source makes for this kind of cell"),
                }
                case(format!("output: {kind:?}"));
            }
        }
    }

    fn deposits_against_receipts(&mut self, total: &Bv, kept: &[(usize, Value)]) {
        let ends = self.run(self.main.turn(OUTPUTS_DONE, &set(TOTAL, total)), &[ENTRY]);
        let [s] = &ends[..] else { panic!("one way to the map") };
        holds(&get(s, TOTAL).eq(total), &s.path, "total kept");
        self.main.walks_whole_map(s, ITER);
        let [deposited, receipted] = [0, 16].map(|o| value().untouched_number(o, 16));
        let equal = deposited.eq(receipted);
        for s in self.run(self.main.turn(ENTRY, &set(TOTAL, total)), &[ENTRY, INPUT, INPUTS_DONE]) {
            if s.pc == RETURN {
                self.main.exits(&s, 10, "mismatch");
                assert_eq!(s.notes.yields, Some(true));
                holds(&equal.not(), &s.path, "mismatch");
                case("mismatch: 10");
                continue;
            }
            assert_ne!(s.pc, PANIC);
            holds(&get(&s, TOTAL).eq(total), &s.path, "total kept");
            self.main.keeps_hash(&s);
            if s.pc == ENTRY {
                holds(&equal, &s.path, "as many deposits as receipts");
                case("match");
                continue;
            }
            assert!(s.notes.yields == Some(false) && kept.iter().all(|(r, v)| s.regs[*r].same(v)));
            self.scans(&s, 1);
            for pair in [DEPOSITS, RECEIPTS, TOKENS] {
                holds(&get(&s, pair).eq(0), &s.path, "the input totals start at 0");
            }
            case(if s.pc == INPUT { "first input" } else { "no input" });
        }
    }

    fn inputs(&mut self, totals: &[(Pair, Bv); 4], kept: &[(usize, Value)]) {
        let (x, y, most) = (Int::new_const("x"), Int::new_const("y"), Int::from_u64(u64::MAX));
        let factors = [x.ge(0), x.le(&most), y.ge(0), y.le(&most)];
        holds(&(&x * &y).le(&most * &most), &factors, "a product of two 64-bit numbers");
        let known: Vec<(usize, Value)> =
            totals.iter().flat_map(|(pair, v)| set(*pair, v)).chain(kept.iter().cloned()).collect();
        let of = |pair: Pair| totals.iter().find(|(p, _)| *p == pair).unwrap().1.clone();
        for kind in KINDS {
            let known = [&known[..], &[(S1, self.tag(kind))]].concat();
            for s in self.run(self.cell_at(INPUT, kind, 1, 0x20, &known), &[INPUT, INPUTS_DONE]) {
                if self.ended_early(&s, kind) {
                    continue;
                }
                let calls: Vec<&Call> = s.notes.own.iter().filter(|c| !matches!(c, Call::Next)).collect();
                let mut given = s.path.clone();
                // which total grows, by how much, and whether it fits
                let (pair, more, fits) = match (kind, &calls[..]) {
                    (Kind::Unknown, []) => (TOKENS, number(0, 128), Bool::from_bool(true)),
                    (Kind::Deposit, [Call::Loaded(What::Unused, _, unused), Call::Converted(_, amount, worth)]) => {
                        holds(&amount.eq(unused), &s.path, "its unused capacity is converted");
                        (DEPOSITS, worth.clone(), fits(&of(DEPOSITS), worth))
                    }
                    (Kind::Receipt, [Call::Receipt(_, quantity, each), Call::Converted(_, amount, worth)]) => {
                        holds(&amount.eq(each), &s.path, "its amount is converted");
                        // quantity * worth, from the halves of worth (lemma split in division.rs)
                        let quantity = wide(quantity, 64).into();
                        let part = |half: Bv| wide(&product(&quantity, &half.into(), Products::OfUnknowns), 192);
                        let (high_part, low_part) = (part(high(worth)), part(low(worth)));
                        let most = number(u64::MAX as u128 * u64::MAX as u128, 192);
                        given.extend([high_part.bvule(&most), low_part.bvule(&most)]);
                        let whole = (high_part << 64u64) + low_part;
                        let more = whole.extract(127, 0);
                        let right = all(&[whole.extract(191, 128).eq(0), fits(&of(RECEIPTS), &more)]);
                        (RECEIPTS, more, right)
                    }
                    (Kind::Tokens, [Call::Loaded(What::Tokens, _, tokens)]) => {
                        (TOKENS, tokens.clone(), fits(&of(TOKENS), tokens))
                    }
                    _ => panic!("other calls than the source makes for this kind of cell"),
                };
                if s.pc == PANIC {
                    holds(&fits.not(), &given, "a total overflows");
                    case("an input total overflows: panic");
                    continue;
                }
                assert_ne!(s.pc, RETURN);
                self.goes_on(&s, kept);
                let grown = |(p, v): &(Pair, Bv)| get(&s, *p).eq(if *p == pair { v + &more } else { v.clone() });
                let grown: Vec<Bool> = totals.iter().map(grown).chain([fits]).collect();
                holds(&all(&grown), &given, "the input totals");
                case(format!("input: {kind:?}"));
            }
        }
    }

    fn balance(&mut self, totals: &[(Pair, Bv); 4], kept: &[(usize, Value)]) {
        let known: Vec<(usize, Value)> =
            totals.iter().flat_map(|(pair, v)| set(*pair, v)).chain(kept.iter().cloned()).collect();
        let [total, deposits, receipts, tokens] = totals.each_ref().map(|(_, v)| v);
        for s in self.run(self.main.turn(INPUTS_DONE, &known), &[]) {
            let ok = all(&[fits(tokens, receipts), fits(total, deposits)]);
            if s.pc == PANIC {
                holds(&ok.not(), &s.path, "a sum overflows");
                case("a sum overflows: panic");
                continue;
            }
            holds(&ok, &s.path, "both sums fit");
            let sum = |a: &Bv, b: &Bv| wide(a, 136) + wide(b, 136);
            let balanced = sum(tokens, receipts).eq(sum(total, deposits));
            self.main.exits(&s, balanced.ite(&number(0, 64), &number(11, 64)), "balance");
            case("balance: 0 or 11");
        }
    }
}

pub fn prove(files: &Files) -> Vec<Statement> {
    let places = |leaf: &Bv, i: &Bv| vec![(Value::of(leaf + (i << 5u64)), value().at(0))];
    let map = Map { at: 0x40, entry: 0x28, metapoint: false, default: None, places };
    let main = Main { code: Code::new(files, Script::IckbLogic), frame: 0x150, hash_at: 0, map };
    let (index, source, error) = (unknown("index", 64), unknown("source", 64), unknown("error", 8));
    let mut proof = Proof { main, index, source, error, runs: vec![] };
    // tokens out, and later deposits in; then what the inputs add up to
    let total = unknown("total", 128);
    let [deposits, receipts, tokens] = ["deposits", "receipts", "tokens"].map(|name| unknown(name, 128));
    let totals = [(TOTAL, total.clone()), (DEPOSITS, deposits), (RECEIPTS, receipts), (TOKENS, tokens)];
    let kept = [(S6, NO_MORE.into()), (S4, 1.into())];
    proof.outputs(&total);
    proof.deposits_against_receipts(&total, &kept);
    proof.inputs(&totals, &kept);
    proof.balance(&totals, &kept);
    let text = "for any number of cells: deposits outside 1000 to 1000000 CKB unused give 7 or 8, an empty receipt 9, an output \
        amount above u64::MAX 12, unequal counts of deposits and receipts 10; each total grows by exactly the value of the cell and \
        an overflow stops; the exit is 0 only if tokens in + receipts in = tokens out + deposits in, else 11";
    vec![Statement::new("ickb_main", text).with(Script::IckbLogic, &proof.runs)]
}
