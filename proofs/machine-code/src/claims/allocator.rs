//! The allocator (buddy-alloc 0.5.1 as ckb-std's default_alloc! sets it up): every block handed out lies in one of the
//! two heaps, holds at least the size asked for, and overlaps no block in use and none of the allocator's own data.
//! When nothing fits, the answer is null.
//!
//! The large heap is cut into blocks of 64 * 2^k bytes, k = 0 to 13. Node (k, i) is the i-th of its size. Each node is
//! one of these, and this is what the allocator's two bit tables and its free lists say about it:
//!
//!     inside   part of a larger block         used 0, cut 0
//!     split    cut into its two halves        used 1, cut 1
//!     free     a block on free list k         used 0, cut 0
//!     used     a block handed out             used 1, cut 0
//!     cut off  holds the end of the heap      used 1, cut 1 if its first half is whole; never changes
//!     gone     beyond the end of the heap     used 1 if its other half is whole; never changes
//!
//! The halves of a split node are split, free or used, those of a node that is cut off may also be cut off or gone. All
//! below a free or used block is inside. So free and used blocks never overlap. Each list is a ring through its head.
//!
//! `check_model` checks on small heaps that four moves keep all that: take (free -> used), cut (used -> split into used
//! + free), join (used + free half -> used) and give (used -> free). The machine code is then shown to be those moves
//! and nothing else. The set-up runs whole and gives a first state. Each loop turn of malloc and free runs for every
//! block of the heap and every value of the bits it may depend on, with all other bits and the neighbours on the lists
//! unknown. The address of the heap is a constant of each binary, so "every block" is a finite list.
use crate::engine::*;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

/// The smallest block, and the sizes of the small and the large heap.
const LEAF: u64 = 64;
const SMALL: u64 = 0x1000;
const LARGE: u64 = 0x81000;
const LEVELS: usize = 15;

/// Node i of size 64 * 2^k.
type Node = (usize, u64);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Table {
    Used,
    Cut,
}

/// Where a word of a list lies: an address in the heap, or in a block somewhere.
type Words = Vec<(Place, Value)>;

/// The bits of the tables a proof fixes, and which function of the large heap was called, with what.
#[derive(Clone, Default)]
struct Notes {
    bits: BTreeMap<i64, BTreeMap<u64, bool>>,
    large: Option<(&'static str, Value)>,
}
type State = crate::engine::State<Notes>;
type Ex = Exec<Notes>;

fn heap_at(address: u64) -> Place {
    Block::globals().at(address as i64)
}

fn block(name: &str) -> Place {
    Block::new(name).at(0)
}

// --- the set-up ------------------------------------------------------------------------------------------------------

/// What the first call finds and leaves.
struct Heap {
    code: Code,
    /// The global the allocator keeps its state in.
    global: u64,
    /// The first block of the large heap, the end of the heap, and what lies between its last block and that end.
    base: u64,
    end: u64,
    rest: u64,
    /// The table of levels: for each size its list head and its two bit tables.
    levels: u64,
    list: Vec<u64>,
    used: Vec<u64>,
    cut: Vec<u64>,
    small: (u64, u64),
    /// The first block of the small heap no call ever got.
    small_next: u64,
    first_small: u64,
    setting_up: Ex,
    ready: State,
}

const SHIFT: u64 = 6;

impl Heap {
    /// Runs the first call from the state the loader leaves, once for a large and once for a small block.
    fn new(files: &Files, script: Script) -> Heap {
        let code = Code::new(files, script);
        let global = [0x1ef38, 0x19f90, 0x18708][script as usize];
        let mut setting_up = stops(&code).replace(code.at.memcpy, memcpy).replace(code.at.memset, memset);
        setting_up.max_steps = 1 << 22;
        let ready = first(&mut setting_up, &code, enter(code.at.alloc, [global.into(), 1.into(), (LEAF + 1).into()]));
        let word = |s: &State, at: u64| s.word(&heap_at(at)).known().expect("a known word");
        let field = |i: u64| word(&ready, global + 0x10 + 8 * i);
        let [base, end, rest, levels] = [0, 1, 2, 3].map(field);
        assert!(
            field(4) == LEVELS as u64
                && field(5) == SHIFT
                && word(&ready, global + 8) == 1
                && word(&ready, global) == 0
        );
        let table = |o: u64| (0..LEVELS as u64).map(|k| word(&ready, levels + 24 * k + o)).collect::<Vec<_>>();
        let (list, used, cut) = (table(0), table(8), table(16));

        let s = first(&mut setting_up, &code, enter(code.at.alloc, [global.into(), 1.into(), 1.into()]));
        let first_small = s.regs[A0].known().expect("a known block");
        let [low, high, small_next] = [0, 8, 16].map(|o| word(&s, global + 0x50 + o));
        assert!(word(&s, global + 0x48) == 1 && word(&s, global + 0x40) == 0 && word(&s, global + 8) == 0);
        let (writable, at) = (code.elf.writable(), global + 0x88);
        let start = &writable.data[(at - writable.start) as usize..][..8];
        let start = u64::from_le_bytes(start.try_into().unwrap());
        assert!(
            end == start + LARGE && low == end && high == low + SMALL && high == writable.start + writable.size,
            "the two heaps fill .bss"
        );

        let heap = Heap {
            code,
            global,
            base,
            end,
            rest,
            levels,
            list,
            used,
            cut,
            small: (low, high),
            small_next,
            first_small,
            setting_up,
            ready,
        };
        // its own data lies apart, below the first block
        let bytes = |k: usize| heap.count(k).div_ceil(8);
        let mut own = vec![(levels, 24 * LEVELS as u64)];
        own.extend((0..LEVELS).flat_map(|k| [(heap.list[k], 16), (heap.used[k], bytes(k))]));
        own.extend((1..LEVELS).map(|k| (heap.cut[k], bytes(k))));
        own.sort();
        let last = own.last().unwrap();
        assert!(
            own[0].0 >= start
                && own.windows(2).all(|w| w[0].0 + w[0].1 <= w[1].0)
                && last.0 + last.1 <= base
                && base % 64 == 0
        );
        assert!(heap.end_of_blocks().is_multiple_of(64) && rest < 64);
        heap
    }

    fn size(k: usize) -> u64 {
        LEAF << k
    }

    /// How many nodes of this size there are.
    fn count(&self, k: usize) -> u64 {
        1 << (LEVELS - k - 1)
    }

    fn address(&self, (k, i): Node) -> u64 {
        self.base + i * Heap::size(k)
    }

    fn end_of_blocks(&self) -> u64 {
        self.end - self.rest
    }

    fn whole(&self, node: Node) -> bool {
        self.address(node) + Heap::size(node.0) <= self.end_of_blocks()
    }

    /// Every block there can be.
    fn blocks(&self) -> Vec<Node> {
        let nodes = (0..LEVELS - 1).flat_map(|k| (0..self.count(k)).map(move |i| (k, i)));
        nodes.filter(|node| self.whole(*node)).collect()
    }

    /// The byte and the bit that say it.
    fn bit(&self, table: Table, (k, i): Node) -> (i64, u64) {
        let table = if table == Table::Used { &self.used } else { &self.cut };
        ((table[k] + (i >> 3)) as i64, i & 7)
    }
}

/// Panics the allocator has of its own.
fn stops(code: &Code) -> Ex {
    code.exec().replace(code.at.expect_failed, panics).replace(code.at.already_borrowed, panics)
}

/// Runs a call from the memory the loader leaves.
fn first(ex: &mut Ex, code: &Code, mut s: State) -> State {
    s.content(&Block::globals()).loaded = Some(Rc::new(Loaded { elf: code.elf.clone(), read: Default::default() }));
    let s = ex.run_to_one(s);
    returned(&s);
    s
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Inside,
    Split,
    Free,
    Used,
    CutOff,
    Gone,
    /// The whole heap, which nobody reads: the node below it is always split.
    Top,
}

impl Heap {
    /// What the set-up left, node by node, is the state described above.
    fn check_first_state(&self) {
        let s = &self.ready;
        let taken = s.regs[A0].known().expect("a known block");
        let taken: Node = (1, (taken - self.base) / Heap::size(1));
        let word = |at: u64| s.word(&heap_at(at)).known().expect("a known word");
        let mut lists = vec![];
        for (k, head) in self.list.iter().enumerate() {
            let (mut on_list, mut at, mut previous) = (BTreeSet::new(), word(*head), *head);
            while at != *head {
                assert!(word(at + 8) == previous && (at - self.base).is_multiple_of(Heap::size(k)), "list {k}");
                assert!(on_list.insert((at - self.base) / Heap::size(k)), "list {k} is a ring");
                (previous, at) = (at, word(at));
            }
            assert_eq!(word(head + 8), previous);
            lists.push(on_list);
        }
        let mut kinds: BTreeMap<Node, Kind> = BTreeMap::new();
        let mut open = vec![((LEVELS - 1, 0), false)];
        while let Some((node @ (k, i), inside)) = open.pop() {
            let kind = match () {
                _ if inside => Kind::Inside,
                _ if k == LEVELS - 1 => Kind::Top,
                _ if self.address(node) >= self.end_of_blocks() => Kind::Gone,
                _ if lists[k].contains(&i) && self.whole(node) => Kind::Free,
                _ if node == taken => Kind::Used,
                _ if self.whole(node) => Kind::Split,
                _ => Kind::CutOff,
            };
            kinds.insert(node, kind);
            if k > 0 {
                let inside = matches!(kind, Kind::Inside | Kind::Free | Kind::Used);
                open.extend([((k - 1, 2 * i), inside), ((k - 1, 2 * i + 1), inside)]);
            }
        }
        let free = kinds.values().filter(|kind| **kind == Kind::Free).count();
        assert_eq!(lists.iter().map(BTreeSet::len).sum::<usize>(), free, "every listed block is a free node");
        let is_set = |table: Table, node: Node| {
            let (at, bit) = self.bit(table, node);
            s.cell(&Block::globals().at(at)).known().expect("a known byte") >> bit & 1 == 1
        };
        for (node @ (k, i), kind) in &kinds {
            let bits = (is_set(Table::Used, *node), *k > 0 && is_set(Table::Cut, *node));
            let right = match kind {
                Kind::Inside | Kind::Free => bits == (false, false),
                Kind::Split => bits == (true, true),
                Kind::Used => bits == (true, false),
                Kind::CutOff => bits.0 && *k > 0 && (bits.1 || !self.whole((k - 1, 2 * i))),
                Kind::Gone | Kind::Top => true,
            };
            assert!(right, "{node:?} {kind:?} {bits:?}");
            let other = (*k, i ^ 1);
            if matches!(kind, Kind::Gone | Kind::CutOff) && other.1 < self.count(*k) && self.whole(other) {
                assert!(bits.0, "the missing half counts as used");
            }
        }
        assert_eq!(kinds[&(LEVELS - 2, 0)], Kind::CutOff);
        let blocks = kinds.iter().filter(|(_, kind)| matches!(kind, Kind::Free | Kind::Used));
        let mut tiles: Vec<(u64, u64)> = blocks.map(|(node, _)| (self.address(*node), Heap::size(node.0))).collect();
        tiles.sort();
        let last = tiles.last().unwrap();
        assert!(
            tiles[0].0 == self.base && last.0 + last.1 == self.end_of_blocks(),
            "free and used blocks fill the heap"
        );
        assert!(tiles.windows(2).all(|w| w[0].0 + w[0].1 == w[1].0), "without a gap");
    }
}

// --- the moves on small heaps ----------------------------------------------------------------------------------------

type Nodes = BTreeSet<Node>;

/// A heap of so many smallest blocks, its largest size 2^levels.
struct Model {
    levels: usize,
    leaves: u64,
}

impl Model {
    fn whole(&self, (k, i): Node) -> bool {
        (i + 1) << k <= self.leaves
    }

    /// The bits that are set for these free and used blocks.
    fn bits(&self, free: &Nodes, used: &Nodes) -> (Nodes, Nodes) {
        let (mut is_used, mut is_cut) = (Nodes::new(), Nodes::new());
        for k in 0..=self.levels {
            for i in 0..1 << (self.levels - k) {
                let below = free.iter().chain(used).any(|(j, x)| *j < k && x >> (k - j) == i);
                if used.contains(&(k, i)) || below || i << k >= self.leaves {
                    is_used.insert((k, i));
                }
                if below && (self.whole((k, i)) || self.whole((k - 1, 2 * i))) {
                    is_cut.insert((k, i));
                }
            }
        }
        (is_used, is_cut)
    }

    /// The blocks fill the heap, apart from each other.
    fn check(&self, free: &Nodes, used: &Nodes) {
        let mut blocks: Vec<(u64, u64)> = free.iter().chain(used).map(|(k, i)| (i << k, 1 << k)).collect();
        blocks.sort();
        let end = blocks.iter().fold(0, |end, (at, size)| {
            assert_eq!(*at, end);
            end + size
        });
        assert_eq!(end, self.leaves);
    }

    /// malloc: take the block, then cut it down to any size.
    fn take(&self, free: &Nodes, used: &Nodes, node: Node) -> Vec<(Nodes, Nodes)> {
        let (mut free, (mut is_used, mut is_cut)) = (free.clone(), self.bits(free, used));
        let with = |q: Node| used | &Nodes::from([q]);
        free.remove(&node);
        is_used.insert(node);
        let (mut outs, mut q) = (vec![(free.clone(), with(node))], node);
        while q.0 > 0 {
            let (first, second) = ((q.0 - 1, 2 * q.1), (q.0 - 1, 2 * q.1 + 1));
            assert!(!is_used.contains(&first) && !is_used.contains(&second) && is_cut.insert(q));
            is_used.insert(first);
            free.insert(second);
            q = first;
            assert!((is_used.clone(), is_cut.clone()) == self.bits(&free, &with(q)));
            outs.push((free.clone(), with(q)));
        }
        outs
    }

    /// free: find its size, join it with free halves, give it back.
    fn give(&self, free: &Nodes, used: &Nodes, node: Node) -> (Nodes, Nodes) {
        let (mut free, mut left, (mut is_used, mut is_cut)) = (free.clone(), used.clone(), self.bits(free, used));
        left.remove(&node);
        let (mut k, mut i) = node;
        let found = (0..self.levels).find(|j| is_cut.contains(&(j + 1, i << k >> (j + 1))));
        assert_eq!(found.unwrap_or(self.levels), k);
        is_used.remove(&(k, i));
        while k < self.levels && !is_used.contains(&(k, i ^ 1)) {
            let (other, both) = ((k, i ^ 1), (k + 1, i >> 1));
            assert!(free.remove(&other) && self.whole(other) && is_cut.remove(&both) && is_used.remove(&both));
            (k, i) = both;
        }
        free.insert((k, i));
        assert!((is_used, is_cut) == self.bits(&free, &left));
        (free, left)
    }
}

/// The moves on every state small heaps with an incomplete end can reach, bits and lists kept as the code keeps them.
fn check_model() {
    for (levels, leaves) in [(4, 7), (4, 5), (4, 8), (3, 3)] {
        let model = Model { levels, leaves };
        let (mut start, mut at) = (Nodes::new(), 0);
        for k in (0..=levels).rev() {
            while at + (1 << k) <= leaves {
                start.insert((k, at >> k));
                at += 1 << k;
            }
        }
        let start = (start, Nodes::new());
        let (mut seen, mut open) = (HashSet::from([start.clone()]), vec![start]);
        while let Some((free, used)) = open.pop() {
            case("states of small heaps");
            model.check(&free, &used);
            let taken = free.iter().flat_map(|node| model.take(&free, &used, *node));
            let given = used.iter().map(|node| model.give(&free, &used, *node));
            for next in taken.chain(given) {
                if seen.insert(next.clone()) {
                    open.push(next);
                }
            }
        }
    }
}

// --- one turn, for any state of the heap -----------------------------------------------------------------------------

/// What a loop relies on in its frame: the stack pointer, the frame, and the registers the function doesn't save.
struct Frame {
    sp: Value,
    cells: BTreeMap<i64, Cell>,
    unsaved: Vec<usize>,
}

struct Turns {
    heap: Heap,
    ex: Ex,
    malloc: Option<Frame>,
    free: Option<Frame>,
    // the loop heads: a block is off its list, it is still too large, it may join its other half
    take: u64,
    cut: u64,
    join: u64,
    /// The size malloc was asked for, in bytes and as a level.
    bytes: Bv,
    want: Bv,
}

/// The byte of a bit table with these bits known.
fn byte_of(at: i64, known: &BTreeMap<u64, bool>) -> Bv {
    let any = unknown(format!("bits_{at:x}"), 8);
    let bit = |j: u32| known.get(&(j as u64)).map_or_else(|| any.extract(j, j), |b| number(*b as u128, 1));
    (0..7).rev().fold(bit(7), |high, j| high.concat(bit(j))).simplify()
}

impl Turns {
    fn new(heap: Heap) -> Turns {
        let at = heap.code.at;
        let (take, cut, join) = (at.buddy_malloc + 0x90, at.buddy_malloc + 0xba, at.buddy_free + 0x9a);
        let ex = stops(&heap.code).stop_at([take, cut, join]);
        Turns {
            heap,
            ex,
            malloc: None,
            free: None,
            take,
            cut,
            join,
            bytes: unknown("n", 64),
            want: unknown("want", 64),
        }
    }

    /// Where the allocator keeps the large heap. It is only read here.
    fn this() -> Place {
        block("self")
    }

    /// Memory with these bits and these list links, all others unknown.
    fn heap(&self, mut s: State, bits: &[(Table, Node, bool)], words: &Words) -> State {
        let h = &self.heap;
        let table = Place { block: Block::globals(), offset: h.levels as i64 };
        s.put(&table, h.ready.cells(&table, 24 * LEVELS));
        s.store_words(&Turns::this(), [h.base, h.end, h.rest, h.levels, LEVELS as u64, SHIFT]);
        for (table, node, set) in bits {
            let (at, bit) = h.bit(*table, *node);
            s.notes.bits.entry(at).or_default().insert(bit, *set);
        }
        for (at, known) in s.notes.bits.clone() {
            s.put_bytes(&Block::globals().at(at), &[byte_of(at, &known)]);
        }
        words.iter().for_each(|(p, v)| s.store(p, v, 8));
        s
    }

    /// These bits and these links were written, and nothing else but the frame.
    fn changes(&self, before: &State, after: &State, bits: &[(Table, Node, bool)], words: &Words) {
        let mut want = before.notes.bits.clone();
        for (table, node, set) in bits {
            let (at, bit) = self.heap.bit(*table, *node);
            assert!(want.get_mut(&at).and_then(|known| known.insert(bit, *set)).is_some(), "a bit that was known");
        }
        for (p, v) in words {
            assert!(after.word(p).same(v), "link at {p:?}: {:?} for {v:?}", after.word(p));
        }
        let links: HashSet<Place> = words.iter().flat_map(|(p, _)| (0..8).map(|j| p.plus(j))).collect();
        for b in after.memory.keys() {
            for o in after.written(b) {
                let p = b.at(o);
                if *b == Block::stack() {
                    assert!(o < 0, "leaves the stack of the caller alone");
                } else if !links.contains(&p) {
                    let table = if *b == Block::globals() { want.get(&o) } else { None };
                    let cell = table.map_or_else(|| before.cell(&p), |known| Cell::Term(byte_of(o, known)));
                    assert!(after.cell(&p).same(&cell), "{p:?}: {:?} for {cell:?}", after.cell(&p));
                }
            }
        }
    }

    /// Any state at a loop head: the frame as the entry left it, these registers, all else unknown.
    fn at_head(&self, pc: u64, registers: &[(usize, Value)], path: Vec<Bool>) -> State {
        let frame = if pc == self.join { &self.free } else { &self.malloc }.as_ref().expect("the entry ran");
        let mut s = State::new(pc);
        s.path = path;
        s.regs[SP] = frame.sp.clone();
        s.content(&Block::stack()).cells = frame.cells.clone();
        frame.unsaved.iter().for_each(|r| s.regs[*r] = saved(*r));
        registers.iter().for_each(|(r, v)| s.regs[*r] = v.clone());
        s
    }

    /// s is at this loop head as at_head describes it. The first arrival fixes what the frame holds.
    fn arrived(&mut self, s: &State, pc: u64, registers: &[(usize, Value)]) {
        assert_eq!(s.pc, pc);
        let Value::At(sp) = s.regs[SP].clone() else { panic!("a frame") };
        let frame = || {
            let keeps = |v: Value| v == RETURN.into() || S.iter().any(|r| v == saved(*r));
            let words = (0..-sp.offset / 8).map(|i| sp.plus(8 * i)).filter(|p| keeps(s.word(p)));
            let cells = words.flat_map(|p| (p.offset..).zip(s.cells(&p, 8))).collect::<BTreeMap<_, _>>();
            let in_frame = |r: &usize| cells.values().any(|c| matches!(c, Cell::Part(v, 0) if *v == saved(*r)));
            let unsaved = S.into_iter().filter(|r| !in_frame(r)).collect();
            Frame { sp: s.regs[SP].clone(), cells, unsaved }
        };
        let first = if pc == self.join { &mut self.free } else { &mut self.malloc }.get_or_insert_with(frame);
        assert!(
            s.regs[SP].same(&first.sp) && first.cells.iter().all(|(o, c)| s.cell(&Block::stack().at(*o)).same(c)),
            "frame"
        );
        assert!(first.unsaved.iter().all(|r| s.regs[*r] == saved(*r)), "registers it doesn't save");
        for (r, v) in registers {
            assert!(s.regs[*r].same(v), "x{r} at {pc:#x}: {:?} for {v:?}", s.regs[*r]);
        }
    }

    // the registers at the three heads, for a block of size k at p
    fn taking(&self, k: usize, p: &Value, want: Value) -> Vec<(usize, Value)> {
        let entry = self.heap.levels + 24 * k as u64;
        let numbers = [(S2, SHIFT), (S4, k as u64), (S0, entry.wrapping_sub(24)), (S1, self.heap.used[k])];
        let numbers = numbers.map(|(r, v)| (r, v.into()));
        [&numbers[..], &[(S3, Turns::this().into()), (S6, want), (S8, p.clone())]].concat()
    }

    fn cutting(&self, k: usize, p: u64) -> Vec<(usize, Value)> {
        let mut registers = self.taking(k, &p.into(), (&self.want).into());
        registers.retain(|(r, _)| *r != S1);
        registers.push((S7, 1.into()));
        registers
    }

    fn joining(&self, k: usize, p: u64) -> Vec<(usize, Value)> {
        let (h, last) = (&self.heap, LEVELS as u64 - 1);
        let numbers = [(S0, k as u64), (S1, h.levels + 24 * k as u64 + 0x28), (S2, p), (S3, h.levels), (S4, last)];
        let more = [(S5, 0x40), (S6, 0x40), (S7, SHIFT), (S8, h.base), (S10, 1)];
        numbers.into_iter().chain(more).map(|(r, v)| (r, v.into())).chain([(S9, Turns::this().into())]).collect()
    }

    /// malloc for a size of level `want`, with the lists below k empty. None: all of them are.
    fn malloc_from_list(&mut self, want: usize, k: Option<usize>, alone: bool) {
        let (node, next, n) = (block("node"), block("next"), self.bytes.clone());
        let largest = |level: usize| 1u64 << (SHIFT as usize + level);
        let mut s = enter(self.heap.code.at.buddy_malloc, [Turns::this().into(), (&n).into()]);
        // what is on a list is a block, not a list head
        s.path = vec![
            node.block.address().bvuge(self.heap.base),
            n.bvule(largest(want)),
            n.eq(0).not(),
            n.bvult(1u64 << 63),
        ];
        if want > 0 {
            s.path.push(n.bvugt(largest(want - 1)));
        }
        let list = |k: usize| heap_at(self.heap.list[k]);
        let mut words: Words =
            (want..k.unwrap_or(LEVELS)).flat_map(|j| [0, 8].map(|o| (list(j).plus(o), list(j).into()))).collect();
        if let Some(k) = k {
            let after = if alone { list(k) } else { next.clone() };
            words.extend([(list(k), (&node).into()), (node.clone(), after.into()), (node.plus(8), list(k).into())]);
            if alone {
                words.push((list(k).plus(8), (&node).into()));
            }
        }
        let known = |words: Words| words.into_iter().map(|(p, v)| (p, at_address(v))).collect::<Words>();
        let after = k.map(|k| {
            if alone {
                vec![(list(k), list(k).into()), (list(k).plus(8), list(k).into())]
            } else {
                vec![(list(k), (&next).into()), (next.plus(8), list(k).into())]
            }
        });
        let before = self.heap(s, &[], &known(words));
        let s = self.ex.run_to_one(before.clone());
        let Some(k) = k else {
            returned(&s);
            assert!(s.regs[A0].same(0));
            self.changes(&before, &s, &[], &vec![]);
            case("nothing fits: null");
            return;
        };
        self.arrived(&s, self.take, &self.taking(k, &node.into(), want.into()));
        self.changes(&before, &s, &[], &known(after.unwrap()));
        holds(&n.bvule(largest(want)), &s.path, "large enough");
        case("off its list");
    }

    /// Block p goes to the front of list k: the words known before, and those written.
    fn put_on_list(&self, k: usize, p: u64, alone: bool) -> (Words, Words) {
        let (list, next) = (self.heap.list[k], block("next"));
        let old: Value = if alone { list.into() } else { (&next).into() };
        let back = if alone { heap_at(list + 8) } else { next.plus(8) };
        let mut before = vec![(heap_at(list), old.clone())];
        if alone {
            before.push((heap_at(list + 8), list.into()));
        }
        let after = vec![(heap_at(list), p.into()), (heap_at(p), old), (heap_at(p + 8), list.into()), (back, p.into())];
        (before, after)
    }

    /// Every move the code can make with this block.
    fn moves(&mut self, node: Node) {
        use Table::*;
        let ((k, i), p, want) = (node, self.heap.address(node), self.want.clone());
        let (other, parent) = ((k, i ^ 1), (k + 1, i >> 1));
        let smaller = want.bvult(k as u64);
        // take: free -> used
        for larger in [true, false] {
            if larger && k == 0 {
                continue;
            }
            let path = vec![if larger { smaller.clone() } else { want.eq(k as u64) }];
            let s = self.at_head(self.take, &self.taking(k, &p.into(), (&want).into()), path);
            let before = self.heap(s, &[(Used, node, false)], &vec![]);
            let s = self.ex.run_to_one(before.clone());
            self.changes(&before, &s, &[(Used, node, true)], &vec![]);
            if larger {
                self.arrived(&s, self.cut, &self.cutting(k, p));
                case("take, too large");
            } else {
                returned(&s);
                assert!(s.regs[A0].same(p));
                case("take, right size");
            }
        }
        // cut: used -> split, its first half used, the second on its list
        for alone in [true, false] {
            if k == 0 {
                continue;
            }
            let (first, second) = ((k - 1, 2 * i), (k - 1, 2 * i + 1));
            let (words, links) = self.put_on_list(k - 1, self.heap.address(second), alone);
            let bits = [(Used, node, true), (Cut, node, false), (Used, first, false), (Used, second, false)];
            let before = self.heap(self.at_head(self.cut, &self.cutting(k, p), vec![smaller.clone()]), &bits, &words);
            for s in self.ex.run(before.clone()) {
                self.changes(&before, &s, &[(Cut, node, true), (Used, first, true)], &links);
                if s.pc == self.cut {
                    self.arrived(&s, self.cut, &self.cutting(k - 1, p));
                    holds(&want.bvult(k as u64 - 1), &s.path, "still too large");
                    case("cut again");
                } else {
                    returned(&s);
                    assert!(s.regs[A0].same(p));
                    holds(&want.eq(k as u64 - 1), &s.path, "right size");
                    case("cut to size");
                }
            }
        }
        // free finds the size again: the smallest one whose parent is cut
        let above = (1..=k).map(|j| (Cut, (j, i << k >> j), false)).chain([(Cut, parent, true)]).collect::<Vec<_>>();
        let before = self.heap(enter(self.heap.code.at.buddy_free, [Turns::this().into(), p.into()]), &above, &vec![]);
        let s = self.ex.run_to_one(before.clone());
        self.arrived(&s, self.join, &self.joining(k, p));
        self.changes(&before, &s, &[], &vec![]);
        case("size found");
        // give: the other half is used, split or gone
        for alone in [true, false] {
            let (words, links) = self.put_on_list(k, p, alone);
            let bits = [(Used, node, true), (Used, other, true)];
            let before = self.heap(self.at_head(self.join, &self.joining(k, p), vec![]), &bits, &words);
            let s = self.ex.run_to_one(before.clone());
            returned(&s);
            self.changes(&before, &s, &[(Used, node, false)], &links);
            case("give");
        }
        // join: the other half is free, leaves its list, and both are one used block
        if !self.heap.whole(other) {
            return;
        }
        for alone in [true, false] {
            let (q, list) = (self.heap.address(other), self.heap.list[k]);
            let around = if alone { [heap_at(list), heap_at(list)] } else { [block("next"), block("previous")] };
            let [after, ahead] = around.map(|p| (at_address(p.clone().into()), p));
            let mut words = vec![(heap_at(q), after.0.clone()), (heap_at(q + 8), ahead.0.clone())];
            if alone {
                words.extend([(heap_at(list), q.into()), (heap_at(list + 8), q.into())]);
            }
            let bits = [(Used, node, true), (Used, other, false), (Cut, parent, true), (Used, parent, true)];
            let before = self.heap(self.at_head(self.join, &self.joining(k, p), vec![]), &bits, &words);
            let s = self.ex.run_to_one(before.clone());
            assert!(self.heap.whole(parent) && k + 1 < LEVELS - 1);
            self.arrived(&s, self.join, &self.joining(k + 1, self.heap.address(parent)));
            let links = vec![(ahead.1, after.0), (after.1.plus(8), ahead.0)];
            self.changes(&before, &s, &[(Used, node, false), (Cut, parent, false)], &links);
            case("join");
        }
    }
}

/// A place in the script itself is a known address.
fn at_address(v: Value) -> Value {
    match v {
        Value::At(p) if p.block == Block::globals() => (p.offset as u64).into(),
        v => v,
    }
}

// --- the small heap, and which heap a call goes to -------------------------------------------------------------------

/// A call of alloc or dealloc: the next small block never used, the ring of free ones and its links; the same after it,
/// its answer, and the call it hands on.
#[derive(Default)]
struct Call {
    path: Vec<Bool>,
    before: [Option<Value>; 2],
    words: Words,
    after: [Option<Value>; 2],
    links: Words,
    answer: Option<Value>,
    large: Option<(&'static str, Value)>,
}

struct Door<'a> {
    heap: &'a Heap,
    ex: Ex,
}

impl Door<'_> {
    fn new(heap: &Heap) -> Door<'_> {
        let (at, global) = (heap.code.at, heap.global);
        let buddy = move |what: &'static str, answer: &'static [&'static str]| {
            move |ex: &mut Ex, mut s: State| {
                assert!(s.regs[A0].same(global + 0x10));
                s.notes.large = Some((what, s.regs[A1].clone()));
                let answer: Vec<Value> = answer.iter().map(|name| unknown(*name, 64).into()).collect();
                vec![back(ex, s, &answer)]
            }
        };
        let ex = stops(&heap.code)
            .replace(at.buddy_malloc, buddy("malloc", &["large"]))
            .replace(at.buddy_free, buddy("free", &[]));
        Door { heap, ex: ex.replace(at.memcpy, memcpy) }
    }

    /// What the global holds between two calls.
    fn fields(&self, [next, ring]: &[Option<Value>; 2]) -> Words {
        let (low, high) = self.heap.small;
        let fixed = [(0, 0), (8, 1), (0x40, 0), (0x48, 1), (0x50, low), (0x58, high)].map(|(o, v)| (o, v.into()));
        let moving = [(0x60, next), (0x68, ring)].map(|(o, v)| (o, v.clone().expect("a field")));
        fixed.into_iter().chain(moving).map(|(o, v)| (heap_at(self.heap.global + o), v)).collect()
    }

    fn call(&mut self, function: u64, arguments: &[Value], call: Call, what: &str) {
        let mut s = enter(function, [Value::from(self.heap.global)].into_iter().chain(arguments.iter().cloned()));
        s.path = call.path;
        self.fields(&call.before).iter().chain(&call.words).for_each(|(p, v)| s.store(p, v, 8));
        for s in self.ex.run(s) {
            returned(&s);
            for (p, v) in self.fields(&call.after).iter().chain(&call.links) {
                assert!(s.word(p).same(v), "{what}: {p:?} holds {:?}, not {v:?}", s.word(p));
            }
            let places = call.links.iter().chain(&call.words).flat_map(|(p, _)| (0..8).map(|j| p.plus(j)));
            let own = (0..0xb0).map(|o| heap_at(self.heap.global + o));
            let allowed: HashSet<Place> = places.chain(own).collect();
            for b in s.memory.keys().filter(|b| **b != Block::stack()) {
                assert!(s.written(b).iter().all(|o| allowed.contains(&b.at(*o))), "{what}: writes elsewhere");
            }
            assert!(call.answer.as_ref().is_none_or(|a| s.regs[A0].same(a)), "{what}: answer {:?}", s.regs[A0]);
            assert_eq!(s.notes.large, call.large, "{what}: which heap");
        }
        case(what);
    }

    fn check(&mut self) {
        let (alloc, dealloc) = (self.heap.code.at.alloc, self.heap.code.at.dealloc);
        let (low, high) = self.heap.small;
        let (n, align) = (Value::from(unknown("n", 64)), Value::from(unknown("align", 64)));
        let [any_next, any_ring, large, asked] =
            ["any_next", "any_ring", "large", "block"].map(|name| Some(unknown(name, 64).into()));
        let none = Some(Value::from(0));
        let (a, b, more) = (block("a"), block("b"), block("more"));
        let ring = Some(Value::from(&a));
        let new = [align.clone(), n.clone()];
        let small = || vec![n.term().bvule(LEAF)];
        let to_large = |what: &'static str, v: &Value| Some((what, v.clone()));

        for x in (self.heap.small_next..high).step_by(LEAF as usize) {
            let (before, after) = ([Some(x.into()), none.clone()], [Some((x + LEAF).into()), none.clone()]);
            self.call(
                alloc,
                &new,
                Call { path: small(), before, after, answer: Some(x.into()), ..Call::default() },
                "small, never used",
            );
        }
        let full = [Some(high.into()), none.clone()];
        let handed_on = Call {
            path: small(),
            before: full.clone(),
            after: full,
            answer: large.clone(),
            large: to_large("malloc", &n),
            ..Call::default()
        };
        self.call(alloc, &new, handed_on, "small heap full: large heap");
        let alone = vec![(a.clone(), (&a).into()), (a.plus(8), (&a).into())];
        let (before, after) = ([any_next.clone(), ring.clone()], [any_next.clone(), none.clone()]);
        let last = Call {
            path: small(),
            before: before.clone(),
            words: alone.clone(),
            after,
            answer: ring.clone(),
            ..Call::default()
        };
        self.call(alloc, &new, last, "small, last on the ring");
        for two in [true, false] {
            // the ring a, b (, more): b is handed out
            let after = if two { &a } else { &more };
            let mut words = vec![(a.clone(), Value::from(&b)), (b.clone(), after.into()), (b.plus(8), (&a).into())];
            if two {
                words.push((a.plus(8), (&b).into()));
            }
            let links = [(a.clone(), after), (after.plus(8), &a), (b.clone(), after), (b.plus(8), &a)]
                .map(|(p, v)| (p, v.into()))
                .into();
            let call = Call {
                path: small(),
                before: before.clone(),
                words,
                after: before.clone(),
                links,
                answer: Some((&b).into()),
                ..Call::default()
            };
            self.call(alloc, &new, call, "small, next on the ring");
        }
        for x in (low..high).step_by(LEAF as usize) {
            // every small block goes back to the small heap
            let old = [x.into(), align.clone(), n.clone()];
            let links = vec![(heap_at(x), x.into()), (heap_at(x + 8), x.into())];
            let (empty, one) = ([any_next.clone(), none.clone()], [any_next.clone(), Some(x.into())]);
            self.call(
                dealloc,
                &old,
                Call { before: empty, after: one, links, ..Call::default() },
                "small, back, alone",
            );
            for one in [true, false] {
                let after = if one { &a } else { &more };
                let mut words = vec![(a.clone(), Value::from(after))];
                if one {
                    words.push((a.plus(8), (&a).into()));
                }
                let links = vec![
                    (a.clone(), x.into()),
                    (after.plus(8), x.into()),
                    (heap_at(x), after.into()),
                    (heap_at(x + 8), (&a).into()),
                ];
                let call = Call { before: before.clone(), words, after: before.clone(), links, ..Call::default() };
                self.call(dealloc, &old, call, "small, back on the ring");
            }
        }
        let any = [any_next, any_ring];
        let asked = asked.unwrap();
        let outside = any_outside(&asked.term(), low, high);
        let call = Call {
            path: vec![outside],
            before: any.clone(),
            after: any.clone(),
            large: to_large("free", &asked),
            ..Call::default()
        };
        self.call(dealloc, &[asked, align.clone(), n.clone()], call, "large, back");
        let path = vec![n.term().bvugt(LEAF)];
        let call = Call {
            path,
            before: any.clone(),
            after: any,
            answer: large,
            large: to_large("malloc", &n),
            ..Call::default()
        };
        self.call(alloc, &new, call, "large");
    }
}

fn any_outside(v: &Bv, low: u64, high: u64) -> Bool {
    any(&[v.bvult(low), v.bvuge(high)])
}

/// The first ring of small blocks: four of them, one handed out by the first call.
fn check_first_ring(heap: &mut Heap) {
    let out = block("out");
    let s = enter(heap.code.at.fast_new, [(&out).into(), (heap.global + 0x70).into()]);
    let s = first(&mut heap.setting_up, &heap.code, s);
    let (low, high) = heap.small;
    let next = low + 4 * LEAF;
    assert!(
        (0..).zip([low, high, next, low]).all(|(i, v)| s.word(&out.plus(8 * i)).same(v)) && heap.small_next == next
    );
    let word = |at: u64| s.word(&heap_at(at)).known().expect("a known link");
    let mut ring = vec![low];
    while word(*ring.last().unwrap()) != low {
        let x = *ring.last().unwrap();
        assert!(word(word(x) + 8) == x && ring.len() < 4);
        ring.push(word(x));
    }
    assert!(word(low + 8) == *ring.last().unwrap() && ring.contains(&heap.first_small));
    ring.sort();
    assert_eq!(ring, [0, 1, 2, 3].map(|i| low + LEAF * i));
    case("first ring");
}

pub const PARTS: usize = 10;

/// `every`: look at every n-th block only, as a control does.
pub fn prove(files: &Files, script: Script, part: usize, parts: usize, every: usize) -> Vec<Statement> {
    check_model();
    let mut heap = Heap::new(files, script);
    heap.check_first_state();
    let mut runs = vec![];
    if part == 0 {
        check_first_ring(&mut heap);
        let mut door = Door::new(&heap);
        door.check();
        runs.push(door.ex);
    }
    let mut turns = Turns::new(heap);
    // 64 * 2^57 = 2^63 is above any size Rust asks for. The other parts only need the frame one run leaves.
    let levels: Vec<usize> = match (part, every) {
        (0, 1) => (0..58).collect(),
        (0, _) => vec![0, 1, 2, 5, 13, 14, 15, 57],
        _ => vec![0],
    };
    for want in levels {
        for k in want..if part == 0 { LEVELS } else { 1 } {
            turns.malloc_from_list(want, Some(k), false);
            turns.malloc_from_list(want, Some(k), true);
        }
        if part == 0 {
            turns.malloc_from_list(want, None, false);
        }
    }
    let corner = |(k, i): &Node| *k > 7 || [0, 1, 2, 3, 7, 8, 9].contains(i);
    let mine = turns.heap.blocks().into_iter().enumerate();
    for (_, node) in mine.filter(|(x, node)| x % parts == part && (x % every == 0 || corner(node))) {
        turns.moves(node);
    }
    let text = format!(
        "{script}: the set-up and each turn of malloc and free keep every block in use inside its heap, apart from all others and \
        from the allocator's own data, and at least as large as asked; null when nothing fits"
    );
    let runs = runs.iter().chain([&turns.ex, &turns.heap.setting_up]);
    vec![Statement::new(format!("allocator_{script}"), text).with(script, runs)]
}
