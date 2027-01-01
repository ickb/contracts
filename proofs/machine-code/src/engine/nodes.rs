//! The nodes of the trees behind the maps: how each script lays them out, and how a proof writes and reads one.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// Offsets within a node, and sizes.
#[derive(Clone, Copy)]
pub struct Layout {
    pub script: Script,
    /// Where the keys start, and the size of one.
    key: (i64, usize),
    /// The same for the values.
    value: (i64, usize),
    pub parent: i64,
    /// The place of a node among the children of its parent.
    pub slot: i64,
    pub length: i64,
    child: i64,
    /// The size of a leaf and of an inner node, and the alignment both ask for.
    pub leaf: u64,
    pub inner: u64,
    pub align: u64,
}

pub fn layout(script: Script) -> Layout {
    match script {
        Script::IckbLogic => Layout {
            script,
            key: (0x168, 8),
            value: (0, 32),
            parent: 0x160,
            slot: 0x1c0,
            length: 0x1c2,
            child: 0x1d0,
            leaf: 0x1d0,
            inner: 0x230,
            align: 16,
        },
        Script::LimitOrder => Layout {
            script,
            key: (0, 48),
            value: (0x210, 0x270),
            parent: 0x1ce0,
            slot: 0x1ce8,
            length: 0x1cea,
            child: 0x1cf0,
            leaf: 0x1cf0,
            inner: 0x1d50,
            align: 8,
        },
        Script::OwnedOwner => Layout {
            script,
            key: (0, 48),
            value: (0x210, 16),
            parent: 0x2c0,
            slot: 0x2c8,
            length: 0x2ca,
            child: 0x2d0,
            leaf: 0x2d0,
            inner: 0x330,
            align: 8,
        },
        Script::Xudt => panic!("has no map"),
    }
}

/// The most entries of a node.
pub const FULL: usize = 11;

/// A key and its value, as the cells of their bytes.
#[derive(Clone)]
pub struct Entry {
    pub key: Vec<Cell>,
    pub value: Vec<Cell>,
}

/// A part of a tree in order.
#[derive(Clone)]
pub enum Item {
    Entry(Entry),
    Tree(Block),
}

impl Item {
    fn same(&self, other: &Item) -> bool {
        match (self, other) {
            (Item::Entry(a), Item::Entry(b)) => same_cells(&a.key, &b.key) && same_cells(&a.value, &b.value),
            (Item::Tree(a), Item::Tree(b)) => a == b,
            _ => false,
        }
    }
}

pub fn same_items(a: &[Item], b: &[Item]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.same(b))
}

impl Layout {
    pub fn key_at(&self, node: &Block, i: usize) -> Place {
        node.at(self.key.0 + (self.key.1 * i) as i64)
    }

    pub fn value_at(&self, node: &Block, i: usize) -> Place {
        node.at(self.value.0 + (self.value.1 * i) as i64)
    }

    /// The address of value i of a node at this address.
    pub fn value_address(&self, node: &Block, i: &Bv) -> Bv {
        node.address() + self.value.0 + i * self.value.1 as u64
    }

    pub fn child_at(&self, node: &Block, i: usize) -> Place {
        node.at(self.child + 8 * i as i64)
    }

    /// The offsets of the link to the parent, which only a change of the parent touches.
    pub fn link(&self) -> BTreeSet<i64> {
        (self.parent..self.parent + 8).chain(self.slot..self.slot + 2).collect()
    }

    /// All other offsets of a node.
    pub fn body(&self, size: u64) -> BTreeSet<i64> {
        &(0..size as i64).collect() - &self.link()
    }

    pub fn value_size(&self) -> usize {
        self.value.1
    }

    /// The last 7 bytes of a MetaPoint are padding.
    pub fn used(&self, entry: &Entry) -> Entry {
        let used = if self.key.1 == 8 { 8 } else { 41 };
        Entry { key: entry.key[..used].to_vec(), value: entry.value.clone() }
    }

    /// An unknown entry. `facts` gets what the types of its fields allow.
    pub fn unknown_entry(&self, name: &str, facts: &mut Vec<Bool>) -> Entry {
        let key = if self.key.1 == 8 {
            cells_of(unknown(name, 64))
        } else {
            let tag = unknown(format!("{name}_tag"), 8);
            facts.push(tag.bvule(1)); // None or Some
            let rest = (9..48).map(|i| Cell::Term(unknown(format!("{name}_{i}"), 8)));
            cells_of(unknown(format!("{name}_index"), 64)).into_iter().chain([Cell::Term(tag)]).chain(rest).collect()
        };
        Entry { key, value: self.unknown_value(&format!("{name}_value"), facts) }
    }

    pub fn unknown_value(&self, name: &str, facts: &mut Vec<Bool>) -> Vec<Cell> {
        let words: Vec<Bv> = (0..self.value.1 / 8).map(|i| unknown(format!("{name}_{i}"), 64)).collect();
        if self.script == Script::LimitOrder {
            facts.push(words[0].bvule(2)); // the tag of the data of an order
        }
        words.iter().flat_map(cells_of).collect()
    }

    /// Writes a node with these entries, its children linked back to it.
    pub fn write<N: Clone + Default>(&self, s: &mut State<N>, node: &Block, entries: &[Entry], children: &[Block]) {
        s.store(&node.at(self.length), entries.len(), 2);
        for (i, e) in entries.iter().enumerate() {
            s.put(&self.key_at(node, i), e.key.iter().cloned());
            s.put(&self.value_at(node, i), e.value.iter().cloned());
        }
        for (i, child) in children.iter().enumerate() {
            s.store(&self.child_at(node, i), child.at(0), 8);
            s.store(&child.at(self.parent), node.at(0), 8);
            s.store(&child.at(self.slot), i, 2);
        }
    }

    /// The part of the tree a node holds, in order: [child] entry [child] entry ... [child].
    pub fn read<N: Clone + Default>(&self, s: &State<N>, node: &Block, inner: bool) -> Vec<Item> {
        let n = s.load(&node.at(self.length), 2, false).known().expect("a known length") as usize;
        assert!(n <= FULL, "length of a node");
        let mut items = vec![];
        for i in 0..=n {
            if inner {
                let Value::At(Place { block: child, offset: 0 }) = s.word(&self.child_at(node, i)) else {
                    panic!("a child")
                };
                let linked =
                    s.word(&child.at(self.parent)).same(node.at(0)) && s.load(&child.at(self.slot), 2, false).same(i);
                assert!(linked, "a child points back at its place");
                items.push(Item::Tree(child));
            }
            if i < n {
                let key = s.cells(&self.key_at(node, i), self.key.1);
                let value = s.cells(&self.value_at(node, i), self.value.1);
                items.push(Item::Entry(self.used(&Entry { key, value })));
            }
        }
        items
    }
}

/// The offsets of a block whose bytes aren't what they were.
pub fn changed<N: Clone + Default>(before: &State<N>, after: &State<N>, block: &Block) -> BTreeSet<i64> {
    let changed = |o: &i64| !after.cell(&block.at(*o)).same(&before.cell(&block.at(*o)));
    after.written(block).into_iter().filter(changed).collect()
}

/// Nothing but these offsets changed, besides the stack below the caller, and new blocks within their size.
pub fn only_changes<N: Clone + Default>(
    before: &State<N>,
    after: &State<N>,
    allowed: &BTreeMap<Block, BTreeSet<i64>>,
    new: &[(Block, u64)],
) {
    for block in after.memory.keys() {
        if *block == Block::stack() {
            assert!(after.written(block).iter().all(|o| *o < 0), "leaves the stack of the caller alone");
        } else if let Some((_, size)) = new.iter().find(|(b, _)| b == block) {
            assert!(after.written(block).iter().all(|o| (0..*size as i64).contains(o)), "within the new block");
        } else {
            let extra = &changed(before, after, block) - allowed.get(block).unwrap_or(&BTreeSet::new());
            assert!(extra.is_empty(), "changes {} at {extra:?}", block.name);
        }
    }
}
