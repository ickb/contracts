//! Which script am I: load_script_hash and has_empty_args in the three scripts, and in iCKB Logic cell_type_iter, which
//! builds the hash of the script of the token.
//!
//! Scripts come from the node as well-formed molecule tables with unknown code hash, hash type and args. allocator.rs
//! proves that blocks in use are apart.
use super::token_hash::LENGTH;
use crate::engine::*;
use std::rc::Rc;

/// The data of a script without its args.
const TABLE: usize = 53;
/// The longest args molecule can express: the size of the whole script is a number of 32 bits.
const LONGEST: u64 = u32::MAX as u64 - TABLE as u64;
/// The data hash of the deployed xUDT.
pub const XUDT_CODE_HASH: &str = "50bd8d6680b8b9cf98b73f3c08faf8b2a21914311954118ad6609be6e78a1b95";
/// Hash type data1.
const DATA1: u8 = 2;
/// How the args of the token end: iCKB Logic owns it as an input type script.
pub const OWNER_FLAGS: [u8; 4] = [0, 0, 0, 0x80];

/// Blocks in use with their size, those freed, and what the node was asked.
#[derive(Clone, Default)]
struct Notes {
    blocks: usize,
    live: Vec<(Block, Bv)>,
    dead: Vec<Block>,
    /// An allocation found no room.
    full: bool,
    /// The number of the syscall and its index.
    asked: Vec<(u64, Value)>,
    hashed: bool,
}
type State = crate::engine::State<Notes>;
type Ex = Exec<Notes>;

fn out(offset: i64) -> Place {
    Block::new("out").at(offset)
}

// --- the heap --------------------------------------------------------------------------------------------------------

fn within(s: &State, (block, size): &(Block, Bv)) {
    let written = s.written(block);
    if let (Some(first), Some(last)) = (written.first(), written.last()) {
        assert!(*first >= 0, "writes before a block");
        holds(&size.bvugt(*last as u64), &s.path, "writes inside a block");
    }
}

/// A block of the size asked for, or null: allocator.rs proves that nothing else comes back. The size may be unknown.
fn alloc(ex: &mut Ex, mut s: State) -> Vec<State> {
    let size = s.regs[A2].term();
    holds(&size.eq(0).not(), &s.path, "asks for some bytes");
    let mut none = s.clone();
    none.notes.full = true;
    let block = Block::new(format!("heap{}", s.notes.blocks));
    s.notes.blocks += 1;
    s.notes.live.push((block.clone(), size));
    vec![back(ex, none, &[0.into()]), back(ex, s, &[block.at(0).into()])]
}

/// Only a block in use, by its start, with the size it was asked for.
fn dealloc(ex: &mut Ex, mut s: State) -> Vec<State> {
    let p = ex.place_in(&s, A1);
    let i = s.notes.live.iter().position(|(b, _)| *b == p.block).expect("frees a block in use");
    let block = s.notes.live.remove(i);
    assert!(p.offset == 0, "frees a block by its start");
    holds(&s.regs[A3].eq(&block.1), &s.path, "frees a whole block");
    within(&s, &block);
    s.forget(ex, &block.0);
    s.notes.dead.push(block.0);
    vec![back(ex, s, &[])]
}

/// Blocks in use were used within their size, freed ones not again.
fn heap_kept(s: &State) {
    s.notes.live.iter().for_each(|b| within(s, b));
    assert!(s.notes.dead.iter().all(|b| s.written(b).is_empty()), "writes to a freed block");
}

/// These `n` bytes lie in one block in use, or in the stack below the caller.
fn inside(s: &State, p: &Place, n: &Bv) {
    let end = if p.block == Block::stack() {
        number(0, 64)
    } else {
        let block = s.notes.live.iter().find(|(b, _)| *b == p.block);
        assert!(p.offset >= 0, "before a block");
        block.expect("a block in use").1.clone()
    };
    // the distance to the end doesn't wrap around: the place itself lies before it
    let room = end - p.offset;
    holds(&all(&[room.bvsge(0u64), n.bvule(&room)]), &s.path, "inside a block");
}

/// Writes `n` bytes, a number the proof doesn't know: these first ones, and then anything. What follows the first bytes
/// of a script are its args, and no statement here says what they are.
fn write_some(ex: &mut Ex, s: &mut State, to: &Place, n: &Bv, first: Vec<Cell>) {
    assert!(to.block != Block::stack(), "writes to the heap");
    inside(s, to, n);
    s.forget_from(ex, to);
    s.put(to, first);
}

/// As many bytes as there are for sure, up to the args of a script.
fn for_sure(s: &State, n: &Bv) -> usize {
    (1..=TABLE).take_while(|least| matches!(check(&n.bvuge(*least as u64), &s.path), Verdict::Proven)).count()
}

/// memcpy, of an unknown length too.
fn copy(ex: &mut Ex, mut s: State) -> Vec<State> {
    let Value::Term(n) = s.regs[A2].clone() else { return memcpy(ex, s) };
    ex.lengths.insert((Routine::Memcpy, 0, ANY_LENGTH));
    let (to, from) = (ex.place_in(&s, A0), ex.place_in(&s, A1));
    assert!(to.block != from.block, "blocks apart");
    inside(&s, &from, &n);
    let first = s.cells(&from, for_sure(&s, &n));
    write_some(ex, &mut s, &to, &n, first);
    vec![back(ex, s, &[to.into()])]
}

/// memset, of an unknown length too.
fn fill(ex: &mut Ex, mut s: State) -> Vec<State> {
    let Value::Term(n) = s.regs[A2].clone() else { return memset(ex, s) };
    ex.lengths.insert((Routine::Memset, 0, ANY_LENGTH));
    let (to, byte) = (ex.place_in(&s, A0), cells_of(&s.regs[A1]).swap_remove(0));
    let first = vec![byte; for_sure(&s, &n)];
    write_some(ex, &mut s, &to, &n, first);
    vec![back(ex, s, &[to.into()])]
}

fn exec(code: &Code) -> Ex {
    let at = code.at;
    let ex = code.exec_with_c().replace(at.memcpy, copy).replace(at.memset, fill);
    ex.replace(at.alloc, alloc).replace(at.dealloc, dealloc).replace(at.out_of_memory, panics)
}

/// The ends of a run, but for those where the memory ran out: there it panics.
fn ends(ex: &mut Ex, s: State) -> Vec<State> {
    let (full, ends): (Vec<State>, Vec<State>) = ex.run(s).into_iter().partition(|s| s.notes.full);
    for s in full {
        assert_eq!(s.pc, PANIC, "goes on without memory");
        case("no memory left: panic");
    }
    ends
}

fn the_end(ex: &mut Ex, s: State) -> State {
    let mut ends = ends(ex, s);
    assert_eq!(ends.len(), 1, "one path");
    ends.pop().unwrap()
}

fn is_back(s: &State) {
    heap_kept(s);
    returned(s);
}

// --- scripts as the node gives them ----------------------------------------------------------------------------------

fn unknown_bytes(name: &str, n: usize) -> Vec<Bv> {
    (0..n).map(|i| unknown(format!("{name}[{i}]"), 8)).collect()
}

fn known_bytes(bytes: &[u8]) -> Vec<Bv> {
    bytes.iter().map(|b| number(*b as u128, 8)).collect()
}

/// The data of a script up to its args, for args of this length.
fn table(code_hash: &[Bv], hash_type: &Bv, args: &Bv) -> Vec<Bv> {
    let u32 = |v: Bv| (0..4).map(|i| v.extract(8 * i + 7, 8 * i).simplify()).collect::<Vec<_>>();
    let offsets = [16, 48, 49].map(|n| u32(number(n, 64))).concat();
    let table =
        [u32(args + TABLE as u64), offsets, code_hash.to_vec(), vec![hash_type.clone()], u32(args.clone())].concat();
    assert_eq!(table.len(), TABLE);
    table
}

/// The data of a script with args of any length.
#[derive(Clone)]
struct Data {
    table: Rc<Vec<Bv>>,
    size: Bv,
    args: &'static str,
}

impl Data {
    fn new(code_hash: &[Bv], hash_type: &Bv, args: &'static str, length: &Bv) -> Data {
        let size = (length + TABLE as u64).simplify();
        Data { table: Rc::new(table(code_hash, hash_type, length)), size, args }
    }

    /// The byte at this place, if the script is that long.
    fn byte(&self, i: usize) -> Bv {
        self.table.get(i).cloned().unwrap_or_else(|| unknown(format!("{}[{}]", self.args, i - TABLE), 8))
    }
}

/// The data of a script, or an error code.
#[derive(Clone)]
enum Answer {
    Script(Data),
    Error(Bv),
}

/// Answers with this script, and with the lock of any output.
fn node(own: Answer, lock: Option<Answer>) -> impl Fn(&mut Ex, State) -> Vec<State> {
    move |ex, mut s| {
        let (buffer, length) = (ex.place_in(&s, A0), ex.place_in(&s, A1));
        let known = |r: usize| s.regs[r].known().expect("a known request");
        let (request, skip, room) = (known(A7), known(A2) as usize, s.word(&length));
        let answer = if request == LOAD_SCRIPT {
            &own
        } else {
            assert_eq!((request, known(A4), known(A5)), (LOAD_CELL_FIELD, 2, LOCK), "the lock of an output");
            lock.as_ref().expect("no output is asked for")
        };
        s.notes.asked.push((request, s.regs[A3].clone()));
        s.regs[A0] = match answer {
            Answer::Error(code) => code.into(),
            Answer::Script(script) => {
                holds(&script.size.bvuge(TABLE.max(skip) as u64), &s.path, "asks for bytes the script has");
                let rest = (&script.size - skip as u64).simplify();
                if let Some(room) = room.known() {
                    let old = s.cells(&buffer, room as usize);
                    let bytes = (skip..).zip(&old).map(|(i, old)| match script.byte(i) {
                        byte if i < TABLE => byte,
                        byte => script.size.bvugt(i as u64).ite(&byte, &old.term()).simplify(),
                    });
                    s.put_bytes(&buffer, &bytes.collect::<Vec<_>>());
                } else {
                    assert!(skip >= TABLE, "a read of unknown length gives args");
                    write_some(ex, &mut s, &buffer, &room.term(), vec![]);
                }
                s.store(&length, rest, 8);
                0.into()
            }
        };
        vec![s]
    }
}

fn prove_script_hash(code: &Code) -> Statement {
    let mut ex = exec(code).answer_syscalls(node_answers);
    for s in ex.run(enter(code.at.load_script_hash, [out(0).into()])) {
        is_back(&s);
        let [c] = &s.syscalls[..] else { panic!("one syscall") };
        assert_eq!(c.room, 32);
        holds(&all(&[c.number.eq(LOAD_SCRIPT_HASH), c.offset.eq(0)]), &s.path, "asks for the hash of this script");
        let loaded = all(&[c.code.eq(0), c.size.bvule(32)]);
        holds(&s.number(&out(0), 1).eq(0).eq(&loaded), &s.path, "loaded");
        let whole = all(&[loaded, c.size.eq(32)]);
        holds(&whole.implies(s.number(&out(1), 32).eq(little_endian(&c.data))), &s.path, "all 32 bytes, in order");
    }
    let script = code.script;
    let text = format!("{script}: load_script_hash returns all 32 bytes of the answer of the node, in order");
    Statement::new(format!("script_hash_{script}"), text).with(script, [&ex])
}

/// has_empty_args of one script. Its loop head: before the lock of the next output is loaded.
struct EmptyArgs<'a> {
    code: &'a Code,
    next_lock: u64,
    hash_type: Bv,
    /// The first state at the loop head.
    arrival: Option<State>,
}

/// What it says.
fn answers(s: &State, yes: bool) {
    is_back(s);
    holds(&all(&[s.number(&out(0), 8).eq(5), s.number(&out(8), 1).eq(yes as u64)]), &s.path, "answer");
}

impl EmptyArgs<'_> {
    // offsets in its frame
    const OUTPUTS: i64 = 0x50;
    const INDEX: i64 = 0x58;
    /// This script, its code hash, its args: pointer, room and length each.
    const PARTS: [i64; 3] = [8, 0x20, 0x38];
    const SAVED: [i64; 5] = [0xa8, 0xb0, 0xb8, 0xc0, 0xc8];

    /// Before output k, with everything about this script as the first turn had it.
    fn at_head(&mut self, s: &State, k: &Bv) {
        heap_kept(s);
        let first = self.arrival.get_or_insert_with(|| s.clone());
        let in_use = |s: &State| s.notes.live.iter().map(|(b, _)| b.clone()).collect::<Vec<_>>();
        assert!(in_use(s) == in_use(first), "an output leaves no memory in use");
        let Value::At(sp) = first.regs[SP].clone() else { panic!("a frame") };
        let word = |s: &State, o: i64| s.word(&sp.plus(o));
        assert!(s.regs[SP].same(&sp) && s.regs[S2].same(out(0)));
        let turn = [s.regs[S3].eq(wide(&self.hash_type, 64)), word(s, Self::OUTPUTS).eq(2), word(s, Self::INDEX).eq(k)];
        holds(&all(&turn), &s.path, "hash type, outputs, index");
        for part in Self::PARTS {
            assert!(
                [0, 8, 16].iter().all(|o| word(s, part + o).same(word(first, part + o))),
                "the parts of this script"
            );
            let n = word(s, part + 16).known().expect("a known length") as usize;
            if let Value::At(p) = word(s, part) {
                assert!(same_cells(&s.cells(&p, n), &first.cells(&p, n)), "their content");
            }
        }
        assert!(Self::SAVED.iter().all(|o| word(s, *o).same(word(first, *o))), "saved registers");
        assert!(S[4..].iter().all(|r| s.regs[*r] == saved(*r)), "registers it doesn't save");
    }

    fn later(&self, index: &Bv) -> State {
        let mut s = self.arrival.clone().expect("a first turn");
        (s.path, s.notes.asked) = (vec![], vec![]);
        let Value::At(sp) = s.regs[SP].clone() else { panic!("a frame") };
        s.store(&sp.plus(Self::INDEX), index, 8);
        for r in CALLER_SAVED.into_iter().chain([S0, S1]) {
            s.regs[r] = unknown(format!("later_x{r}"), 64).into();
        }
        s
    }

    fn prove(mut self) -> Statement {
        let (entry, script) = (self.code.at.has_empty_args, self.code.script);
        let start = || enter::<Notes>(entry, [out(0).into()]);
        let mut ex = exec(self.code).stop_at([self.next_lock]);
        let mine = unknown_bytes("code_hash", 32);
        let own = |args: &Bv| Answer::Script(Data::new(&mine, &self.hash_type, "own", args));
        let code = unknown("code", 64);

        // this script has args: no
        let args = unknown("own_length", 64);
        ex = ex.answer_syscalls(node(own(&args), None));
        let mut s = start();
        s.path = vec![args.eq(0).not(), args.bvule(LONGEST)];
        for s in ends(&mut ex, s) {
            answers(&s, false);
            assert!(s.notes.asked.iter().all(|(request, _)| *request == LOAD_SCRIPT));
            case(format!("args, script read in {} parts: no", s.notes.asked.len()));
        }
        // an error is handed on
        for (error, kind) in [(number(1, 64), 0), (number(2, 64), 1), (code.clone(), 4)] {
            ex = ex.answer_syscalls(node(Answer::Error(error.clone()), None));
            let mut s = start();
            s.path = vec![code.bvugt(2)];
            let s = the_end(&mut ex, s);
            is_back(&s);
            holds(&s.number(&out(0), 8).eq(kind), &s.path, "error kind");
            if kind == 4 {
                holds(&s.number(&out(8), 8).eq(&error), &s.path, "error code");
            }
        }

        // this script has no args: the lock of each output is looked at, one turn after another
        let (theirs, their_type, index) =
            (unknown_bytes("their_hash", 32), unknown("their_type", 8), unknown("index", 64));
        let same = all(&[little_endian(&mine).eq(little_endian(&theirs)), self.hash_type.eq(&their_type)]);
        let (own, args) = (own(&number(0, 64)), unknown("their_length", 64));
        for first in [true, false] {
            let k = if first { number(0, 64) } else { index.clone() };
            let next = (&k + 1u64).simplify();
            // the lock of output k: none, an error, or a script with any args
            let lock = Answer::Script(Data::new(&theirs, &their_type, "theirs", &args));
            for (i, lock) in [Answer::Error(number(1, 64)), Answer::Error(code.clone()), lock].into_iter().enumerate() {
                ex = ex.answer_syscalls(node(own.clone(), Some(lock)));
                let mut s = if first { start() } else { self.later(&index) };
                s.path.extend([code.eq(0).not(), code.eq(1).not(), args.bvule(LONGEST)]);
                for s in ends(&mut ex, s) {
                    let locks: Vec<_> = s.notes.asked.iter().filter(|(r, _)| *r == LOAD_CELL_FIELD).collect();
                    if s.pc != PANIC {
                        locks.iter().for_each(|(_, i)| holds(&i.eq(&k), &s.path, "the lock of this very output"));
                    }
                    let taken = all(&[same.clone(), args.eq(0).not()]);
                    match (i, s.pc) {
                        (0, _) => {
                            answers(&s, true);
                            case("no more outputs: yes");
                        }
                        (1, PANIC) => case("load error: panic"),
                        (1, _) => panic!("goes on after an error"),
                        (_, PANIC) => {
                            holds(&k.eq(u64::MAX), &s.path, "index overflow");
                            case("index overflow: panic");
                        }
                        (_, RETURN) => {
                            answers(&s, false);
                            holds(&taken, &s.path, "this script with args");
                            case(format!("this script with args, read in {} parts: no", locks.len()));
                        }
                        _ => {
                            holds(&taken.not(), &s.path, "on to the next output");
                            self.at_head(&s, &next);
                            case(format!("next output, lock read in {} parts", locks.len()));
                        }
                    }
                }
            }
        }
        let text = format!(
            "{script}: has_empty_args says yes exactly when this script has no args and no lock of an output has its code hash \
            (all 32 bytes) and hash type with args, for any number of outputs and args of any length, or panics without memory"
        );
        Statement::new(format!("empty_args_{script}"), text).with(script, [&ex])
    }
}

/// cell_type_iter of iCKB Logic.
fn prove_token(code: &Code) -> Statement {
    let (logic, hashed) = (unknown_bytes("logic_hash", 32), unknown_bytes("hashed", 32));
    let xudt: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&XUDT_CODE_HASH[2 * i..2 * i + 2], 16).unwrap()).collect();
    let args = [&logic[..], &known_bytes(&OWNER_FLAGS)].concat();
    let token = [table(&known_bytes(&xudt), &number(DATA1 as u128, 8), &number(args.len() as u128, 64)), args].concat();
    assert_eq!(token.len(), LENGTH);
    let answer = hashed.clone();
    // its input is checked, its output is some 32 bytes: token_hash.rs proves which
    let blake2b_256 = move |ex: &mut Ex, mut s: State| {
        assert!(s.regs[A2].same(LENGTH) && !s.notes.hashed, "hashes one script");
        s.notes.hashed = true;
        let input = ex.cells(&s, &ex.place_in(&s, A1), LENGTH);
        let same: Vec<Bool> = input.iter().zip(&token).map(|(c, b)| c.term().eq(b)).collect();
        holds(&all(&same), &s.path, "hashes the script of the token");
        let to = ex.place_in(&s, A0);
        s.put_bytes(&to, &answer);
        vec![back(ex, s, &[])]
    };
    let mut ex = exec(code).replace(code.at.blake2b_256, blake2b_256);
    let (source, own) = (unknown("source", 64), Block::new("logic"));
    let mut s = enter(code.at.cell_type_iter, [out(0).into(), (&source).into(), own.at(0).into()]);
    s.put_bytes(&own.at(0), &logic);
    let s = the_end(&mut ex, s);
    is_back(&s);
    assert!(s.notes.hashed);
    let hash = |at: i64, bytes: &[Bv]| s.number(&out(at), 32).eq(little_endian(bytes));
    let iterator = [s.number(&out(0), 8).eq(&source), s.number(&out(8), 8).eq(0), hash(16, &logic), hash(48, &hashed)];
    holds(&all(&iterator), &s.path, "the iterator");
    let text = "iCKB Logic: the token is the script with the xUDT code hash, hash type data1 and as args the hash of iCKB Logic and \
        00000080: for every such hash, exactly its 89 bytes are hashed";
    Statement::new("cell_type_iter", text).with(code.script, [&ex])
}

pub fn prove(files: &Files, script: Script) -> Vec<Statement> {
    let code = Code::new(files, script);
    let mut statements = vec![prove_script_hash(&code)];
    let next_lock = code.at.has_empty_args + 0x154;
    statements.push(EmptyArgs { code: &code, next_lock, hash_type: unknown("hash_type", 8), arrival: None }.prove());
    if script == Script::IckbLogic {
        statements.push(prove_token(&code));
    }
    statements
}
