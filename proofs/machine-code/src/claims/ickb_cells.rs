//! What iCKB Logic reads from a cell, down to the syscall: its receipt, token amount, capacity and rate, the conversion
//! of CKB to iCKB, and what kind of cell it is.
//!
//! Each function of the deployed code runs from its entry to its return, for any answer of the node. The division comes
//! from division.rs.
use crate::engine::*;

const OUT: fn() -> Place = || Block::new("out").at(0);
/// The offset of the accumulated rate in a header.
const RATE_AT: u64 = 168;
const SOFT_CAP: u64 = 100_000 * 100_000_000;
pub const DAO_TYPE_HASH: &str = "cc77c4deac05d68ab5b26828f0bf4565a8d73113d7bb7e92b8362b8a74e58e58";

// ckb-std's Result<_, SysError>: 0 index out of bound, 1 item missing, 2 length not enough, 3 encoding, 4 unknown, 5 Ok
const SHORT: u64 = 3;
const UNKNOWN: u64 = 4;
const OK: u64 = 5;

/// A 32-byte hash as the number its bytes make.
pub fn hash(hex: &str) -> Bv {
    let bytes = (0..32).map(|i| number(u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap() as u128, 8));
    little_endian(&bytes.collect::<Vec<_>>())
}

/// One end of a function, next to the source.
struct End {
    s: State,
    calls: Requests,
}

impl End {
    fn is(&self, condition: Bool) -> Result<bool, Stop> {
        decide(&self.s.path, &condition)
    }

    fn holds(&self, goal: Bool, what: &str) {
        holds(&goal, &self.s.path, what);
    }

    fn byte(&self, offset: i64) -> Bv {
        self.s.number(&OUT().plus(offset), 1)
    }

    fn word(&self, offset: i64) -> Bv {
        self.s.number(&OUT().plus(offset), 8)
    }

    fn number(&self, offset: i64, n: usize) -> Bv {
        self.s.number(&OUT().plus(offset), n)
    }

    fn done(&self) -> Result<(), Stop> {
        self.calls.over();
        Ok(())
    }

    fn panics(&self) -> Result<(), Stop> {
        assert_eq!(self.s.pc, PANIC, "panics");
        self.done()
    }

    /// The error ckb-std makes of the code of a syscall.
    fn sys_error(&self, c: &Syscall, at: i64) -> Result<(), Stop> {
        let kind = if self.is(c.code.eq(1))? {
            0
        } else if self.is(c.code.eq(2))? {
            1
        } else {
            UNKNOWN
        };
        self.holds(self.word(at).eq(kind), "error kind");
        if kind == UNKNOWN {
            self.holds(self.word(at + 8).eq(&c.code), "error code");
        }
        self.done()
    }

    /// The exit code the scripts make of it: 1 and 2 stay, too little data is 4, and any other code panics.
    fn exit_code(&self, c: &Syscall) -> Result<(), Stop> {
        if self.is(c.code.bvugt(2))? {
            return self.panics();
        }
        let code = c.code.eq(0).ite(&number(4, 8), &c.code.extract(7, 0));
        self.holds(all(&[self.byte(0).eq(1), self.byte(1).eq(code)]), "exit code");
        self.done()
    }
}

struct Cells {
    code: Code,
    index: Bv,
    source: Bv,
}

impl Cells {
    /// Runs a function from its entry and follows the source on each path.
    fn prove(
        &self,
        ex: Exec,
        f: u64,
        arguments: &[Value],
        name: &str,
        text: &str,
        source: impl Fn(&mut End) -> Result<(), Stop>,
    ) -> Statement {
        self.prove_for(ex, f, arguments, &self.index, &self.source, name, text, source)
    }

    #[allow(clippy::too_many_arguments)]
    fn prove_for(
        &self,
        ex: Exec,
        f: u64,
        arguments: &[Value],
        index: &Bv,
        source: &Bv,
        name: &str,
        text: &str,
        follow: impl Fn(&mut End) -> Result<(), Stop>,
    ) -> Statement {
        let mut ex = ex.answer_syscalls(node_answers);
        let blocks: Vec<Block> =
            arguments.iter().filter_map(|a| if let Value::At(p) = a { Some(p.block.clone()) } else { None }).collect();
        for s in ex.run(enter(f, arguments.iter().cloned())) {
            if s.pc != PANIC {
                returned_writing(&s, &blocks.iter().collect::<Vec<_>>());
            }
            by_source(&s, &[], |s| {
                let calls = Requests::new(&s, index, source);
                follow(&mut End { s, calls })
            });
        }
        Statement::new(name, text).with(self.code.script, [&ex])
    }

    fn of_cell(&self) -> [Value; 3] {
        [OUT().into(), (&self.index).into(), (&self.source).into()]
    }
}

/// `[u8; 32] == [u8; 32]`, the same function in the three scripts.
fn prove_array_eq(files: &Files) -> Statement {
    let (a, b) = (Block::new("a"), Block::new("b"));
    let runs = SCRIPTS.map(|script| {
        let code = Code::new(files, script);
        let mut ex = code.exec_with_c::<()>();
        for s in ex.run(enter(code.at.array_eq, [a.at(0).into(), b.at(0).into()])) {
            returned_writing(&s, &[]);
            let equal = a.untouched_number(0, 32).eq(b.untouched_number(0, 32));
            holds(&s.regs[A0].eq(yes_or_no(&equal)), &s.path, "array equality");
        }
        (script, ex)
    });
    let statement =
        Statement::new("spec_eq", "two arrays of 32 bytes are equal only if all 32 bytes are, in the three scripts");
    runs.iter().fold(statement, |s, (script, ex)| s.with(*script, [ex]))
}

/// n / d rounded down as one unknown, as division.rs proves it, and what this file uses of it: it is at most n.
fn divided(n: &Bv, d: &Bv) -> (Bv, Bool) {
    let sort = z3::Sort::bitvector(128);
    let (n, d) = (n.simplify(), d.simplify());
    let q = z3::FuncDecl::new("floor", &[&sort, &sort], &sort).apply(&[&n, &d]).as_bv().unwrap();
    (q.clone(), d.eq(0).not().implies(q.bvule(n)))
}

fn divide(ex: &mut Exec, mut s: State) -> Vec<State> {
    let (n, d) = (s.regs[A1].term().concat(s.regs[A0].term()), wide(&s.regs[A2].term(), 128));
    assert!(s.regs[A3].same(0), "a divisor of 64 bits");
    holds(&d.eq(0).not(), &s.path, "a divisor but 0");
    let (q, at_most_n) = divided(&n, &d);
    s.path.push(at_most_n);
    vec![back(ex, s, &[low(&q).into(), high(&q).into()])]
}

pub fn prove(files: &Files) -> Vec<Statement> {
    let code = Code::new(files, Script::IckbLogic);
    let at = code.at;
    let cells = Cells { code, index: unknown("index", 64), source: unknown("source", 64) };
    let ex = || cells.code.exec::<()>();
    let loaded = |c: &Syscall, n: u64| all(&[c.code.eq(0), c.size.bvuge(n)]);
    let mut statements = vec![prove_array_eq(files)];

    let text = "a receipt needs at least 12 bytes of data: the quantity is bytes 0 to 4, the amount bytes 4 to 12";
    statements.push(cells.prove(ex(), at.extract_receipt_data, &cells.of_cell(), "receipt", text, |e| {
        let c = e.calls.load(LOAD_CELL_DATA, 12);
        if !e.is(loaded(&c, 12))? {
            return e.exit_code(&c);
        }
        let (quantity, amount) = (little_endian(&c.data[..4]), little_endian(&c.data[4..]));
        e.holds(all(&[e.byte(0).eq(0), e.number(8, 4).eq(quantity), e.word(16).eq(amount)]), "receipt");
        e.done()
    }));

    let text = "a token amount needs at least 16 bytes of data and is their little-endian value";
    statements.push(cells.prove(ex(), at.extract_udt_amount, &cells.of_cell(), "udt", text, |e| {
        let c = e.calls.load(LOAD_CELL_DATA, 16);
        if !e.is(c.code.eq(0))? {
            e.holds(e.word(0).eq(1), "token amount fails");
            return e.sys_error(&c, 8);
        }
        if e.is(c.size.bvuge(16))? {
            e.holds(all(&[e.word(0).eq(0), e.number(16, 16).eq(little_endian(&c.data))]), "token amount");
        } else {
            e.holds(all(&[e.word(0).eq(1), e.word(8).eq(SHORT)]), "token amount too short");
        }
        e.done()
    }));

    let text = "the accumulated rate is bytes 168 to 176 of the cell's header";
    statements.push(cells.prove(ex(), at.extract_accumulated_rate, &cells.of_cell(), "rate", text, |e| {
        let c = e.calls.load_from(LOAD_HEADER, RATE_AT, 8);
        if !e.is(c.code.eq(0))? {
            return e.sys_error(&c, 0);
        }
        if e.is(c.size.bvuge(8))? {
            e.holds(all(&[e.word(0).eq(OK), e.word(8).eq(little_endian(&c.data))]), "rate");
        } else {
            e.holds(e.word(0).eq(SHORT), "header too short");
        }
        e.done()
    }));

    let text = "the unused capacity is the capacity less the occupied capacity, a negative one panics";
    statements.push(cells.prove(ex(), at.extract_unused_capacity, &cells.of_cell(), "unused", text, |e| {
        let mut amounts = vec![];
        for field in [CAPACITY, OCCUPIED_CAPACITY] {
            let c = e.calls.load_field(LOAD_CELL_FIELD, field, 8);
            if !e.is(c.code.eq(0))? {
                return e.sys_error(&c, 0);
            }
            amounts.push(little_endian(&c.data));
        }
        if e.is(amounts[0].bvult(&amounts[1]))? {
            return e.panics();
        }
        e.holds(all(&[e.word(0).eq(OK), e.word(8).eq(&amounts[0] - &amounts[1])]), "unused capacity");
        e.done()
    }));

    let is_deposit = |c: &Syscall| all(&[c.code.eq(0), c.size.eq(8), little_endian(&c.data).eq(0)]);
    let text = "deposit data is exactly 8 zero bytes";
    statements.push(cells.prove(ex(), at.is_deposit_data, &cells.of_cell()[1..], "is_deposit_data", text, |e| {
        let c = e.calls.load(LOAD_CELL_DATA, 8);
        e.holds(e.s.regs[A0].eq(yes_or_no(&is_deposit(&c))), "deposit data");
        e.done()
    }));

    statements.push(prove_conversion(&cells));
    statements.push(prove_kind(&cells, is_deposit));
    statements
}

fn prove_conversion(cells: &Cells) -> Statement {
    let (x, y) = (Int::new_const("x"), Int::new_const("y"));
    holds(&all(&[x.ge(0), y.ge(1)]).implies((&x / &y).le(&x)), &[], "a quotient is at most the dividend");
    let scale = Int::from_u64(10u64.pow(16));
    holds(
        &all(&[x.ge(0), x.lt(power(64))]).implies((&x * scale).lt(power(118))),
        &[],
        "amount * 10^16 fits in 128 bits",
    );

    let amount = unknown("amount", 64);
    let ex = cells.code.exec::<()>().replace(cells.code.at.udivti3, divide).opaque(Products::All, false);
    let arguments = [&cells.of_cell()[..], &[(&amount).into()]].concat();
    let text =
        "v = floor(amount * 10^16 / rate) up to the soft cap of 10^13, above it v - floor((v - 10^13) / 10), for \
        every amount and every rate but 0, which panics";
    cells.prove(ex, cells.code.at.deposit_to_ickb, &arguments, "deposit_to_ickb", text, |e| {
        let c = e.calls.load_from(LOAD_HEADER, RATE_AT, 8);
        if !e.is(all(&[c.code.eq(0), c.size.bvuge(8)]))? {
            return e.exit_code(&c);
        }
        let (rate, cap) = (little_endian(&c.data), number(SOFT_CAP as u128, 128));
        if e.is(rate.eq(0))? {
            return e.panics();
        }
        let scaled = product(&(&amount).into(), &10u64.pow(16).into(), Products::All);
        let (value, fact) = divided(&scaled, &wide(&rate, 128));
        let (discount, more) = divided(&(&value - &cap), &number(10, 128));
        e.s.path.extend([fact, more]);
        let ickb = value.bvugt(&cap).ite(&(&value - discount), &value);
        e.holds(all(&[e.byte(0).eq(0), e.number(16, 16).eq(ickb)]), "conversion");
        e.done()
    })
}

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Deposit,
    Xudt,
    Logic,
    Other,
    None,
}

fn prove_kind(cells: &Cells, is_deposit: impl Fn(&Syscall) -> Bool) -> Statement {
    /// None of Option<Result<(usize, Source, CellType), Error>>.
    const NO_MORE: u64 = (1 << 56) + 3;
    const MISUSE: u64 = 6;
    // the iterator: source, index, the hash of this script, the hash of the token
    let iter = Block::new("iter");
    let (source, index) = (iter.untouched_number(0, 8), iter.untouched_number(8, 8));
    let (logic, xudt, dao) = (iter.untouched_number(16, 32), iter.untouched_number(48, 32), hash(DAO_TYPE_HASH));
    let ex = cells.code.exec_with_c::<()>().replace(cells.code.at.array_eq, array_eq);
    let text = "a cell is a deposit, a receipt, tokens or unknown as the source says, by all 32 bytes of its lock and \
        type hash, and a misused script is refused";
    let arguments = [OUT().into(), iter.at(0).into()];
    cells.prove_for(ex, cells.code.at.cell_type_next, &arguments, &index, &source, "next", text, |e| {
        let field = |e: &End, at: i64, n: usize| e.s.number(&iter.at(at), n);
        // script_type of the source
        let kind = |e: &mut End, hash: &Bv| -> Result<Kind, Stop> {
            if e.is(hash.eq(&dao))? {
                let c = e.calls.load(LOAD_CELL_DATA, 8);
                return Ok(if e.is(is_deposit(&c))? { Kind::Deposit } else { Kind::Other });
            }
            Ok(if e.is(hash.eq(&xudt))? {
                Kind::Xudt
            } else if e.is(hash.eq(&logic))? {
                Kind::Logic
            } else {
                Kind::Other
            })
        };
        let returns = |e: &End| {
            e.holds(
                all(&[field(e, 0, 8).eq(&source), field(e, 16, 32).eq(&logic), field(e, 48, 32).eq(&xudt)]),
                "the rest of the iterator",
            );
            e.done()
        };
        let error = |e: &End, code: Bv| {
            e.holds(all(&[e.word(0).eq(0), e.byte(8).eq(code)]), "error");
            returns(e)
        };
        let lock = e.calls.load_field(LOAD_CELL_FIELD, LOCK_HASH, 32);
        let type_ = e.calls.load_field(LOAD_CELL_FIELD, TYPE_HASH, 32);
        if e.is(lock.code.eq(1))? {
            e.holds(e.word(0).eq(NO_MORE), "no more cells");
            return returns(e);
        }
        for (c, fine) in [(&lock, lock.code.eq(0)), (&type_, any(&[type_.code.eq(0), type_.code.eq(2)]))] {
            if !e.is(fine)? {
                return if e.is(c.code.bvugt(2))? { e.panics() } else { error(e, c.code.extract(7, 0)) };
            }
        }
        let lock = kind(e, &little_endian(&lock.data))?;
        let type_ = if e.is(type_.code.eq(2))? { Kind::None } else { kind(e, &little_endian(&type_.data))? };
        let cell = match (lock, type_) {
            (Kind::Logic, Kind::Deposit) => 1u64,
            (Kind::Deposit | Kind::Xudt | Kind::Logic, _) => return error(e, number(MISUSE as u128, 8)),
            (_, Kind::Logic) => 2,
            (_, Kind::Xudt) => 3,
            _ => 0,
        };
        if e.is(index.eq(u64::MAX))? {
            return e.panics();
        }
        let found =
            [e.word(0).eq(&source), e.word(8).eq(&index), e.byte(16).eq(cell), field(e, 8, 8).eq(&index + 1u64)];
        e.holds(all(&found), "kind of cell");
        returns(e)
    })
}
