//! The main function of Owned Owner: one cell, from the syscalls to the count it changes, and the check that every key
//! has one owned and one owner cell. One loop turn at a time, against the source.
use super::ickb_cells::{hash, DAO_TYPE_HASH};
use crate::engine::mains::*;
use crate::engine::*;

// the loop heads: the next cell, the next key
const CELL: u64 = 0x13580;
const KEY: u64 = 0x13adc;
/// The code cells of a side are counted under, and where in the value each count is.
const OWNED: i64 = 0;
const OWNER: i64 = 8;
const MISUSE: u64 = 7;

type State = crate::engine::State<Notes<()>>;

/// Keys take 48 bytes, the values behind the eleven keys 16.
fn places(leaf: &Bv, i: &Bv) -> Vec<(Value, Place)> {
    let key = alu(Alu::Add, &alu(Alu::Mul, &i.into(), &0x30.into()), &leaf.into());
    let value_ = alu(Alu::Add, &leaf.into(), &alu(Alu::Sll, &i.into(), &4.into()));
    vec![(key, Block::new("stored").at(0)), (value_, value().at(-0x210))]
}

struct Owners {
    main: Main,
    /// Registers kept over all loops.
    kept: Vec<(usize, Value)>,
}

impl Owners {
    fn at_head(&self, pc: u64, side: u64, known: &[(usize, Value)]) -> State {
        let mut s = self.main.turn(pc, &[&self.kept[..], known].concat());
        for (o, v) in [(0, side), (0x28, 1), (0x30, 2)] {
            s.store(&self.main.sp(o), v, 8);
        }
        s
    }

    fn arrives(&self, s: &State, pc: u64, side: u64) {
        assert_eq!(s.pc, pc);
        assert!(self.kept.iter().all(|(r, v)| s.regs[*r].same(v)), "loop registers");
        assert!(
            [(0, side), (0x28, 1), (0x30, 2)].iter().all(|(o, v)| s.word(&self.main.sp(*o)).same(*v)),
            "loop constants"
        );
        assert!(pc != CELL || s.regs[S10].same(side));
        self.main.keeps_hash(s);
    }

    fn source(&self, cell: &mut Visit) -> Result<Never, Stop> {
        let next_cell = |cell: &Visit, what: &str| {
            self.arrives(&cell.s, CELL, cell.side);
            holds(&cell.s.regs[S5].eq(&cell.index + 1u64), &cell.s.path, "next index");
            cell.done(what)
        };
        let Some(role) = cell.role()? else {
            self.arrives(&cell.s, KEY, cell.side);
            assert!(cell.leaves_map() && cell.s.regs[S0].same(0x30));
            self.main.walks_whole_map(&cell.s, 0xc0);
            return cell.done("no more cells");
        };
        let (key, counts, other) = if role.type_ {
            // an owner names an owned cell by its distance
            let mut key = cell.metapoint()?;
            let c = cell.calls.load(LOAD_CELL_DATA, 4);
            if !cell.is(c.code.eq(0))? {
                return cell.failed(&c, "distance", &[1, 2]);
            }
            if cell.is(c.size.bvult(4))? {
                return cell.exits(4, "distance too short");
            }
            key.index += little_endian(&c.data).sign_ext(32);
            (key, OWNER, OWNED)
        } else if role.lock {
            // an owned cell is a withdrawal request of the DAO
            let c = cell.calls.load_field(LOAD_CELL_FIELD, TYPE_HASH, 32);
            let typed = cell.is(c.code.eq(0))?;
            if !typed && !cell.is(c.code.eq(2))? {
                return cell.failed(&c, "type hash", &[1]);
            }
            if !typed || !cell.is(little_endian(&c.data).eq(hash(DAO_TYPE_HASH)))? {
                return cell.exits(6, "not a DAO cell");
            }
            let c = cell.calls.load(LOAD_CELL_DATA, 8);
            if !cell.is(all(&[c.code.eq(0), c.size.eq(8), little_endian(&c.data).eq(0).not()]))? {
                return cell.exits(6, "not a withdrawal request");
            }
            (cell.metapoint()?, OWNED, OWNER)
        } else {
            assert!(cell.leaves_map());
            return next_cell(cell, "other cell");
        };
        cell.counted_under(&key);
        let before = |o: i64| value().untouched_number(o, 8);
        if cell.is(before(counts).eq(u64::MAX))? {
            return cell.panics("count overflow");
        }
        let after = [cell.value(counts).eq(before(counts) + 1u64), cell.value(other).eq(before(other))];
        holds(&all(&after), &cell.s.path, "one more");
        next_cell(cell, if counts == OWNED { "owned" } else { "owner" })
    }
}

pub fn prove(files: &Files) -> Vec<Statement> {
    let map = Map { at: 0x48, entry: 0x50, metapoint: true, default: None, places };
    let main = Main { code: Code::new(files, Script::OwnedOwner), frame: 0x1d0, hash_at: 8, map };
    let mut ex = main.exec(main.code.exec_with_c()).replace(main.code.at.array_eq, array_eq);
    ex = ex.stop_at([CELL, KEY]).answer_syscalls(node_answers);
    let sp = |o| Value::from(main.sp(o));
    let kept = vec![
        (S3, 2.into()),
        (S8, sp(0xc9)),
        (S11, sp(0xe0)),
        (S2, sp(0x99)),
        (S4, sp(0xb0)),
        (S6, u64::MAX.into()),
        (S7, 5.into()),
    ];
    let owners = Owners { main, kept };
    let main = &owners.main;

    for s in ex.run(enter(main.code.at.main, [])) {
        if s.pc != CELL {
            main.refused(&s);
            continue;
        }
        s.args_are_empty();
        owners.arrives(&s, CELL, 1);
        assert!(s.regs[S5].same(0) && main.map_is_empty(&s));
        case("first input");
    }
    let index = unknown("index", 64);
    let paired = all(&[OWNED, OWNER].map(|o| value().untouched_number(o, 8).eq(1)));
    for side in [1, 2] {
        let ends = ex.run(owners.at_head(CELL, side, &[(S5, (&index).into()), (S10, side.into())]));
        each_cell(main, &ends, &index, side, MISUSE, |cell| owners.source(cell));
        for mut s in ex.run(owners.at_head(KEY, side, &[(S0, 0x30.into())])) {
            s.path.push(Block::new("stored").untouched(8).bvule(1)); // the tag of a stored key: None or Some
            if !ex.feasible(&s.path, None) {
                continue;
            }
            if s.pc == KEY {
                assert!(s.notes.yields == Some(true) && s.regs[S0].same(0x30));
                owners.arrives(&s, KEY, side);
                holds(&paired, &s.path, "one of each");
                case("one of each");
            } else if s.notes.yields == Some(true) {
                main.exits(&s, 8, "not one of each");
                holds(&paired.not(), &s.path, "not one of each");
                case("not one of each: 8");
            } else if side == 1 {
                owners.arrives(&s, CELL, 2);
                assert!(s.regs[S5].same(0) && main.map_is_empty(&s));
                case("on to the outputs");
            } else {
                main.exits(&s, 0, "end");
                case("end: 0");
            }
        }
    }
    let text = "for any number of cells: the key of an owner is its own meta point plus the signed 32-bit distance in its first 4 \
        bytes, an owned cell has to be a DAO withdrawal request, each count grows by 1 under its key, and every key needs \
        exactly one owned and one owner cell, in the inputs and in the outputs apart, else 8";
    vec![Statement::new("owned_owner_main", text).with(Script::OwnedOwner, [&ex])]
}
