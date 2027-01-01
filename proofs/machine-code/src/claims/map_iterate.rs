//! The sorted maps, taking everything out again: the by-value iteration and `drop`, for trees of any height.
//!
//! One call, from an arbitrary cursor, does this. Let N0 be the leaf the cursor is in, N1 its parent, and so on up; i0
//! the position of the cursor in N0, i1 the place of N0 among the children of N1, and so on. With j the first level
//! where ij < len(Nj), the call returns entry ij of Nj, frees N0 to Nj-1, each once with its own size, and moves the
//! cursor just behind that entry: to position i0 + 1 of N0 if j = 0, else to the start of the leftmost leaf of child ij
//! + 1 of Nj. The first call starts at the leftmost leaf. Once the count is used up the calls return "end": the first
//! of them frees the nodes left, from the leaf of the cursor up to the root, and later ones free nothing.
//!
//! That is the walk in order: behind child c of a node comes its entry c, then child c + 1, and behind the last child
//! comes whatever follows the node itself. `walk` replays the rule on every small tree as a check of this reading.
//! map_insert.rs proves that the count is the number of entries.
use crate::engine::nodes::*;
use crate::engine::*;
use std::collections::BTreeMap;

/// The blocks freed on this path, in order, with the size given. `calls` counts the turns of `drop`.
#[derive(Clone, Default)]
struct Notes {
    freed: Vec<(Block, Value)>,
    calls: usize,
    ended: bool,
}
type State = crate::engine::State<Notes>;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Head {
    /// Down to the leftmost leaf, before the first entry.
    First,
    /// Up while a node is used up.
    Ascend,
    /// The entry to return is found.
    Found,
    /// Down to the leftmost leaf behind an inner entry.
    Descend,
    /// The end without any entry: down to a leaf.
    EndFirst,
    /// Up to the root, freeing.
    Free,
}

/// A loop head: its address, the registers that change from turn to turn, and those that stay.
struct Site {
    at: u64,
    changing: Vec<usize>,
    fixed: Vec<usize>,
}

fn sites(script: Script) -> BTreeMap<Head, Site> {
    let big = script == Script::LimitOrder; // its large offsets sit in registers over a loop
    let site = |head, at: [u64; 3], changing: &[usize], fixed: &[usize], more: &[usize]| {
        let fixed = [fixed, if big { more } else { &[] }].concat();
        (head, Site { at: at[script as usize], changing: changing.to_vec(), fixed })
    };
    let left = if big { A2 } else { A1 }; // levels still to go down
    [
        site(Head::First, [0x141d6, 0x12ab8, 0x12a08], &[A1, A0], &[S2, S3], &[A2]),
        site(Head::Ascend, [0x14228, 0x12b20, 0x12a5a], &[A1, S1], &[S2, S3, S4], &[S6, S7, S8, S9]),
        site(Head::Found, [0x14254, 0x12b4e, 0x12a86], &[S0, S1, S5], &[S2, S3], &[]),
        site(Head::Descend, [0x14268, 0x12b68, 0x12a9a], &[A0, left, S0, S1, S5], &[S2, S3], &[A1]),
        site(Head::EndFirst, [0x14290, 0x12b96, 0x12ac2], &[S1, A0], &[S2], &[A1]),
        site(Head::Free, [0x142aa, 0x12bc0, 0x12adc], &[A0, A1, S0], &[S2, S3], &[S4, S5, S6]),
    ]
    .into()
}

fn iter() -> Block {
    Block::new("iter")
}

fn out() -> Place {
    Block::new("out").at(0)
}

/// Whether the iterator has a cursor, and how many entries it still has to give.
const FLAG: i64 = 0;
const COUNT: i64 = 64;

struct Iterate {
    code: Code,
    l: Layout,
    ex: Exec<Notes>,
    sites: BTreeMap<Head, Site>,
    /// The first state that came to a head: what stays, and the frame.
    arrivals: BTreeMap<Head, State>,
}

/// Saved registers the function doesn't put in its frame: it has to leave them alone all along.
fn not_in_frame(s: &State) -> Vec<usize> {
    let frame = &s.memory[&Block::stack()].cells;
    let in_frame = |r: &usize| frame.values().any(|c| matches!(c, Cell::Part(v, 0) if *v == saved(*r)));
    S.into_iter().filter(|r| !in_frame(r)).collect()
}

/// An inner node, not higher than a tree can be.
fn is_inner(height: &Bv) -> Vec<Bool> {
    vec![height.eq(0).not(), height.bvult(1u64 << 32)]
}

impl Iterate {
    fn new(files: &Files, script: Script) -> Iterate {
        let (code, l, sites) = (Code::new(files, script), layout(script), sites(script));
        // a freed block has lost its content
        let dealloc = move |ex: &mut Exec<Notes>, mut s: State| {
            let p = ex.place_in(&s, A1);
            assert!(p.offset == 0 && s.regs[A2].same(l.align), "frees a block by its start");
            s.notes.freed.push((p.block.clone(), s.regs[A3].clone()));
            s.forget(ex, &p.block);
            vec![back(ex, s, &[])]
        };
        let ex = code.exec().replace(code.at.dealloc, dealloc).stop_at(sites.values().map(|s| s.at));
        Iterate { code, l, ex, sites, arrivals: BTreeMap::new() }
    }

    /// dying_next with this front cursor: flag, node, and two words more.
    fn call(&self, cursor: [Value; 4], count: Value, path: Vec<Bool>) -> State {
        let mut s = enter(self.code.at.map_dying_next, [out().into(), iter().at(0).into()]);
        s.path = path;
        s.store_words(&iter().at(0), cursor);
        s.store(&iter().at(COUNT), count, 8);
        s
    }

    /// Any state at a loop head: what the first arrival had in the registers that stay and in the frame, and these
    /// values.
    fn at(&self, head: Head, changing: &[Value], path: Vec<Bool>) -> State {
        let (first, site) = (&self.arrivals[&head], &self.sites[&head]);
        let mut s = State::new(site.at);
        s.path = path;
        s.memory.insert(Block::stack(), first.memory[&Block::stack()].clone());
        for r in not_in_frame(first).iter().chain(&site.fixed).chain(&[SP]) {
            s.regs[*r] = first.regs[*r].clone();
        }
        for (r, v) in site.changing.iter().zip(changing) {
            s.regs[*r] = v.clone();
        }
        for o in [FLAG, COUNT] {
            s.store(&iter().at(o), first.word(&iter().at(o)), 8);
        }
        s
    }

    /// s is at this head, in the state every arrival has. Returns the registers that change.
    fn arrived<const M: usize>(&mut self, s: &State, head: Head) -> [Value; M] {
        let site = &self.sites[&head];
        assert_eq!(s.pc, site.at, "{head:?}");
        let first = self.arrivals.entry(head).or_insert_with(|| s.clone());
        assert!(not_in_frame(first).iter().all(|r| s.regs[*r] == saved(*r)), "registers it doesn't save");
        assert!(site.fixed.iter().chain(&[SP]).all(|r| s.regs[*r].same(&first.regs[*r])), "registers at {head:?}");
        let frame = &first.memory[&Block::stack()].cells;
        assert!(frame.iter().all(|(o, c)| s.cell(&Block::stack().at(*o)).same(c)), "frame at {head:?}");
        assert!(
            [FLAG, COUNT].iter().all(|o| s.word(&iter().at(*o)).same(first.word(&iter().at(*o)))),
            "flag and count"
        );
        std::array::from_fn(|i| s.regs[site.changing[i]].clone())
    }

    fn is_at(&self, s: &State, head: Head) -> bool {
        s.pc == self.sites[&head].at
    }

    fn size_of(&self, height: &Value) -> Bv {
        height.eq(0).ite(&number(self.l.leaf as u128, 64), &number(self.l.inner as u128, 64))
    }

    fn set_length(&self, s: &mut State, node: &Block, n: &Bv) {
        s.store(&node.at(self.l.length), n, 2);
    }
}

fn node(name: &str) -> Block {
    Block::new(name)
}

fn is(s: &State, goals: &[Bool], what: &str) {
    holds(&all(goals), &s.path, what);
}

fn same_word(s: &State, p: &Place, v: &Value, what: &str) {
    let got = s.word(p);
    assert!(got.same(v) || !matches!(v, Value::At(_)), "{what}");
    is(s, &[got.eq(v)], what);
}

/// Returned: this entry (leaf, height, index) and this cursor (leaf, index).
fn gives(s: &State, entry: &[Value; 3], cursor: [Value; 2]) {
    returned(s);
    assert!(s.written(&out().block).iter().all(|o| (0..24).contains(o)));
    let [leaf, i] = cursor;
    (0..).zip(entry).for_each(|(k, v)| same_word(s, &out().plus(8 * k), v, "entry"));
    (0..).zip([1.into(), leaf, 0.into(), i]).for_each(|(k, v)| same_word(s, &iter().at(8 * k), &v, "cursor"));
}

fn ends(s: &State) {
    returned(s);
    assert!(
        s.word(&out()).same(0) && s.word(&iter().at(FLAG)).same(0) && s.written(&out().block) == (0..8).collect(),
        "end"
    );
}

impl Iterate {
    /// In a leaf at position k: its entry if there is one, else up from here.
    fn lands(&mut self, s: &State, leaf: &Block, k: &Value, size: &Bv) {
        assert!(s.notes.freed.is_empty() && s.word(&iter().at(FLAG)).same(1));
        let k = k.term();
        if self.is_at(s, Head::Found) {
            let [node, height, i] = self.arrived(s, Head::Found);
            assert!(node.same(leaf.at(0)) && height.same(0));
            is(s, &[i.eq(&k), k.bvult(size)], "entry at the cursor");
            case("entry in the leaf");
        } else {
            let [node, height] = self.arrived(s, Head::Ascend);
            assert!(node.same(leaf.at(0)) && height.same(0));
            is(s, &[k.bvuge(size)], "leaf used up");
            case("leaf used up");
        }
    }

    /// To the entry at the cursor.
    fn start(&mut self, height: &Bv, size: &Bv, i: &Bv) {
        let count = unknown("count", 64);
        let live = vec![count.eq(0).not(), count.bvule(1u64 << 32)];
        let one_fewer = |s: &State| is(s, &[s.word(&iter().at(COUNT)).eq(&count - 1u64)], "one fewer to go");
        let (leaf, top, below) = (node("leaf"), node("top"), node("below"));
        let some = size.eq(0).not();
        for inner in [false, true] {
            // the first call: down to the leftmost leaf
            let path =
                [&live[..], std::slice::from_ref(&some), &if inner { is_inner(height) } else { vec![] }].concat();
            let root_height = if inner { height.into() } else { Value::from(0) };
            let mut s = self.call([1.into(), 0.into(), leaf.at(0).into(), root_height], (&count).into(), path);
            self.set_length(&mut s, &leaf, size);
            for e in self.ex.run(s) {
                one_fewer(&e);
                if inner {
                    let [at, h] = self.arrived(&e, Head::First);
                    assert!(at.same(leaf.at(0)) && h.same(height));
                } else {
                    self.lands(&e, &leaf, &0.into(), size);
                }
            }
        }
        let mut s = self.at(Head::First, &[top.at(0).into(), height.into()], [is_inner(height), vec![some]].concat());
        s.store(&self.l.child_at(&top, 0), below.at(0), 8);
        self.set_length(&mut s, &below, size);
        for e in self.ex.run(s) {
            if !self.is_at(&e, Head::First) {
                is(&e, &[height.eq(1)], "at a leaf");
                self.lands(&e, &below, &0.into(), size);
                continue;
            }
            let [at, h] = self.arrived(&e, Head::First);
            assert!(at.same(below.at(0)));
            is(&e, &[h.eq(height - 1u64), h.eq(0).not()], "one level down");
            case("down the first child");
        }
        // a later call goes on from the cursor
        let mut s = self.call([1.into(), leaf.at(0).into(), 0.into(), i.into()], (&count).into(), live);
        self.set_length(&mut s, &leaf, size);
        for e in self.ex.run(s) {
            one_fewer(&e);
            self.lands(&e, &leaf, &i.into(), size);
        }
    }

    /// Up while a node is used up.
    fn ascend(&mut self, height: &Bv, size: &Bv) {
        let (this, above, slot) = (node("this"), node("above"), wide(&unknown("slot", 16), 64));
        let mut s = self.at(Head::Ascend, &[this.at(0).into(), height.into()], vec![height.bvult(1u64 << 32)]);
        s.store(&this.at(self.l.parent), above.at(0), 8);
        s.store(&this.at(self.l.slot), &slot, 2);
        self.set_length(&mut s, &above, size);
        for e in self.ex.run(s) {
            let [(block, freed)] = &e.notes.freed[..] else { panic!("frees one node") };
            assert!(*block == this);
            is(&e, &[freed.eq(self.size_of(&height.into()))], "freed with its size");
            let (at, h) = if self.is_at(&e, Head::Found) {
                let [at, h, i] = self.arrived(&e, Head::Found);
                is(&e, &[i.eq(&slot), slot.bvult(size)], "the entry behind it");
                case("entry above");
                (at, h)
            } else {
                let [at, h] = self.arrived(&e, Head::Ascend);
                is(&e, &[slot.bvuge(size)], "the parent is used up too");
                case("up again");
                (at, h)
            };
            assert!(at.same(above.at(0)));
            is(&e, &[h.eq(height + 1u64)], "one level up");
        }
    }

    /// The cursor goes just behind the entry.
    fn descend(&mut self, height: &Bv, i: &Bv) {
        let (leaf, top, below) = (node("leaf"), node("top"), node("below"));
        let s = self.at(Head::Found, &[leaf.at(0).into(), 0.into(), i.into()], vec![i.bvult(FULL as u64)]);
        let e = self.ex.run_to_one(s);
        gives(&e, &[leaf.at(0).into(), 0.into(), i.into()], [leaf.at(0).into(), (i + 1u64).into()]);
        assert!(e.notes.freed.is_empty());
        case("behind an entry in a leaf");
        for k in 0..FULL {
            let entry = [Value::from(top.at(0)), height.into(), k.into()];
            let mut s = self.at(Head::Found, &entry, is_inner(height));
            let child = |c: usize| node(&format!("child{c}")).at(0);
            (0..=FULL).for_each(|c| s.store(&self.l.child_at(&top, c), child(c), 8));
            for e in self.ex.run(s) {
                assert!(e.notes.freed.is_empty());
                if e.pc == RETURN {
                    is(&e, &[height.eq(1)], "the next child is a leaf");
                    gives(&e, &entry, [child(k + 1).into(), 0.into()]);
                    case("behind an inner entry");
                    continue;
                }
                let [at, h, found @ ..]: [Value; 5] = self.arrived(&e, Head::Descend);
                assert!(at.same(child(k + 1)) && found[0].same(&entry[0]) && found[2].same(&entry[2]));
                is(&e, &[h.eq(height - 1u64), h.eq(0).not(), found[1].eq(height)], "down into the next child");
                case("next child");
            }
        }
        let found = [node("found").at(0).into(), unknown("found_height", 64).into(), unknown("found_i", 64).into()];
        let changing = [&[top.at(0).into(), height.into()], &found[..]].concat();
        let mut s = self.at(Head::Descend, &changing, is_inner(height));
        s.store(&self.l.child_at(&top, 0), below.at(0), 8);
        for e in self.ex.run(s) {
            if e.pc == RETURN {
                is(&e, &[height.eq(1)], "a leaf");
                gives(&e, &found, [below.at(0).into(), 0.into()]);
                case("leftmost leaf");
                continue;
            }
            let [at, h, rest @ ..]: [Value; 5] = self.arrived(&e, Head::Descend);
            assert!(at.same(below.at(0)) && rest.iter().zip(&found).all(|(a, b)| a.same(b)));
            is(&e, &[h.eq(height - 1u64), h.eq(0).not()], "one level down");
            case("down the first child");
        }
    }

    /// This node, the last, is freed and the call ends, or its parent is next.
    fn frees(&mut self, s: &State, node_: &Block, height: &Value) {
        if s.pc == RETURN {
            let (block, freed) = s.notes.freed.last().expect("frees the root");
            assert!(block == node_);
            is(s, &[freed.eq(self.size_of(height))], "freed with its size");
            ends(s);
            case("root freed");
            return;
        }
        let [parent, at, h] = self.arrived(s, Head::Free);
        assert!(at.same(node_.at(0)) && parent.same(node("above").at(0)));
        is(s, &[h.eq(height)], "height");
        case("up to the root");
    }

    /// Once the count is used up, what is left is freed, once.
    fn end(&mut self, height: &Bv, i: &Bv) {
        let (leaf, top, below, above, this) = (node("leaf"), node("top"), node("below"), node("above"), node("this"));
        let any = |n: u32| unknown(format!("any{n}"), 64).into();
        let s = self.call([0.into(), any(1), any(2), any(3)], 0.into(), vec![]);
        let e = self.ex.run_to_one(s);
        ends(&e);
        assert!(e.notes.freed.is_empty());
        case("end again");
        let parents = [Value::from(0), above.at(0).into()];
        for parent in &parents {
            // all taken out, or a leaf without entries
            for cursor in
                [[1.into(), leaf.at(0).into(), 0.into(), i.into()], [1.into(), 0.into(), leaf.at(0).into(), 0.into()]]
            {
                let mut s = self.call(cursor, 0.into(), vec![]);
                s.store(&leaf.at(self.l.parent), parent, 8);
                let e = self.ex.run_to_one(s);
                self.frees(&e, &leaf, &0.into());
            }
        }
        let inner = vec![height.eq(0).not()];
        let s = self.call([1.into(), 0.into(), top.at(0).into(), height.into()], 0.into(), inner.clone());
        let e = self.ex.run_to_one(s);
        let [at, h] = self.arrived(&e, Head::EndFirst);
        assert!(at.same(top.at(0)) && h.same(height));
        for parent in &parents {
            let mut s = self.at(Head::EndFirst, &[top.at(0).into(), height.into()], inner.clone());
            s.store(&self.l.child_at(&top, 0), below.at(0), 8);
            s.store(&below.at(self.l.parent), parent, 8);
            for e in self.ex.run(s) {
                if !self.is_at(&e, Head::EndFirst) {
                    self.frees(&e, &below, &0.into());
                    continue;
                }
                let [at, h] = self.arrived(&e, Head::EndFirst);
                assert!(at.same(below.at(0)));
                is(&e, &[h.eq(height - 1u64), h.eq(0).not()], "one level down");
            }
            let changing = [above.at(0).into(), this.at(0).into(), height.into()];
            let mut s = self.at(Head::Free, &changing, vec![height.bvult(1u64 << 32)]);
            s.store(&above.at(self.l.parent), parent, 8);
            for e in self.ex.run(s) {
                let (block, freed) = &e.notes.freed[0];
                assert!(*block == this && e.notes.freed.len() == if e.pc == RETURN { 2 } else { 1 });
                is(&e, &[freed.eq(self.size_of(&height.into()))], "freed with its size");
                self.frees(&e, &above, &(height + 1u64).into());
            }
        }
    }
}

/// `drop` calls the iteration until the end. Each turn calls with what the first one had in the registers and the frame
/// it relies on, so the second turn stands for all later ones.
fn prove_drop(code: &Code) -> Exec<Notes> {
    let first = std::cell::RefCell::new(None::<State>);
    let dying_next = move |ex: &mut Exec<Notes>, mut s: State| {
        let out = ex.place_in(&s, A0);
        let mut first = first.borrow_mut();
        let first = first.get_or_insert_with(|| s.clone());
        let frame = |s: &State| {
            let cells = &s.memory[&Block::stack()].cells;
            cells
                .iter()
                .filter(|(o, _)| !(0..24).contains(&(*o - out.offset)))
                .map(|(_, c)| c.clone())
                .collect::<Vec<_>>()
        };
        assert!(s.regs[A1].same(iter().at(0)), "the iterator it was given");
        assert!(
            [SP, A0, A1].iter().chain(&S).all(|r| s.regs[*r].same(&first.regs[*r]))
                && same_cells(&frame(&s), &frame(first))
        );
        let mut end = s.clone();
        end.store(&out, 0, 8);
        end.notes.ended = true;
        let more = ex.fresh("node", 64);
        s.path.push(more.eq(0).not());
        s.store(&out, &more, 8);
        s.notes.calls += 1;
        let mut outs = vec![back(ex, end, &[])];
        if s.notes.calls <= 2 {
            outs.push(back(ex, s, &[]));
        }
        outs
    };
    let mut ex = code.exec().replace(code.at.map_dying_next, dying_next);
    for e in ex.run(enter(code.at.map_drop, [iter().at(0).into()])) {
        returned(&e);
        assert!(e.notes.ended);
    }
    ex
}

// --- the rule on every small tree ------------------------------------------------------------------------------------

struct Node {
    size: usize,
    children: Vec<usize>,
    /// The parent, and the place there.
    parent: Option<(usize, usize)>,
}

/// The nodes of a tree, the root first.
#[derive(Default)]
struct Tree(Vec<Node>);

#[derive(Clone)]
struct Shape(usize, Vec<Shape>);

/// Every tree of this height whose nodes have one of these sizes.
fn shapes(height: usize, sizes: &[usize]) -> Vec<Shape> {
    if height == 0 {
        return sizes.iter().map(|n| Shape(*n, vec![])).collect();
    }
    let below = shapes(height - 1, sizes);
    let with_children = |n: &usize| {
        let mut lists = vec![vec![]];
        for _ in 0..=*n {
            lists = lists
                .iter()
                .flat_map(|l: &Vec<Shape>| below.iter().map(move |c| [&l[..], std::slice::from_ref(c)].concat()))
                .collect();
        }
        lists.into_iter().map(|children| Shape(*n, children)).collect::<Vec<_>>()
    };
    sizes.iter().flat_map(with_children).collect()
}

impl Tree {
    fn add(&mut self, shape: &Shape, parent: Option<(usize, usize)>) -> usize {
        let me = self.0.len();
        self.0.push(Node { size: shape.0, children: vec![], parent });
        let children = shape.1.iter().enumerate().map(|(i, c)| self.add(c, Some((me, i)))).collect();
        self.0[me].children = children;
        me
    }

    fn in_order(&self, node: usize) -> Vec<(usize, usize)> {
        let Node { size, children, .. } = &self.0[node];
        let below = |i: usize| children.get(i).map(|c| self.in_order(*c)).unwrap_or_default();
        (0..=*size).flat_map(|i| below(i).into_iter().chain((i < *size).then_some((node, i)))).collect()
    }

    fn leftmost(&self, node: usize) -> usize {
        self.0[node].children.first().map_or(node, |c| self.leftmost(*c))
    }

    /// The entries in the order the rule gives them, and the nodes in the order it frees them.
    fn walk(&self) -> (Vec<(usize, usize)>, Vec<usize>) {
        let (mut out, mut freed, mut node, mut i) = (vec![], vec![], self.leftmost(0), 0);
        for _ in 0..self.in_order(0).len() {
            while i >= self.0[node].size {
                freed.push(node);
                (node, i) = self.0[node].parent.unwrap();
            }
            assert!(!freed.contains(&node));
            out.push((node, i));
            (node, i) = self.0[node].children.get(i + 1).map_or((node, i + 1), |c| (self.leftmost(*c), 0));
        }
        let mut left = Some(node);
        while let Some(node) = left {
            freed.push(node);
            left = self.0[node].parent.map(|(parent, _)| parent);
        }
        (out, freed)
    }
}

fn check_small_trees() {
    let all_sizes: Vec<usize> = (1..=FULL).collect();
    for (height, sizes) in [(0, &all_sizes[..]), (1, &[1, 2, 3, 4]), (2, &[1, 2]), (3, &[1])] {
        for shape in shapes(height, sizes) {
            let mut tree = Tree::default();
            tree.add(&shape, None);
            let (out, mut freed) = tree.walk();
            freed.sort();
            assert!(out == tree.in_order(0) && freed == (0..tree.0.len()).collect::<Vec<_>>());
            case("small trees");
        }
    }
}

pub fn prove(files: &Files, script: Script) -> Vec<Statement> {
    let mut iterate = Iterate::new(files, script);
    let (height, i, size) = (unknown("height", 64), unknown("i", 64), wide(&unknown("size", 16), 64));
    iterate.start(&height, &size, &i);
    iterate.ascend(&height, &size);
    iterate.descend(&height, &i);
    iterate.end(&height, &i);
    let dropping = prove_drop(&iterate.code);
    check_small_trees();
    let text = format!(
        "{script}: one call returns the entry at the cursor, or the first one above that is not used up, and moves the cursor \
        just behind it, for trees of any height: every entry once, in order; every node is freed once, with its size, after \
        its last entry"
    );
    vec![Statement::new(format!("map_iterate_{script}"), text).with(script, [&iterate.ex, &dropping])]
}
