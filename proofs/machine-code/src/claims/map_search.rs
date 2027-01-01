//! BTreeMap::entry: the search for a key, one key of one node at a time, in nodes of up to 11 keys at any height.
//!
//! iCKB Logic orders its u64 keys as numbers. A MetaPoint is ordered by its transaction hash, None before Some and then
//! by the 32 bytes in order, and then by its signed 64-bit index.
use crate::engine::nodes::{layout, Layout, FULL};
use crate::engine::*;

fn child(i: usize) -> Block {
    Block::new(format!("child{i}"))
}

fn same_registers(a: &State, b: &State, registers: &[usize]) -> bool {
    registers.iter().all(|r| a.regs[*r].same(&b.regs[*r]))
}

struct Blocks {
    out: Place,
    map: Place,
    node: Place,
    height: Bv,
}

fn blocks() -> Blocks {
    let [out, map, node] = ["out", "map", "node"].map(|name| Block::new(name).at(0));
    Blocks { out, map, node, height: unknown("height", 64) }
}

/// iCKB Logic: BTreeMap<u64, _>.
fn prove_u64(files: &Files) -> Statement {
    // a node, one of its keys
    const NODE: u64 = 0x14122;
    const KEY: u64 = 0x14130;
    const FIXED: [usize; 6] = [A0, A1, A2, T0, A6, T1];
    const AT_KEY: [usize; 10] = [A0, A1, A2, T0, A6, T1, A7, A5, A3, T2];
    let (code, l) = (Code::new(files, Script::IckbLogic), layout(Script::IckbLogic));
    let mut ex = code.exec::<()>().stop_at([NODE, KEY]);
    let Blocks { out, map, node, height } = blocks();
    let (key, theirs) = (unknown("key", 64), unknown("theirs", 64));
    // at key i of a node with n keys, all before it being smaller than ours
    let at_key = |i: usize, n: usize| {
        let mut s: State = enter(KEY, [(&out).into(), (&map).into(), (&key).into()]);
        let known = [
            (T0, (&node).into()),
            (A6, (&height).into()),
            (T1, 1.into()),
            (A7, n.into()),
            (A5, l.key_at(&node.block, i).into()),
        ];
        for (r, v) in known.into_iter().chain([(A3, (8 * (n - i)).into()), (T2, (i as i64 - 1).into())]) {
            s.regs[r] = v;
        }
        s.store(&node.plus(l.length), n, 2);
        s.store(&l.key_at(&node.block, i), &theirs, 8);
        s.store(&l.child_at(&node.block, i), child(i).at(0), 8);
        s
    };

    for root in [Value::from(0), (&node).into()] {
        let mut s = enter(code.at.map_entry, [(&out).into(), (&map).into(), (&key).into()]);
        s.store_words(&map, [&root, &(&height).into()]);
        let e = ex.run_to_one(s);
        if root.same(0) {
            returned_writing(&e, &[&out.block, &map.block]);
            assert!(
                e.word(&out).same(&map) && e.word(&out.plus(8)).same(&key) && e.word(&out.plus(16)).same(0),
                "an empty map"
            );
        } else {
            assert!(e.pc == NODE && same_registers(&e, &at_key(0, 0), &FIXED), "to the root");
        }
    }
    for n in 0..=FULL {
        let mut s = at_key(0, n);
        s.pc = NODE;
        for r in [A5, A3, A7, T2] {
            s.regs[r] = unknown(format!("any_x{r}"), 64).into();
        }
        let e = ex.run_to_one(s);
        assert!(e.pc == KEY && same_registers(&e, &at_key(0, n), &AT_KEY), "a node starts at key 0");
        for i in 0..=n {
            let before = if i < n { key.bvult(&theirs) } else { Bool::from_bool(true) };
            for e in ex.run(at_key(i, n)) {
                assert!(S.iter().all(|r| e.regs[*r] == saved(*r)));
                let word = |o: i64| e.word(&out.plus(o));
                if e.pc == KEY {
                    assert!(i < n && same_registers(&e, &at_key(i + 1, n), &AT_KEY));
                    holds(&key.bvugt(&theirs), &e.path, "ours is larger: next key");
                } else if e.pc == NODE {
                    assert!(e.regs[T0].same(child(i).at(0)) && same_registers(&e, &at_key(i, n), &[A0, A1, A2, T1]));
                    let down = [before.clone(), height.eq(0).not(), e.regs[A6].eq(&height - 1u64)];
                    holds(&all(&down), &e.path, "down into child i");
                } else {
                    returned_writing(&e, &[&out.block, &node.block]);
                    if word(0).same(0) {
                        // there: leaf, height, index, map
                        assert!(i < n && word(8).same(&node) && word(0x20).same(&map) && word(0x18).same(i));
                        holds(&all(&[theirs.eq(&key), word(0x10).eq(&height)]), &e.path, "found");
                    } else {
                        // not there: map, key, leaf, 0, index
                        assert!(word(0).same(&map) && word(0x10).same(&node) && word(0x20).same(i));
                        holds(&all(&[before.clone(), height.eq(0), word(8).eq(&key)]), &e.path, "not in this leaf");
                    }
                }
            }
        }
    }
    let text = "the map of iCKB Logic: skips the keys below ours by all 64 bits, finds key i only if equal, else goes \
        down into child i or stops at the leaf";
    Statement::new("u64_search", text).with(code.script, [&ex])
}

/// Where the loop heads of a script are, and which register holds the tag of our key and which the index before this
/// one.
struct Site {
    node: u64,
    key: u64,
    tag: usize,
    previous: usize,
    /// The nodes of Limit Order are large: its node head expects part of the offset of the length in a0.
    a0: Option<u64>,
}

struct MetaPoint {
    index: Bv,
    tag: Bv,
    hash: Vec<Bv>,
}

impl MetaPoint {
    fn unknown(who: &str) -> MetaPoint {
        let hash = (0..32).map(|i| unknown(format!("{who}hash{i}"), 8)).collect();
        MetaPoint { index: unknown(format!("{who}index"), 64), tag: unknown(format!("{who}tag"), 8), hash }
    }

    fn put(&self, s: &mut State, p: &Place) {
        s.store(p, &self.index, 8);
        s.put_bytes(&p.plus(8), std::slice::from_ref(&self.tag));
        s.put_bytes(&p.plus(9), &self.hash);
    }
}

fn prove_metapoint(files: &Files, script: Script, site: Site) -> Statement {
    let (code, l): (Code, Layout) = (Code::new(files, script), layout(script));
    let mut ex = code.exec_with_c::<()>().stop_at([site.node, site.key]);
    let Blocks { out, map, node, height } = blocks();
    let (ours, theirs, our_key) = (MetaPoint::unknown(""), MetaPoint::unknown("their_"), Block::new("ours").at(0));
    let both = |tag: u64| all(&[ours.tag.eq(tag), theirs.tag.eq(tag)]);
    let (our_hash, their_hash) = (big_endian(&ours.hash), big_endian(&theirs.hash));
    let same_hash = any(&[both(0), all(&[both(1), our_hash.eq(&their_hash)])]);
    let equal = all(&[same_hash.clone(), ours.index.eq(&theirs.index)]);
    let less = any(&[
        ours.tag.bvult(&theirs.tag),
        all(&[both(1), our_hash.bvult(&their_hash)]),
        all(&[same_hash, ours.index.bvslt(&theirs.index)]),
    ]);
    let known = vec![ours.tag.bvule(1), theirs.tag.bvule(1)];
    let frame = |o: i64| Block::stack().at(o - 0x80);
    let at_node = [SP, S4, S5, S6, S7, S8, site.tag];
    let at_any_key = [&at_node[..], &[S0, S2, S9, S10, site.previous]].concat();

    // at key i of a node with n keys
    let at_key = |i: usize, n: usize| {
        let mut s = State::new(site.key);
        s.path = known.clone();
        let entry = node.plus(0x30 * i as i64);
        let places =
            [(SP, frame(0)), (S4, out.clone()), (S5, our_key.plus(9)), (S7, node.clone()), (S0, entry.plus(9))];
        places.into_iter().for_each(|(r, p)| s.regs[r] = p.into());
        let terms = [(S6, height.clone()), (S8, ours.index.clone()), (site.tag, wide(&ours.tag, 64))];
        terms.into_iter().for_each(|(r, v)| s.regs[r] = v.into());
        let numbers = [(S9, n as i64), (S10, i as i64), (S2, 0x30 * (n - i) as i64), (site.previous, i as i64 - 1)];
        numbers.into_iter().for_each(|(r, v)| s.regs[r] = v.into());
        for (k, r) in (0..).zip(S) {
            s.store(&frame(0x70 - 8 * k), saved(r), 8);
        }
        s.store(&frame(0x78), RETURN, 8);
        s.store_words(&frame(8), [&our_key, &map]);
        ours.put(&mut s, &our_key);
        theirs.put(&mut s, &entry);
        s.store(&node.plus(l.length), n, 2);
        s.store(&l.child_at(&node.block, i), child(i).at(0), 8);
        s
    };
    let not_there = |e: &State, leaf: Option<usize>| {
        returned(e);
        let bytes: Vec<Bv> = ours.hash.iter().rev().cloned().collect();
        let key = bytes.into_iter().reduce(|a, b| a.concat(b)).unwrap().concat(&ours.tag).concat(&ours.index);
        holds(&e.number(&out, 41).eq(key), &e.path, "our key, handed on");
        let word = |o: i64| e.word(&out.plus(o));
        assert!(word(0x30).same(&map));
        match leaf {
            Some(i) => assert!(word(0x38).same(&node) && word(0x40).same(0) && word(0x48).same(i)),
            None => assert!(word(0x38).same(0)),
        }
    };

    for root in [Value::from(0), (&node).into()] {
        let mut s = enter(code.at.map_entry, [(&out).into(), (&map).into(), (&our_key).into()]);
        s.path = known.clone();
        ours.put(&mut s, &our_key);
        s.store_words(&map, [&root, &(&height).into()]);
        let e = ex.run_to_one(s);
        if root.same(0) {
            not_there(&e, None);
            continue;
        }
        assert!(
            e.pc == site.node
                && site.a0.is_none_or(|a0| e.regs[A0].same(a0))
                && same_registers(&e, &at_key(0, 0), &at_node)
        );
        assert!(e.word(&frame(0x10)).same(&map) && e.word(&frame(8)).same(&our_key));
    }
    for n in 0..=FULL {
        let mut s = at_key(0, n);
        s.pc = site.node;
        for r in [S0, S2, S9, S10, site.previous] {
            s.regs[r] = unknown(format!("any_x{r}"), 64).into();
        }
        s.regs[A0] = site.a0.map_or_else(|| unknown("any_a0", 64).into(), Value::from);
        let e = ex.run_to_one(s);
        assert!(e.pc == site.key && same_registers(&e, &at_key(0, n), &at_any_key), "a node starts at key 0");
        for i in 0..=n {
            for e in ex.run(at_key(i, n)) {
                let word = |o: i64| e.word(&out.plus(o));
                if e.pc == site.key {
                    assert!(i < n && same_registers(&e, &at_key(i + 1, n), &at_any_key));
                    holds(&all(&[less.not(), equal.not()]), &e.path, "ours is larger: next key");
                    continue;
                }
                if e.pc == RETURN && i < n && e.load(&out.plus(8), 1, false).same(2) {
                    returned(&e);
                    holds(&equal, &e.path, "found");
                    assert!(
                        word(0x10).same(&node)
                            && word(0x20).same(i)
                            && word(0x28).same(&map)
                            && word(0x18).same(&height)
                    );
                    continue;
                }
                if i < n {
                    holds(&less, &e.path, "ours is smaller: stop here");
                }
                if e.pc == site.node {
                    assert!(site.a0.is_none_or(|a0| e.regs[A0].same(a0)) && e.regs[S7].same(child(i).at(0)));
                    assert!(same_registers(&e, &at_key(i, n), &[SP, S4, S5, S8, site.tag]));
                    let down = [height.eq(0).not(), e.regs[S6].eq(&height - 1u64)];
                    holds(&all(&down), &e.path, "down into child i");
                } else {
                    holds(&height.eq(0), &e.path, "a leaf");
                    not_there(&e, Some(i));
                }
            }
        }
    }
    let text = format!(
        "the map of {script}: the order is None before Some, then all 32 bytes of the hash, then the signed index; finds key i \
        only if all three are equal, else goes down into child i or stops at the leaf"
    );
    Statement::new(format!("metapoint_search_{script}"), text).with(script, [&ex])
}

pub fn prove(files: &Files) -> Vec<Statement> {
    let limit_order = Site { node: 0x1297e, key: 0x12994, tag: S1, previous: S11, a0: Some(0x2000) };
    let owned_owner = Site { node: 0x128dc, key: 0x128f0, tag: S11, previous: S1, a0: None };
    vec![
        prove_u64(files),
        prove_metapoint(files, Script::LimitOrder, limit_order),
        prove_metapoint(files, Script::OwnedOwner, owned_owner),
    ]
}
