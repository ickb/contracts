//! The main function of Limit Order: one cell, from the syscalls to the order it stores, and the check of a stored pair
//! of orders.
//!
//! The code runs from one loop head to the next with every input unknown. The 256-bit arithmetic comes from math256.rs:
//! a product of two unknowns is one unknown value per pair of factors, its size bounded by the sizes of the factors.
use crate::engine::mains::*;
use crate::engine::*;
use std::collections::BTreeMap;
use z3::{FuncDecl, Sort};

type State = crate::engine::State<Notes<()>>;
type Ex = Exec<Notes<()>>;

// the loop heads
const CELL: u64 = 0x13a50;
const CELLS_DONE: u64 = 0x14b34;
const PAIR: u64 = 0x14bb0;
/// A pair is out of the map: here the first and the later ones meet.
const TAKEN: u64 = 0x14b6a;
const MISUSE: u64 = 15;

fn wide256(v: &Bv) -> Bv {
    wide(v, 256)
}

// --- 256-bit arithmetic ----------------------------------------------------------------------------------------------

/// Bits of two factors whose product surely fits.
const SIZES: [(u32, u32); 3] = [(64, 64), (128, 64), (65, 64)];

struct Product {
    /// The low 256 bits.
    value: Bv,
    fits: Bool,
    /// What the sizes of the factors say of both.
    facts: Vec<Bool>,
}

fn times(a: &Bv, b: &Bv) -> Product {
    let (mut a, mut b) = (a.simplify(), b.simplify());
    if id(&a) > id(&b) {
        std::mem::swap(&mut a, &mut b);
    }
    let word = Sort::bitvector(256);
    let apply = |name: &str, range: &Sort| FuncDecl::new(name, &[&word, &word], range).apply(&[&a, &b]);
    let value = apply("low_256", &word).as_bv().unwrap();
    let fits = apply("fits_256", &Sort::bool()).as_bool().unwrap();
    let below = |v: &Bv, bits: u32| v.extract(255, bits).eq(0);
    let mut facts = vec![any(&[a.eq(0), b.eq(0)]).implies(all(&[fits.clone(), value.eq(0)]))];
    for (x, y) in [(&a, &b), (&b, &a)] {
        for (m, n) in SIZES {
            facts.push(all(&[below(x, m), below(y, n)]).implies(all(&[fits.clone(), below(&value, m + n)])));
        }
    }
    Product { value, fits, facts }
}

fn sizes_of_products() {
    let (x, y) = (Int::new_const("x"), Int::new_const("y"));
    for (m, n) in SIZES {
        let factors = [x.ge(0), x.lt(power(m)), y.ge(0), y.lt(power(n))];
        holds(&all(&[(&x * &y).lt(power(m + n)), (&x * &y).lt(power(256))]), &factors, "size of a product");
    }
}

fn operand(ex: &Ex, s: &State, register: usize) -> Bv {
    s.number(&ex.place_in(s, register), 32)
}

/// A function of C256 that writes its result, or panics where `result` says it doesn't fit.
fn arithmetic(result: fn(&Bv, &Bv) -> Product) -> impl Fn(&mut Ex, State) -> Vec<State> {
    move |ex, mut s| {
        let Product { value, fits, facts } = result(&operand(ex, &s, A1), &operand(ex, &s, A2));
        s.path.extend(facts);
        let mut bad = s.clone();
        bad.path.push(fits.not());
        bad.pc = PANIC;
        s.path.push(fits);
        let (to, value) = (ex.place_in(&s, A0), value.simplify());
        s.store_words(&to, (0..4).map(|i| value.extract(64 * i + 63, 64 * i)));
        let mut outs = vec![back(ex, s, &[])];
        if ex.feasible(&bad.path, None) {
            outs.push(bad);
        }
        outs
    }
}

fn sum(a: &Bv, b: &Bv) -> Product {
    Product { value: a + b, fits: b.bvule(a.bvnot()), facts: vec![] }
}

fn difference(a: &Bv, b: &Bv) -> Product {
    Product { value: a - b, fits: a.bvuge(b), facts: vec![] }
}

fn partial_cmp(ex: &mut Ex, s: State) -> Vec<State> {
    let (a, b) = (operand(ex, &s, A0), operand(ex, &s, A1));
    let order = a.eq(&b).ite(&number(0, 8), &a.bvult(&b).ite(&number(255, 8), &number(1, 8)));
    let order = ex.fresh("high", 56).concat(order);
    vec![back(ex, s, &[order.into()])]
}

fn is_zero(ex: &mut Ex, s: State) -> Vec<State> {
    let zero = yes_or_no(&operand(ex, &s, A0).eq(0));
    vec![back(ex, s, &[zero.into()])]
}

// --- a stored pair of orders -----------------------------------------------------------------------------------------

/// Bytes an order takes. A pair is the order of the inputs, then that of the outputs.
const SIZE: i64 = 0x138;
/// Where main keeps the empty pair a new key starts with.
const DEFAULT: i64 = 0x248;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    /// Whether the order sells CKB, and at which ratio. 2 instead: there is no order.
    SellsCkb = 0,
    CkbMul = 8,
    UdtMul = 0x28,
    /// The same for tokens, 0x48 bytes further.
    SellsUdt = 0x48,
    UdtHash = 0x90,
    MinMatch = 0xb0,
    Ckb = 0xd0,
    Udt = 0xf0,
    /// The CKB the cell doesn't occupy.
    Free = 0x110,
    HasMaster = 0x130,
}
use Field::*;

fn stored(k: i64, field: Field, n: i64) -> Bv {
    value().untouched_number(SIZE * k + field as i64, n)
}

/// A 256-bit field of order k.
fn amount(k: i64, field: Field) -> Bv {
    stored(k, field, 32)
}

/// ckb_mul and udt_mul of a ratio.
fn ratio(k: i64, sells: Field) -> [Bv; 2] {
    [CkbMul, UdtMul].map(|f| value().untouched_number(SIZE * k + sells as i64 + f as i64, 32))
}

/// The eleven keys of a node take 0x210 bytes, the values lie behind.
fn places(leaf: &Bv, i: &Bv) -> Vec<(Value, Place)> {
    let address = alu(Alu::Add, &alu(Alu::Mul, &i.into(), &(2 * SIZE).into()), &leaf.into());
    vec![(address, value().at(-0x210))]
}

struct Orders {
    main: Main,
}

impl Orders {
    fn new(files: &Files) -> Orders {
        let map = Map { at: 0x230, entry: 0x60, metapoint: true, default: Some(DEFAULT), places };
        Orders { main: Main { code: Code::new(files, Script::LimitOrder), frame: 0xaa0, hash_at: 0x210, map } }
    }

    fn exec(&self) -> Ex {
        let at = self.main.code.at;
        self.main
            .exec(self.main.code.exec_with_c())
            .replace(at.array_eq, array_eq)
            .replace(at.bounds_check, panics)
            .replace(at.add, arithmetic(sum))
            .replace(at.sub, arithmetic(difference))
            .replace(at.mul, arithmetic(times))
            .replace(at.partial_cmp, partial_cmp)
            .replace(at.is_zero, is_zero)
            .stop_at([CELL, CELLS_DONE, PAIR])
            .answer_syscalls(node_answers)
    }

    fn sp(&self, offset: i64) -> Value {
        self.main.sp(offset).into()
    }

    // --- one cell ---

    fn cell_registers(&self, side: u64) -> Vec<(usize, Value)> {
        let numbers = [(S3, 2), (S4, 1), (S7, u64::MAX), (S8, 5), (S9, side)].map(|(r, v)| (r, v.into()));
        let places = [(S5, self.sp(0x527)), (S6, self.sp(0x4b8)), (S11, self.sp(0x980))];
        [&numbers[..], &places].concat()
    }

    /// Words of the frame: the empty pair, the two sides, the side at hand.
    fn cell_words(side: u64) -> [(i64, u64); 6] {
        [(DEFAULT, 2), (DEFAULT + SIZE, 2), (0x4b8, 1), (0x4c0, 2), (0x1f0, side - 1), (0x10, side)]
    }

    fn default_masters(&self) -> [Place; 2] {
        [0, 1].map(|k| self.main.sp(DEFAULT + SIZE * k + HasMaster as i64))
    }

    fn at_cell(&self, side: u64, index: &Bv) -> State {
        let mut s = self.main.turn(CELL, &[&self.cell_registers(side)[..], &[(S10, index.into())]].concat());
        for (o, v) in Orders::cell_words(side).into_iter().chain([(0x4d0, 2)]) {
            s.store(&self.main.sp(o), v, 8);
        }
        self.default_masters().iter().for_each(|p| s.store(p, 0, 1));
        s
    }

    fn arrives(&self, s: &State, side: u64) {
        assert_eq!(s.pc, CELL);
        assert!(self.cell_registers(side).iter().all(|(r, v)| s.regs[*r].same(v)), "loop registers");
        assert!(Orders::cell_words(side).iter().all(|(o, v)| s.word(&self.main.sp(*o)).same(*v)), "loop constants");
        assert!(self.default_masters().iter().all(|p| s.load(p, 1, false).same(0)), "the empty pair has no master");
        self.main.keeps_hash(s);
    }

    /// The cell stored these bytes of the pair and no others, and the loop goes on.
    fn next_cell(&self, cell: &Visit, what: &str, changes: &BTreeMap<i64, Bv>) -> Result<Never, Stop> {
        let written = cell.s.written(&value());
        assert!(changes.keys().all(|o| written.contains(o)), "every field is stored");
        for o in written {
            let want = changes.get(&o).cloned().unwrap_or_else(|| value().untouched(o));
            holds(&cell.s.cell(&value().at(o)).term().eq(want), &cell.s.path, format!("stored byte {o:#x}"));
        }
        self.arrives(&cell.s, cell.side);
        holds(&cell.s.regs[S10].eq(&cell.index + 1u64), &cell.s.path, "next index");
        cell.done(what)
    }

    fn source(&self, cell: &mut Visit) -> Result<Never, Stop> {
        let k = cell.side as i64 - 1;
        let Some(role) = cell.role()? else {
            assert!(cell.leaves_map());
            if cell.side == 1 {
                self.arrives(&cell.s, 2);
                assert!(cell.s.regs[S10].same(0), "on to the outputs");
            } else {
                assert_eq!(cell.s.pc, CELLS_DONE);
                self.main.walks_whole_map(&cell.s, 0x508);
            }
            return cell.done("no more cells");
        };
        if role.type_ {
            let key = cell.metapoint()?;
            cell.counted_under(&key);
            if cell.is(stored(k, HasMaster, 1).eq(0).not())? {
                return cell.exits(6, "second master");
            }
            return self.next_cell(cell, "master", &[(SIZE * k + HasMaster as i64, number(1, 8))].into());
        }
        if !role.lock {
            assert!(cell.leaves_map());
            return self.next_cell(cell, "other cell", &BTreeMap::new());
        }

        let c = cell.calls.load(LOAD_CELL_DATA, 89);
        if !cell.is(c.code.eq(0))? {
            return cell.failed(&c, "order data", &[1, 2]);
        }
        if cell.is(c.size.bvugt(89))? {
            return cell.exits(3, "order data too long");
        }
        if !cell.is(c.size.eq(89))? {
            return cell.exits(4, "order data too short");
        }
        let data = |start: usize, end: usize| little_endian(&c.data[start..end]);
        let mint = cell.is(data(16, 20).eq(0))?;
        if !mint && !cell.is(data(16, 20).eq(1))? {
            return cell.exits(7, "neither mint nor match");
        }
        let key = if mint {
            if cell.is(data(20, 52).eq(0).not())? {
                return cell.exits(8, "padding isn't zero");
            }
            let own = cell.metapoint()?;
            MetaPoint { index: &own.index + data(52, 56).sign_ext(32), ..own }
        } else {
            MetaPoint { index: wide(&data(52, 56), 64), tag: 1, hash: Some(data(20, 52)) }
        };
        let mut ratios = vec![];
        for (sells, start) in [(SellsCkb, 56), (SellsUdt, 72)] {
            let ratio = [data(start, start + 8), data(start + 8, start + 16)];
            let none = cell.is(ratio[0].eq(0))?;
            if none != cell.is(ratio[1].eq(0))? {
                return cell.exits(9, "half a ratio");
            }
            ratios.push((sells, (!none).then(|| ratio.map(|m| wide256(&m)))));
        }
        let min_match_log = &c.data[88];
        if cell.is(min_match_log.bvugt(64))? {
            return cell.exits(10, "minimum match too large");
        }
        match (&ratios[0].1, &ratios[1].1) {
            (Some([ckb, udt]), Some([ckb2, udt2])) => {
                let (p, q) = (times(ckb, udt2), times(udt, ckb2));
                cell.s.path.extend([p.facts, q.facts].concat());
                if cell.is(p.value.bvult(&q.value))? {
                    return cell.exits(11, "ratios that lose value");
                }
            }
            (None, None) => return cell.exits(12, "no ratio"),
            _ => {}
        }
        let mut capacities = vec![];
        for (what, field) in [("capacity", CAPACITY), ("occupied capacity", OCCUPIED_CAPACITY)] {
            let c = cell.calls.load_field(LOAD_CELL_FIELD, field, 8);
            if !cell.is(c.code.eq(0))? {
                return cell.failed(&c, what, &[1, 2]);
            }
            capacities.push(little_endian(&c.data));
        }
        let [ckb, occupied] = &capacities[..] else { unreachable!() };
        if cell.is(ckb.bvult(occupied))? {
            return cell.panics("capacity below the occupied one");
        }
        let token = cell.calls.load_field(LOAD_CELL_FIELD, TYPE_HASH, 32);
        if !cell.is(token.code.eq(0))? {
            if cell.is(token.code.eq(2))? {
                return cell.exits(13, "no token");
            }
            return cell.failed(&token, "token hash", &[1]);
        }
        cell.counted_under(&key);
        if cell.is(stored(k, SellsCkb, 8).eq(2).not())? {
            return cell.exits(14, "second order of a master");
        }

        let mut changes = BTreeMap::new();
        let mut put = |at: i64, v: &Bv| {
            let bytes = (0..v.get_size() / 8).map(|i| v.extract(8 * i + 7, 8 * i).simplify());
            changes.extend((SIZE * k + at..).zip(bytes));
        };
        for (sells, ratio) in ratios {
            put(sells as i64, &number(ratio.is_some() as u128, 64));
            for (i, field) in [CkbMul, UdtMul].into_iter().enumerate() {
                let at = sells as i64 + field as i64;
                match &ratio {
                    Some(ratio) => put(at, &ratio[i]),
                    // nobody reads the ratio of a None: anything may be there
                    None => put(at, &cell.s.number(&value().at(SIZE * k + at), 32)),
                }
            }
        }
        put(UdtHash as i64, &little_endian(&token.data));
        put(MinMatch as i64, &(number(1, 256) << wide256(min_match_log)));
        put(Ckb as i64, &wide256(ckb));
        put(Udt as i64, &wide256(&data(0, 16)));
        put(Free as i64, &wide256(&(ckb - occupied)));
        self.next_cell(cell, "order", &changes)
    }

    // --- a pair ---

    fn pair_registers(&self) -> Vec<(usize, Value)> {
        let numbers = [(S3, 0x270), (S4, 3), (S11, 2)].map(|(r, v)| (r, v.into()));
        let places = [(S2, 0x640), (S7, 0x558), (S9, 0x600), (S10, 0x688)].map(|(r, o)| (r, self.sp(o)));
        [&numbers[..], &places].concat()
    }

    fn accepts(&self, s: &State, what: &str) -> Result<(), Stop> {
        assert!(
            s.pc == PAIR && self.pair_registers().iter().all(|(r, v)| s.regs[*r].same(v)),
            "{what}: on to the next pair"
        );
        case(what);
        Ok(())
    }

    fn refuses(&self, s: &State, code: u64, what: &str) -> Result<(), Stop> {
        self.main.exits(s, code, what);
        case(format!("{what}: {code}"));
        Ok(())
    }

    /// `validate` of the source. `sizes` bounds what the cells store.
    fn check_pair(&self, mut s: State, sizes: &[Bool]) -> Result<(), Stop> {
        let path = s.path.clone();
        let is = |c: Bool| decide(&path, &c);
        let mut found = vec![];
        for k in [0, 1] {
            found.push((is(stored(k, SellsCkb, 8).eq(2).not())?, is(stored(k, HasMaster, 1).eq(0).not())?));
        }
        match found[..] {
            [(true, false), (true, false)] => {}
            [(false, false), (true, true)] | [(true, true), (false, false)] => return self.accepts(&s, "mint or melt"),
            _ => return self.refuses(&s, 21, "neither mint, melt nor match"),
        }
        let mut sells = vec![];
        for k in [0, 1] {
            sells.push([is(stored(k, SellsCkb, 8).eq(0).not())?, is(stored(k, SellsUdt, 8).eq(0).not())?]);
        }
        let mut same = vec![amount(0, UdtHash).eq(amount(1, UdtHash)), amount(0, MinMatch).eq(amount(1, MinMatch))];
        for (way, there) in [SellsCkb, SellsUdt].into_iter().zip(sells[0]) {
            if there {
                same.extend(ratio(0, way).iter().zip(&ratio(1, way)).map(|(a, b)| a.eq(b)));
            }
        }
        if sells[0] != sells[1] || !is(all(&same))? {
            return self.refuses(&s, 16, "different terms");
        }
        let [ckb_in, ckb_out] = [0, 1].map(|k| amount(k, Ckb));
        let [udt_in, udt_out] = [0, 1].map(|k| amount(k, Udt));
        let way = if sells[0][0] && is(ckb_in.bvugt(&ckb_out))? && is(udt_in.bvule(&udt_out))? {
            SellsCkb
        } else if is(ckb_in.bvule(&ckb_out))? && sells[0][1] && is(udt_in.bvugt(&udt_out))? {
            SellsUdt
        } else {
            return self.refuses(&s, 17, "wrong direction");
        };
        let [ckb_mul, udt_mul] = ratio(0, way);
        let least = amount(0, MinMatch);
        let (mut facts, mut right) = (vec![], vec![]);
        let mut calculate = |r: Product| {
            facts.extend(r.facts);
            right.push(r.fits);
            r.value
        };
        let mut worth = |ckb: &Bv, udt: &Bv| {
            let (c, u) = (calculate(times(ckb, &ckb_mul)), calculate(times(udt, &udt_mul)));
            calculate(sum(&c, &u))
        };
        let (before, after) = (worth(&ckb_in, &udt_in), worth(&ckb_out, &udt_out));
        let (left, need) = if way == SellsCkb {
            (ckb_in, calculate(sum(&ckb_out, &least)))
        } else {
            let (left, kept) = (calculate(times(&udt_in, &udt_mul)), calculate(times(&udt_out, &udt_mul)));
            let least = calculate(times(&least, &ckb_mul));
            (left, calculate(sum(&kept, &least)))
        };
        s.path.extend(facts);
        if s.pc == PANIC {
            holds(&all(&right).not(), &s.path, "panics only on overflow");
            holds(&all(&s.path).not(), sizes, "no overflow for stored orders");
            case("overflow, impossible for stored orders: panic");
            return Ok(());
        }
        let is = |c: Bool| decide(&s.path, &c);
        let sold = if way == SellsCkb { Free } else { Udt };
        if is(before.bvugt(&after))? {
            return self.refuses(&s, 18, "loses value");
        }
        if is(amount(0, sold).eq(0))? {
            return self.refuses(&s, 19, "already filled");
        }
        if is(amount(1, sold).eq(0))? {
            return self.accepts(&s, "filled");
        }
        if is(left.bvult(&need))? {
            return self.refuses(&s, 20, "match too small");
        }
        self.accepts(&s, "partly filled")
    }
}

/// One cell of the inputs (side 1) or of the outputs (side 2).
pub fn prove_side(files: &Files, side: u64) -> Vec<Statement> {
    sizes_of_products();
    let orders = Orders::new(files);
    let (mut ex, index) = (orders.exec(), unknown("index", 64));
    let ends = ex.run(orders.at_cell(side, &index));
    each_cell(&orders.main, &ends, &index, side, MISUSE, |cell| orders.source(cell));
    let name = ["inputs", "outputs"][side as usize - 1];
    let text = format!(
        "one cell of the {name}: its lock and type are compared by all 32 bytes, the data of an order is exactly 89 bytes at \
        the offsets of the source, with the checks of ratios and minimum match, the key is the meta point of its master, every \
        field is stored where the check of a pair reads it, and the exit codes come in the order of the source"
    );
    vec![Statement::new(format!("order_{name}"), text).with(Script::LimitOrder, [&ex])]
}

pub fn prove_pairs(files: &Files) -> Vec<Statement> {
    sizes_of_products();
    let orders = Orders::new(files);
    let (main, mut ex) = (&orders.main, orders.exec());
    for s in ex.run(enter(main.code.at.main, [])) {
        if s.pc != CELL {
            main.refused(&s);
            continue;
        }
        s.args_are_empty();
        orders.arrives(&s, 1);
        assert!(s.regs[S10].same(0) && main.map_is_empty(&s));
        case("first input");
    }

    // before the first pair and before a later one: the end, or the same state with a pair out of the map
    let registers = orders.pair_registers();
    let mut to_pair = orders.exec().stop_at([TAKEN]);
    let mut taken = vec![];
    for head in [main.turn(CELLS_DONE, &[(S11, orders.sp(0x980))]), main.turn(PAIR, &registers)] {
        for s in to_pair.run(head) {
            if s.notes.yields == Some(false) {
                main.exits(&s, 0, "end");
                case("end: 0");
                continue;
            }
            assert!(s.pc == TAKEN && registers.iter().all(|(r, v)| s.regs[*r].same(v)));
            assert!(s.regs[A0].same(s.word(&main.sp(0xa10))) && s.regs[A1].same(main.sp(0x980)));
            taken.push(s);
        }
    }
    assert_eq!(taken.len(), 2);
    ex.places = to_pair.places.clone();
    let (mut tags, mut sizes) = (vec![], vec![]);
    for k in [0, 1] {
        tags.extend([
            stored(k, SellsCkb, 8).bvule(2),
            stored(k, HasMaster, 1).bvule(1),
            stored(k, SellsUdt, 8).bvule(1),
        ]);
        // as one cell's proof shows: what is stored was a capacity, a multiplier or a token amount, or 2^64 at most
        let mut below = |v: Bv, bits: u32| sizes.push(v.extract(255, bits).eq(0));
        [(Ckb, 64), (Free, 64), (Udt, 128), (MinMatch, 65)].into_iter().for_each(|(f, bits)| below(amount(k, f), bits));
        [SellsCkb, SellsUdt].iter().flat_map(|way| ratio(k, *way)).for_each(|m| below(m, 64));
    }
    for s in ex.run(taken.pop().unwrap()) {
        by_source(&s, &tags, |s| orders.check_pair(s, &sizes));
    }
    let text = "for every pair of stored orders: mint, melt or match, equal terms, the direction of the match, ckb * ckb_mul + udt * \
        udt_mul not lower after it than before in exact 256-bit arithmetic, the checks for a filled order and the minimum match, \
        with the exit codes of the source in its order; no overflow for stored orders; exit 0 once all pairs are done";
    vec![Statement::new("order_pairs", text).with(Script::LimitOrder, [&ex, &to_pair])]
}
