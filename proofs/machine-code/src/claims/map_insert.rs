//! The sorted maps, inserting: `entry` + `or_insert` for trees of any height, against what a sorted map is. The search
//! in map_search.rs ends in a leaf at a position, and this takes over there.
//!
//! A tree is read back from memory after each step in order: subtree, entry, subtree, entry... The steps:
//! - leaf: our key goes into the leaf at its position. A full leaf splits into a left one, one separator and a right
//!   one.
//! - up: the separator and the right half arrive at the parent and go in next to the left half. A full parent splits
//!   too.
//! - root: the split node had no parent, so a new root holds both halves.
//!
//! Each runs for every fill level and position, with keys, values and neighbours unknown. `between` states what lies
//! between two levels: every step ends in it, and the next needs nothing else, so by induction the statement covers
//! every height. allocator.rs proves that a new block is apart from every live one.
use crate::engine::nodes::*;
use crate::engine::*;
use std::collections::BTreeMap;

const OUT_OF_MEMORY: u64 = 0xffff_0020;

/// The blocks allocated so far, with their size, and whether the last request failed.
#[derive(Clone, Default)]
struct Heap {
    new: Vec<(Block, u64)>,
    full: bool,
}
type State = crate::engine::State<Heap>;

/// Where or_insert keeps things of its own.
struct Site {
    /// A separator arrives at a parent, or at the place of a new root.
    up: u64,
    root: u64,
    frame: i64,
}

fn site(script: Script) -> Site {
    match script {
        Script::IckbLogic => Site { up: 0x14566, root: 0x146b8, frame: 0xe0 },
        Script::LimitOrder => Site { up: 0x1301a, root: 0x13250, frame: 0xd90 },
        _ => Site { up: 0x12e2c, root: 0x12fdc, frame: 0x180 },
    }
}

/// What registers, words of the frame and blocks of the frame hold between two levels.
#[derive(Default)]
struct Between {
    registers: Vec<(usize, Value)>,
    words: Vec<(i64, Value)>,
    blocks: Vec<(i64, Vec<Cell>)>,
}

/// A split: the left half is in place, the right one is new and not yet linked, both of this height. `home` is the leaf
/// our key went to and the position there, which or_insert returns in the end.
struct Split<'a> {
    left: &'a Block,
    right: &'a Block,
    separator: &'a Entry,
    height: Value,
    home: (Value, Value),
    parent: Value,
}

struct Insert {
    code: Code,
    l: Layout,
    site: Site,
    ex: Exec<Heap>,
}

fn map() -> Block {
    Block::new("map")
}

/// The word its cells came from.
fn whole(cells: &[Cell], i: usize) -> Value {
    let Cell::Part(word, 0) = &cells[8 * i] else { panic!("a whole word") };
    word.clone()
}

fn words(s: &State, registers: &[usize]) -> Vec<Cell> {
    registers.iter().flat_map(|r| (0..8).map(|i| Cell::Part(s.regs[*r].clone(), i))).collect()
}

fn range(end: i64) -> std::collections::BTreeSet<i64> {
    (0..end).collect()
}

impl Insert {
    fn new(files: &Files, script: Script) -> Insert {
        let (code, l, site) = (Code::new(files, script), layout(script), site(script));
        // a new block with unknown content, or none, which stops the script
        let alloc = move |ex: &mut Exec<Heap>, s: State| {
            let size = s.regs[A2].known().expect("a known size");
            assert!(s.regs[A1].same(l.align) && [l.leaf, l.inner].contains(&size), "the layout of a node");
            let (mut some, mut none) = (s.clone(), s);
            let block = Block::new(format!("new{}", some.notes.new.len()));
            some.notes.new.push((block.clone(), size));
            none.notes.full = true;
            vec![back(ex, some, &[block.at(0).into()]), back(ex, none, &[0.into()])]
        };
        let out_of_memory = |_: &mut Exec<Heap>, mut s: State| {
            assert!(s.notes.full);
            s.pc = OUT_OF_MEMORY;
            vec![s]
        };
        let ex = code.exec_with_c().replace(code.at.alloc, alloc).replace(code.at.out_of_memory, out_of_memory);
        let mut ex = ex.replace(code.at.slice_end_fail, panics).stop_at([site.up, site.root, OUT_OF_MEMORY]);
        ex.max_steps = 100_000;
        Insert { code, l, site, ex }
    }

    fn frame(&self, offset: i64) -> Place {
        Block::stack().at(offset - self.site.frame)
    }

    fn between(&self, up: bool, split: Split) -> Between {
        let Split { left, right, separator: Entry { key, value }, height, home: (leaf, i), parent } = split;
        let (left, right) = (Value::from(left.at(0)), Value::from(right.at(0)));
        let (k, v, h) = (|i| whole(key, i), |i| whole(value, i), || height.clone());
        let map = Value::from(map().at(0));
        match self.l.script {
            Script::IckbLogic => Between {
                registers: if up {
                    let key_and_value = [(S0, k(0)), (A3, v(0)), (S8, v(1)), (A4, v(2)), (A5, v(3))];
                    let rest = [(A0, parent), (S4, left), (S1, right.clone()), (A6, right), (S10, h()), (S3, h())];
                    key_and_value.into_iter().chain(rest).collect()
                } else {
                    vec![(S1, right), (S11, k(0)), (S6, v(0)), (S5, v(1)), (S7, v(2)), (S2, v(3)), (S3, h())]
                },
                words: vec![(0, i), (8, map), (0x10, leaf)],
                blocks: vec![],
            },
            Script::OwnedOwner => {
                let tag = Value::of(wide(&key[8].term(), 64));
                Between {
                    registers: if up {
                        let key_and_value = [(S10, k(0)), (S11, tag), (S1, v(0)), (S7, v(1))];
                        let rest = [(A0, parent), (S8, left), (S2, right), (S3, h()), (S9, h()), (S4, 0x30.into())];
                        key_and_value.into_iter().chain(rest).collect()
                    } else {
                        vec![(S6, right), (S10, k(0)), (S11, tag), (S5, v(0)), (A1, v(1)), (S9, h())]
                    },
                    words: vec![(0, leaf), (8, map), (0x10, i)],
                    blocks: vec![(0xa2, key[9..48].to_vec())],
                }
            }
            _ => Between {
                registers: if up {
                    let nodes = [(A0, parent), (S7, left), (S4, right), (S10, v(0)), (S11, h()), (S8, h())];
                    nodes.into_iter().chain([(S5, 0x1ce0.into()), (S3, self.frame(0xac0).into())]).collect()
                } else {
                    vec![(S2, right), (S10, v(0)), (S8, h())]
                },
                words: [(0x10, leaf), (0x18, map), (0x20, i)]
                    .into_iter()
                    .chain(if up { vec![(0x28, 0x1cf0.into()), (0x30, 0x1cea.into())] } else { vec![] })
                    .collect(),
                blocks: vec![(0x7c8, key.clone()), (0x560, value[8..].to_vec())],
            },
        }
    }

    /// The separator, read back from where `between` has it.
    fn separator(&self, s: &State) -> Entry {
        let up = s.pc == self.site.up;
        match self.l.script {
            Script::IckbLogic if up => Entry { key: words(s, &[S0]), value: words(s, &[A3, S8, A4, A5]) },
            Script::IckbLogic => Entry { key: words(s, &[S11]), value: words(s, &[S6, S5, S7, S2]) },
            Script::OwnedOwner => {
                let mut key = words(s, &[S10]);
                key.push(Cell::Term(s.regs[S11].term().extract(7, 0).simplify()));
                key.extend(s.cells(&self.frame(0xa2), 39));
                Entry { key, value: words(s, if up { &[S1, S7] } else { &[S5, A1] }) }
            }
            _ => {
                let rest = s.cells(&self.frame(0x560), 0x268);
                Entry {
                    key: s.cells(&self.frame(0x7c8), 48),
                    value: words(s, &[S10]).into_iter().chain(rest).collect(),
                }
            }
        }
    }

    /// Where the frame keeps what the caller wants back.
    fn saved_words(&self) -> Vec<(Place, Value)> {
        let registers = (0..).zip(S).map(|(i, r)| (self.frame(self.site.frame - 16 - 8 * i), saved(r)));
        registers.chain([(self.frame(self.site.frame - 8), RETURN.into())]).collect()
    }

    /// Any state between two levels.
    fn level(&self, pc: u64, split: Split, facts: &[Bool]) -> State {
        let mut s = State::new(pc);
        s.path = [facts, &[split.height.term().bvult(1u64 << 32)]].concat();
        let between = self.between(pc == self.site.up, split);
        s.regs[SP] = self.frame(0).into();
        self.saved_words().into_iter().for_each(|(p, v)| s.store(&p, v, 8));
        between.registers.into_iter().for_each(|(r, v)| s.regs[r] = v);
        between.words.into_iter().for_each(|(o, v)| s.store(&self.frame(o), v, 8));
        between.blocks.into_iter().for_each(|(o, cells)| s.put(&self.frame(o), cells));
        s
    }

    /// s is between two levels. Returns the separator and the right half.
    fn arrives(&self, s: &State, left: &Block, height: Value, home: (Value, Value)) -> (Entry, Block) {
        let (separator, right) = (self.separator(s), s.notes.new.last().unwrap().0.clone());
        let parent = s.word(&left.at(self.l.parent));
        assert_eq!(
            s.pc,
            if parent.same(0) { self.site.root } else { self.site.up },
            "the parent decides what comes next"
        );
        let split = Split { left, right: &right, separator: &separator, height, home, parent };
        let between = self.between(s.pc == self.site.up, split);
        for (r, v) in between.registers {
            assert!(s.regs[r].same(&v), "x{r} between levels: {:?} for {v:?}", s.regs[r]);
        }
        assert!(between.words.iter().all(|(o, v)| s.word(&self.frame(*o)).same(v)), "words between levels");
        assert!(
            between.blocks.iter().all(|(o, b)| same_cells(&s.cells(&self.frame(*o), b.len()), b)),
            "blocks between levels"
        );
        assert!(
            s.regs[SP].same(self.frame(0)) && self.saved_words().iter().all(|(p, v)| s.word(p).same(v)),
            "saved registers"
        );
        (self.l.used(&separator), right)
    }

    /// The one end that didn't run out of memory. There must be no panic.
    fn outcome(&mut self, s: State) -> State {
        let mut ends = self.ex.run(s);
        ends.retain(|s| s.pc != OUT_OF_MEMORY);
        assert!(ends.len() == 1 && ends[0].pc != PANIC, "one outcome");
        ends.pop().unwrap()
    }

    /// or_insert for an entry that isn't there, at position i of a leaf with n keys. None: the map is empty.
    fn insert(&self, at: Option<(usize, usize)>, parent: &Value) -> (State, Block, Entry) {
        let (mut facts, arg, default, leaf, map) =
            (vec![], Block::new("entry"), Block::new("default"), Block::new("leaf"), map());
        let mut ours = self.l.unknown_entry("ours", &mut facts);
        let mut s: State = enter(self.code.at.map_or_insert, [arg.at(0).into()]);
        s.store(&map.at(16), length(), 8);
        if self.l.script == Script::LimitOrder {
            s.regs[A1] = default.at(0).into();
            s.put(&default.at(0), ours.value.iter().cloned());
        } else {
            ours.value = vec![Cell::Byte(0); self.l.value_size()];
        }
        // the entry: map and key, then leaf, height 0, position
        let position = if self.l.script == Script::IckbLogic {
            s.store(&arg.at(0), map.at(0), 8);
            s.put(&arg.at(8), ours.key.iter().cloned());
            0x10
        } else {
            s.put(&arg.at(0), ours.key.iter().cloned());
            s.store(&arg.at(0x30), map.at(0), 8);
            0x38
        };
        if let Some((n, i)) = at {
            let entries: Vec<Entry> = (0..n).map(|k| self.l.unknown_entry(&format!("key{k}"), &mut facts)).collect();
            self.l.write(&mut s, &leaf, &entries, &[]);
            s.store(&leaf.at(self.l.parent), parent, 8);
            let above = !parent.same(0);
            s.store(&map.at(0), if above { Block::new("root").at(0) } else { leaf.at(0) }, 8);
            s.store(&map.at(8), if above { unknown("map_height", 64).into() } else { Value::from(0) }, 8);
            s.store_words(&arg.at(position), [leaf.at(0).into(), Value::from(0), i.into()]);
        } else {
            s.store(&map.at(0), 0, 8);
            s.store(&arg.at(position), 0, 8);
        }
        s.path = facts;
        (s, leaf, self.l.used(&ours))
    }

    fn first_key(&mut self) {
        let (mut s, _, ours) = self.insert(None, &0.into());
        s.path.push(length().eq(0));
        let e = self.outcome(s.clone());
        let [(root, size)] = &e.notes.new[..] else { panic!("one new block") };
        assert!(*size == self.l.leaf && same_items(&self.l.read(&e, root, false), &[Item::Entry(ours)]));
        assert!(
            e.word(&root.at(self.l.parent)).same(0)
                && e.word(&map().at(0)).same(root.at(0))
                && e.word(&map().at(8)).same(0)
        );
        assert!(e.regs[A0].same(self.l.value_at(root, 0)), "returned place");
        counted(&e);
        only_changes(&s, &e, &[(map(), range(24))].into(), &e.notes.new);
        case("first key");
    }

    /// Into a leaf with n keys at position i.
    fn leaf(&mut self, n: usize, i: usize, parent: &Value) {
        let (s, leaf, ours) = self.insert(Some((n, i)), parent);
        let mut want = self.l.read(&s, &leaf, false);
        want.insert(i, Item::Entry(ours));
        let e = self.outcome(s.clone());
        let mut got = self.l.read(&e, &leaf, false);
        let mut allowed = BTreeMap::from([(leaf.clone(), self.l.body(self.l.leaf))]);
        if n < FULL {
            assert!(same_items(&got, &want) && e.notes.new.is_empty(), "leaf {n} {i}");
            assert!(e.regs[A0].same(self.l.value_at(&leaf, i)), "returned place");
            counted(&e);
            allowed.insert(map(), (16..24).collect());
            only_changes(&s, &e, &allowed, &[]);
            case("into a leaf");
            return;
        }
        let [(right, size)] = &e.notes.new[..] else { panic!("one new block") };
        assert_eq!(*size, self.l.leaf);
        let others = self.l.read(&e, right, false);
        assert!(got.len() >= 5 && others.len() >= 5, "halves");
        let (left, last) = (got.len(), want.len());
        // our key is in a leaf, not the separator
        let home = if i < left { (leaf.at(0), i) } else { (right.at(0), i.checked_sub(left + 1).expect("in a leaf")) };
        let (separator, half) = self.arrives(&e, &leaf, 0.into(), (home.0.into(), home.1.into()));
        got.push(Item::Entry(separator));
        got.extend(others);
        assert!(half == *right && got.len() == last && same_items(&got, &want), "leaf split {i}");
        only_changes(&s, &e, &allowed, &e.notes.new);
        case("leaf split");
    }

    /// A separator and a right half arrive at a parent with n keys, behind its child i.
    fn parent(&mut self, n: usize, i: usize, parent: &Value) {
        let mut facts = vec![];
        let (up, right, separator) =
            (Block::new("up"), Block::new("right"), self.l.unknown_entry("separator", &mut facts));
        let children: Vec<Block> =
            (0..=n).map(|k| Block::new(if k == i { "left".into() } else { format!("child{k}") })).collect();
        let entries: Vec<Entry> = (0..n).map(|k| self.l.unknown_entry(&format!("key{k}"), &mut facts)).collect();
        let split = Split {
            left: &children[i],
            right: &right,
            separator: &separator,
            height: height(),
            home: home(),
            parent: up.at(0).into(),
        };
        let mut s = self.level(self.site.up, split, &facts);
        self.l.write(&mut s, &up, &entries, &children);
        s.store(&up.at(self.l.parent), parent, 8);
        let above = !parent.same(0);
        let root = if above { Block::new("root") } else { up.clone() };
        let map_height = if above { unknown("map_height", 64) } else { height().term() + 1u64 };
        s.store_words(&map().at(0), [Value::from(root.at(0)), map_height.into(), length().into()]);
        let mut want = self.l.read(&s, &up, true);
        want.splice(2 * i + 1..2 * i + 1, [Item::Entry(self.l.used(&separator)), Item::Tree(right.clone())]);

        let e = self.outcome(s.clone());
        let mut allowed: BTreeMap<_, _> = children.into_iter().chain([right]).map(|c| (c, self.l.link())).collect();
        allowed.insert(up.clone(), self.l.body(self.l.inner));
        let mut got = self.l.read(&e, &up, true);
        if n < FULL {
            assert!(same_items(&got, &want) && e.notes.new.is_empty(), "parent {n} {i}");
            self.returns_home(&e);
            allowed.insert(map(), (16..24).collect());
            only_changes(&s, &e, &allowed, &[]);
            case("into a parent");
            return;
        }
        let [(new, size)] = &e.notes.new[..] else { panic!("one new block") };
        assert_eq!(*size, self.l.inner);
        let others = self.l.read(&e, new, true);
        assert!(got.len() >= 11 && others.len() >= 11, "halves of 5 entries and 6 children");
        let (separator, half) = self.arrives(&e, &up, (height().term() + 1u64).into(), home());
        got.push(Item::Entry(separator));
        got.extend(others);
        assert!(half == *new && same_items(&got, &want), "parent split {i}");
        only_changes(&s, &e, &allowed, &e.notes.new);
        case("parent split");
    }

    fn new_root(&mut self) {
        let mut facts = vec![];
        let (left, right, separator) =
            (Block::new("left"), Block::new("right"), self.l.unknown_entry("separator", &mut facts));
        let split = Split {
            left: &left,
            right: &right,
            separator: &separator,
            height: height(),
            home: home(),
            parent: 0.into(),
        };
        let mut s = self.level(self.site.root, split, &facts);
        s.store(&left.at(self.l.parent), 0, 8);
        s.store_words(&map().at(0), [left.at(0).into(), height(), length().into()]);
        let e = self.outcome(s.clone());
        let [(root, size)] = &e.notes.new[..] else { panic!("one new block") };
        let want = [Item::Tree(left.clone()), Item::Entry(self.l.used(&separator)), Item::Tree(right.clone())];
        assert!(*size == self.l.inner && same_items(&self.l.read(&e, root, true), &want));
        assert!(e.word(&root.at(self.l.parent)).same(0) && e.word(&map().at(0)).same(root.at(0)));
        holds(&e.word(&map().at(8)).eq(height().term() + 1u64), &e.path, "one level higher");
        self.returns_home(&e);
        let allowed = [(map(), range(24)), (left, self.l.link()), (right, self.l.link())];
        only_changes(&s, &e, &allowed.into(), &e.notes.new);
        case("new root");
    }

    fn there_already(&mut self, i: usize) {
        let (mut s, ..) = self.insert(None, &0.into());
        let (arg, there) = (Block::new("entry"), Block::new("there"));
        if self.l.script == Script::IckbLogic {
            s.store_words(&arg.at(0), [Value::from(0), there.at(0).into()]);
            s.store(&arg.at(0x18), i, 8);
        } else {
            s.store(&arg.at(8), 2, 1);
            s.store(&arg.at(0x10), there.at(0), 8);
            s.store(&arg.at(0x20), i, 8);
        }
        let e = self.outcome(s.clone());
        returned(&e);
        assert!(e.regs[A0].same(self.l.value_at(&there, i)));
        only_changes(&s, &e, &BTreeMap::new(), &[]);
        case("there already");
    }

    fn returns_home(&self, e: &State) {
        let (Value::At(leaf), Value::Term(i)) = home() else { unreachable!() };
        holds(&e.regs[A0].eq(self.l.value_address(&leaf.block, &i)), &e.path, "returned place");
        counted(e);
    }
}

fn length() -> Bv {
    unknown("map_length", 64)
}

fn height() -> Value {
    unknown("height", 64).into()
}

/// The leaf and the position our key went to, carried along on the way up.
fn home() -> (Value, Value) {
    (Block::new("home").at(0).into(), unknown("at", 64).into())
}

fn counted(s: &State) {
    returned(s);
    holds(&s.word(&map().at(16)).eq(length() + 1u64), &s.path, "one more entry");
}

pub fn prove(files: &Files, script: Script) -> Vec<Statement> {
    let mut insert = Insert::new(files, script);
    insert.first_key();
    for (n, i) in (0..=FULL).flat_map(|n| (0..=n).map(move |i| (n, i))) {
        for parent in [Value::from(0), Block::new("above").at(0).into()] {
            insert.leaf(n, i, &parent);
            insert.parent(n, i, &parent);
        }
    }
    insert.new_root();
    (0..FULL).for_each(|i| insert.there_already(i));
    let text = format!(
        "{script}: entry + or_insert on a tree of any height keeps every entry and their order, adds ours with the default where \
        the search ended, links every child to its parent, counts it and returns the place of its value; an entry that is \
        there comes back untouched"
    );
    vec![Statement::new(format!("map_insert_{script}"), text).with(script, [&insert.ex])]
}
