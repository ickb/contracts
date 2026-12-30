//! The main functions of the three scripts, run from one loop head to the next, so for any number of cells.
//!
//! At a loop head everything is unknown but what the code relies on there. Each run that comes back to a head has to
//! show the same again, which makes one turn stand for all.
//!
//! The calls main makes stand for what other files prove: has_empty_args and load_script_hash in identity.rs, the maps
//! in map_search.rs, map_insert.rs and map_iterate.rs. Of a map this is used: entry and or_insert give the place of the
//! value of the key, the default when the key is new, and the iteration yields every value once.
use super::*;

/// What a call of main did.
#[derive(Clone)]
pub enum Event {
    HasEmptyArgs(Result<Bv, SysError>),
    LoadScriptHash(Result<(), SysError>),
    /// entry: where it put its result, and the key.
    Entry(Place, Key),
    OrInsert,
}

/// The kind of the error, 0 to 4.
pub type SysError = Bv;

#[derive(Clone)]
pub enum Key {
    Number(Bv),
    MetaPoint { index: Bv, tag: Bv, hash: Bv },
}

/// What a proof notes along a path. `E` is an event only one script has.
#[derive(Clone)]
pub struct Notes<E> {
    pub events: Vec<Event>,
    pub own: Vec<E>,
    /// Whether the iteration of the map gave an entry when it was last asked.
    pub yields: Option<bool>,
}

impl<E> Default for Notes<E> {
    fn default() -> Self {
        Notes { events: vec![], own: vec![], yields: None }
    }
}

impl<E: Clone> State<Notes<E>> {
    /// The key of the only value this turn looked up.
    pub fn key(&self) -> &Key {
        let mut keys =
            self.notes.events.iter().filter_map(|e| if let Event::Entry(_, key) = e { Some(key) } else { None });
        let key = keys.next().expect("a look-up");
        assert!(keys.next().is_none(), "one look-up");
        key
    }

    pub fn args_are_empty(&self) {
        let Some(Event::HasEmptyArgs(Ok(empty))) = self.notes.events.first() else { panic!("asks for its args first") };
        holds(&empty.eq(1), &self.path, "args are empty");
    }
}

/// The value in the map that main works on.
pub fn value() -> Block {
    Block::new("value")
}

pub fn script_hash_bytes() -> Vec<Bv> {
    (0..32).map(|i| unknown(format!("script_hash{i}"), 8)).collect()
}

pub fn script_hash() -> Bv {
    little_endian(&script_hash_bytes())
}

pub fn scramble<N: Clone + Default + 'static>(ex: &mut Exec<N>, s: &mut State<N>, p: &Place, n: usize) {
    let anything: Vec<Bv> = (0..n).map(|_| ex.fresh("any", 8)).collect();
    s.put_bytes(p, &anything);
}

/// A call that fails writes its error at p: the kind and a code.
pub fn sys_error<N: Clone + Default + 'static>(ex: &mut Exec<N>, s: &mut State<N>, p: &Place) -> SysError {
    let kind = ex.fresh("kind", 64);
    s.path.push(kind.bvule(4));
    s.store(p, &kind, 8);
    s.store(&p.plus(8), ex.fresh("syscode", 64), 8);
    kind
}

/// Error::from(SysError). The last kind, a code the source doesn't know, panics instead.
pub fn exit_code(kind: &SysError) -> Bv {
    let code = |c: u128| number(c, 64);
    kind.eq(0).ite(&code(1), &kind.eq(1).ite(&code(2), &kind.eq(2).ite(&code(3), &code(4))))
}

fn has_empty_args<E: Clone + 'static>(ex: &mut Exec<Notes<E>>, mut s: State<Notes<E>>) -> Vec<State<Notes<E>>> {
    let (p, mut bad, empty) = (ex.place_in(&s, A0), s.clone(), ex.fresh("empty", 8));
    s.store(&p, 5, 8);
    s.put_bytes(&p.plus(8), std::slice::from_ref(&empty));
    s.path.push(empty.bvule(1));
    s.notes.events.push(Event::HasEmptyArgs(Ok(empty)));
    let kind = sys_error(ex, &mut bad, &p);
    bad.notes.events.push(Event::HasEmptyArgs(Err(kind)));
    vec![back(ex, s, &[]), back(ex, bad, &[])]
}

fn load_script_hash<E: Clone + 'static>(ex: &mut Exec<Notes<E>>, mut s: State<Notes<E>>) -> Vec<State<Notes<E>>> {
    let (p, mut bad) = (ex.place_in(&s, A0), s.clone());
    s.store(&p, 0, 1);
    s.put_bytes(&p.plus(1), &script_hash_bytes());
    s.notes.events.push(Event::LoadScriptHash(Ok(())));
    bad.store(&p, 1, 1);
    let kind = sys_error(ex, &mut bad, &p.plus(8));
    bad.notes.events.push(Event::LoadScriptHash(Err(kind)));
    vec![back(ex, s, &[]), back(ex, bad, &[])]
}

/// How a script uses its map.
pub struct Map {
    /// Where main keeps it in its frame.
    pub at: i64,
    /// The size of what entry gives back.
    pub entry: usize,
    /// The key is a MetaPoint behind a pointer, not a number.
    pub metapoint: bool,
    /// Where main keeps the default of a new value, if it isn't 0.
    pub default: Option<i64>,
    /// From a leaf and an index, the addresses main computes and what lies there.
    pub places: fn(&Bv, &Bv) -> Vec<(Value, Place)>,
}

/// The main function of a script: the size of its frame, and where it keeps the hash of the script there.
pub struct Main {
    pub code: Code,
    pub frame: i64,
    pub hash_at: i64,
    pub map: Map,
}

impl Main {
    /// A place in the frame.
    pub fn sp(&self, offset: i64) -> Place {
        Block::stack().at(offset - self.frame)
    }

    /// An executor in which the calls all three scripts make stand for what is proven of them.
    pub fn exec<E: Clone + 'static>(&self, ex: Exec<Notes<E>>) -> Exec<Notes<E>> {
        let at = self.code.at;
        let (map, entry_size, metapoint, places) =
            (self.sp(self.map.at), self.map.entry, self.map.metapoint, self.map.places);
        let default = self.map.default.map(|o| self.sp(o));
        let entry = move |ex: &mut Exec<_>, mut s: State<Notes<E>>| {
            let to = ex.place_in(&s, A0);
            assert!(s.regs[A1].same(&map), "its only map");
            let key = if metapoint {
                let k = ex.place_in(&s, A2);
                Key::MetaPoint { index: s.number(&k, 8), tag: s.number(&k.plus(8), 1), hash: s.number(&k.plus(9), 32) }
            } else {
                Key::Number(s.regs[A2].term())
            };
            s.notes.events.push(Event::Entry(to.clone(), key));
            scramble(ex, &mut s, &to, entry_size);
            vec![back(ex, s, &[])]
        };
        let or_insert = move |ex: &mut Exec<_>, mut s: State<Notes<E>>| {
            let p = ex.place_in(&s, A0);
            assert!(matches!(s.notes.events.last(), Some(Event::Entry(at, _)) if *at == p), "the entry it just got");
            assert!(default.as_ref().is_none_or(|d| s.regs[A1].same(d)), "the default");
            s.notes.events.push(Event::OrInsert);
            scramble(ex, &mut s, &p, entry_size);
            vec![back(ex, s, &[value().at(0).into()])]
        };
        // a leaf and an index, or 0 at the end
        let dying_next = move |ex: &mut Exec<_>, mut s: State<Notes<E>>| {
            let (p, mut end) = (ex.place_in(&s, A0), s.clone());
            end.store(&p, 0, 8);
            end.notes.yields = Some(false);
            let (leaf, i) = (ex.fresh("leaf", 64), ex.fresh("i", 64));
            s.path.extend([leaf.eq(0).not(), i.bvult(11)]);
            s.store(&p, &leaf, 8);
            s.store(&p.plus(16), &i, 8);
            s.notes.yields = Some(true);
            ex.places.extend(places(&leaf, &i).into_iter().map(|(address, p)| (address.term(), p)));
            vec![back(ex, end, &[]), back(ex, s, &[])]
        };
        ex.replace(at.map_entry, entry)
            .replace(at.map_or_insert, or_insert)
            .replace(at.map_dying_next, dying_next)
            .replace(at.map_drop, |ex, s| vec![back(ex, s, &[])])
            .replace(at.has_empty_args, has_empty_args)
            .replace(at.load_script_hash, load_script_hash)
    }

    /// Any state at a loop head: these registers, the hash of the script, what main saved at its entry, all else
    /// unknown.
    pub fn turn<N: Clone + Default>(&self, pc: u64, known: &[(usize, Value)]) -> State<N> {
        let mut s = State::new(pc);
        s.regs[SP] = self.sp(0).into();
        for (r, v) in known {
            s.regs[*r] = v.clone();
        }
        s.store(&self.sp(self.frame - 8), RETURN, 8);
        for (i, r) in (0..).zip(S) {
            s.store(&self.sp(self.frame - 16 - 8 * i), saved(r), 8);
        }
        s.put_bytes(&self.sp(self.hash_at), &script_hash_bytes());
        s
    }

    pub fn keeps_hash<N: Clone + Default>(&self, s: &State<N>) {
        holds(&s.number(&self.sp(self.hash_at), 32).eq(script_hash()), &s.path, "script hash kept");
    }

    pub fn map_is_empty<N: Clone + Default>(&self, s: &State<N>) -> bool {
        [0, 16].iter().all(|o| s.word(&self.sp(self.map.at + o)).same(0))
    }

    pub fn exits<N: Clone + Default>(&self, s: &State<N>, code: impl Into<Value>, what: &str) {
        returned(s);
        holds(&s.regs[A0].eq(code), &s.path, what);
    }

    /// main ended before the first cell: with args it exits 5, on an error with the code of the error.
    pub fn refused<E: Clone>(&self, s: &State<Notes<E>>) {
        match s.notes.events.last() {
            Some(Event::HasEmptyArgs(Ok(empty))) => {
                self.exits(s, 5, "args");
                holds(&empty.eq(0), &s.path, "args not empty");
                case("args: 5");
            }
            Some(Event::HasEmptyArgs(Err(kind)) | Event::LoadScriptHash(Err(kind))) => self.failed(s, kind),
            _ => panic!("ends without a reason"),
        }
    }

    /// A call failed: main exits with the code of the error, or panics on one the source doesn't know.
    pub fn failed<E: Clone>(&self, s: &State<Notes<E>>, kind: &SysError) {
        if s.pc == PANIC {
            holds(&kind.eq(4), &s.path, "a code the source doesn't know");
            case("unknown code: panic");
        } else {
            self.exits(s, exit_code(kind), "error code");
            case("load error");
        }
    }

    /// The iterator main builds at this offset covers the whole map {root, height, count}.
    pub fn walks_whole_map<N: Clone + Default>(&self, s: &State<N>, iter_at: i64) {
        let word = |o: i64| s.word(&self.sp(o)).term();
        let [root, height, count] = [0, 8, 16].map(|o| word(self.map.at + o));
        let (zero, some) = (number(0, 64), yes_or_no(&root.eq(0).not()));
        let side = [some, zero.clone(), root.clone(), height];
        let want = [&side[..], &side[..], &[root.eq(0).ite(&zero, &count)]].concat();
        let same: Vec<Bool> = (0..).zip(&want).map(|(i, v)| word(iter_at + 8 * i).eq(v)).collect();
        holds(&all(&same), &s.path, "the whole map is walked");
    }
}

/// One cell in the loop of Limit Order or Owned Owner, next to the source. What both do alike is here: `role` is
/// QueryIter of the source, `metapoint` is extract_metapoint.
pub struct Visit<'a> {
    pub main: &'a Main,
    pub s: State<Notes<()>>,
    pub calls: Requests,
    pub index: Bv,
    /// 1: an input, 2: an output.
    pub side: u64,
    /// The exit code for a script used as lock and type of the same cell.
    pub misuse: u64,
}

/// Is this script the lock of the cell, is it its type?
#[derive(Clone, Copy, PartialEq)]
pub struct Role {
    pub lock: bool,
    pub type_: bool,
}

/// The way an owner or an order names another cell: an output by its index alone, an input by its out point.
pub struct MetaPoint {
    pub index: Bv,
    pub tag: u64,
    pub hash: Option<Bv>,
}

impl Visit<'_> {
    pub fn is(&self, condition: Bool) -> Result<bool, Stop> {
        decide(&self.s.path, &condition)
    }

    pub fn done<T>(&self, what: &str) -> Result<T, Stop> {
        self.calls.over();
        case(what);
        Err(Stop::Done)
    }

    pub fn exits<T>(&self, code: u64, what: &str) -> Result<T, Stop> {
        self.main.exits(&self.s, code, what);
        self.done(&format!("{what}: {code}"))
    }

    pub fn panics<T>(&self, what: &str) -> Result<T, Stop> {
        assert_eq!(self.s.pc, PANIC, "{what}: panics");
        self.done(&format!("{what}: panic"))
    }

    /// `?` on the error of a syscall: these codes are the exit code, any other panics.
    pub fn failed<T>(&self, c: &Syscall, what: &str, codes: &[u64]) -> Result<T, Stop> {
        for code in codes {
            if self.is(c.code.eq(*code))? {
                return self.exits(*code, what);
            }
        }
        self.panics(what)
    }

    /// None behind the last cell.
    pub fn role(&mut self) -> Result<Option<Role>, Stop> {
        let lock = self.calls.load_field(LOAD_CELL_FIELD, LOCK_HASH, 32);
        if !self.is(lock.code.eq(0))? {
            return if self.is(lock.code.eq(1))? { Ok(None) } else { self.failed(&lock, "lock hash", &[]) };
        }
        let type_ = self.calls.load_field(LOAD_CELL_FIELD, TYPE_HASH, 32);
        let typed = self.is(type_.code.eq(0))?;
        if !typed && !self.is(type_.code.eq(2))? {
            return if self.is(type_.code.eq(1))? { Ok(None) } else { self.failed(&type_, "type hash", &[]) };
        }
        if self.is(self.index.eq(u64::MAX))? {
            return self.panics("index overflow");
        }
        let me = |c: &Syscall| little_endian(&c.data).eq(script_hash());
        let role = Role { lock: self.is(me(&lock))?, type_: typed && self.is(me(&type_))? };
        if role.lock && role.type_ {
            return self.exits(self.misuse, "both lock and type");
        }
        Ok(Some(role))
    }

    pub fn metapoint(&mut self) -> Result<MetaPoint, Stop> {
        if self.side == 2 {
            return Ok(MetaPoint { index: wide(&self.index.extract(31, 0), 64), tag: 0, hash: None });
        }
        let c = self.calls.load_field(LOAD_INPUT_FIELD, OUT_POINT, 36);
        if !self.is(c.code.eq(0))? {
            return self.failed(&c, "out point", &[1, 2]);
        }
        if self.is(c.size.bvugt(36))? {
            return self.exits(3, "out point too long");
        }
        if !self.is(c.size.eq(36))? {
            return self.exits(4, "out point too short");
        }
        let (hash, index) = c.data.split_at(32);
        Ok(MetaPoint { index: wide(&little_endian(index), 64), tag: 1, hash: Some(little_endian(hash)) })
    }

    /// The one value looked up is the one under this key.
    pub fn counted_under(&self, key: &MetaPoint) {
        let Key::MetaPoint { index, tag, hash } = self.s.key() else { panic!("a MetaPoint") };
        let mut same = vec![index.eq(&key.index), tag.eq(key.tag)];
        same.extend(key.hash.as_ref().map(|h| hash.eq(h)));
        holds(&all(&same), &self.s.path, "key");
    }

    /// The code didn't touch the map.
    pub fn leaves_map(&self) -> bool {
        self.s.notes.events.is_empty() && self.s.written(&value()).is_empty()
    }

    pub fn value(&self, offset: i64) -> Bv {
        self.s.number(&value().at(offset), 8)
    }
}

/// Follows the source for one cell, on every case of every end of the machine code.
pub fn each_cell(
    main: &Main,
    ends: &[State<Notes<()>>],
    index: &Bv,
    side: u64,
    misuse: u64,
    mut source: impl FnMut(&mut Visit) -> Result<Never, Stop>,
) {
    for s in ends {
        by_source(s, &[], |s| {
            let calls = Requests::new(&s, index, side);
            let Err(stop) = source(&mut Visit { main, s, calls, index: index.clone(), side, misuse });
            Err(stop)
        });
    }
}

/// The source always ends in one of its outcomes, which is a `Stop`.
pub enum Never {}
