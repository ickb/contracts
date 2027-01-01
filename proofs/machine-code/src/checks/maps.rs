//! The maps in ckb-vm, whole and with their own allocator: keys go in by `entry` + `or_insert`, values are written
//! where it says, the by-value iteration takes everything out again, all compared with Rust's own map. And the hash of
//! the token that cell_type_iter builds.
use super::functions::{hex, point_bytes, Point, ScriptData, OUT};
use super::random::Random;
use super::vm::{Engine, Run, Vm, STACK};
use super::Report;
use crate::claims::identity::{OWNER_FLAGS, XUDT_CODE_HASH};
use crate::claims::token_hash::ckb_hash;
use crate::engine::nodes::layout;
use crate::engine::{Block, Files, Place, Script, S, SCRIPTS};
use std::collections::BTreeMap;

const MAP: u64 = 0x3a_1000;
const KEY: u64 = 0x3a_2000;
const ENTRY: u64 = 0x3a_3000;
const DEFAULT: u64 = 0x3a_4000;
const ITER: u64 = 0x3a_5000;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Number(u64),
    Point(Point),
}

impl Key {
    fn bytes(&self) -> Vec<u8> {
        match self {
            Key::Number(v) => v.to_le_bytes().into(),
            Key::Point(p) => point_bytes(p)[..41].to_vec(),
        }
    }
}

/// n keys, some twice, in one of the orders that split nodes differently.
fn draw(r: &mut Random, script: Script, n: usize) -> Vec<Key> {
    let hashes = [r.hash(), r.hash(), r.hash(), [0; 32]];
    let mut keys: Vec<Key> = (0..n)
        .map(|_| {
            if script == Script::IckbLogic {
                return Key::Number(if r.one_in(2) { r.next() } else { r.below(4 * n as u64 + 1) });
            }
            let index = [r.between(-(n as i64), n as i64), r.below(1 << 32) as i64, r.between(-(1 << 31), 1 << 33)];
            Key::Point((r.one_in(2).then(|| r.pick(&hashes)), r.pick(&index)))
        })
        .collect();
    match r.below(5) {
        1 => keys.sort(),
        2 => {
            keys.sort();
            keys.reverse();
        }
        3 => {
            keys.sort();
            keys = keys.iter().step_by(2).chain(keys.iter().skip(1).step_by(2)).cloned().collect();
        }
        4 => keys.extend_from_within(..n / 3),
        _ => {}
    }
    keys
}

struct Maps<'a> {
    vm: &'a mut Vm,
    script: Script,
    saved: [u64; 12],
}

impl Maps<'_> {
    fn call(
        &mut self,
        f: u64,
        arguments: &[u64],
        writes: Vec<(u64, Vec<u8>)>,
        reads: Vec<(u64, usize)>,
    ) -> Result<(u64, Vec<Vec<u8>>), String> {
        let at = self.script.functions();
        let mut run = Run { writes, reads, ..Run::call(f, at.main, arguments) };
        run.stops.extend([at.panic, at.panic_fmt, at.out_of_memory]);
        S.iter().zip(self.saved).for_each(|(r, v)| run.regs[*r] = v);
        let end = self.vm.run(&run);
        if let Some(why) = end.stopped(at.main) {
            return Err(why);
        }
        if end.regs[2] != STACK || S.iter().zip(self.saved).any(|(r, v)| end.regs[*r] != v) {
            return Err("doesn't restore the saved registers".into());
        }
        Ok((end.regs[10], end.memory))
    }

    /// Fills one map with n keys and empties it again.
    fn round(&mut self, r: &mut Random, n: usize) -> Result<(), String> {
        let (at, l) = (self.script.functions(), layout(self.script));
        let size = l.value_size();
        // the tag of the data of an order is one of three
        let default = if self.script == Script::LimitOrder {
            [&[2u8, 0, 0, 0, 0, 0, 0, 0][..], &r.bytes(size - 8)].concat()
        } else {
            vec![0; size]
        };
        let (mut model, mut writes) = (BTreeMap::new(), vec![(MAP, vec![0; 24]), (DEFAULT, default.clone())]);
        let word = |bytes: &[u8]| u64::from_le_bytes(bytes[..8].try_into().unwrap());
        for (i, key) in draw(r, self.script, n).into_iter().enumerate() {
            writes.push((KEY, [key.bytes(), vec![0; 7]].concat()));
            let by = if let Key::Number(v) = key { v } else { KEY };
            self.call(at.map_entry, &[ENTRY, MAP, by], std::mem::take(&mut writes), vec![])?;
            let (place, _) = self.call(at.map_or_insert, &[ENTRY, DEFAULT], vec![], vec![])?;
            let there = self.vm.peek(vec![], vec![(place, size)]);
            if there[0] != *model.get(&key).unwrap_or(&default) {
                return Err(format!("key {i} of {n}: its place holds something else"));
            }
            let mut value = vec![0; size];
            value[0] = (i % 3) as u8;
            value[8..16].copy_from_slice(&(i as u64 + 1).to_le_bytes());
            writes.push((place, value.clone()));
            model.insert(key, value);
        }
        let map = self.vm.peek(std::mem::take(&mut writes), vec![(MAP, 24)]).remove(0);
        let (root, count) = (word(&map), word(&map[16..]));
        if count != model.len() as u64 {
            return Err(format!("count {count} for {} keys", model.len()));
        }
        let side = [(root != 0) as u64, 0, root, word(&map[8..])];
        let iter = [&side[..], &side, &[count]].concat().iter().flat_map(|v| v.to_le_bytes()).collect();
        writes.push((ITER, iter));
        let mut out = vec![];
        loop {
            let (_, found) =
                self.call(at.map_dying_next, &[OUT, ITER], std::mem::take(&mut writes), vec![(OUT, 24)])?;
            let (node, i) = (word(&found[0]), word(&found[0][16..]) as usize);
            if node == 0 {
                break;
            }
            if out.len() == model.len() {
                return Err("the iteration doesn't end".into());
            }
            // read before the next call frees the node
            let address = |p: Place| node + p.offset as u64;
            let (any, used) = (Block::new("node"), if self.script == Script::IckbLogic { 8 } else { 41 });
            let mut entry =
                self.vm.peek(vec![], vec![(address(l.key_at(&any, i)), used), (address(l.value_at(&any, i)), size)]);
            out.push((entry.remove(0), entry.remove(0)));
        }
        self.call(at.map_dying_next, &[OUT, ITER], vec![], vec![])?; // once more after the end
        let want: Vec<(Vec<u8>, Vec<u8>)> = model.into_iter().map(|(k, v)| (k.bytes(), v)).collect();
        if out != want {
            return Err(format!("{} entries out, {} in, or another order or value", out.len(), want.len()));
        }
        Ok(())
    }
}

/// Maps in one VM, so that a block lost or freed twice shows in a later one: how many keys went in, and what went
/// wrong.
pub fn some_maps(files: &Files, script: Script, count: usize, seed: u64) -> (usize, Result<(), String>) {
    let mut r = Random::new(seed, "maps");
    let mut vm = Vm::new(files.get(script), 1, true, Engine::Assembly);
    let largest = if script == Script::LimitOrder { 300 } else { 1500 };
    let mut keys = 0;
    for i in 0..count {
        let n = if i == 0 { largest } else { r.pick(&[1, 5, 11, 12, 13, 30, 70, 150, largest]) };
        keys += n;
        let saved = std::array::from_fn(|_| r.next());
        let result = Maps { vm: &mut vm, script, saved }.round(&mut r, n);
        if result.is_err() {
            return (keys, result);
        }
    }
    (keys, Ok(()))
}

/// The type hash of the token, from the deployed files alone.
fn token(files: &Files) -> ([u8; 32], [u8; 32]) {
    let of = |script: Script, args: Vec<u8>| ckb_hash(&ScriptData(ckb_hash(files.get(script)), 2, args).molecule());
    let logic = of(Script::IckbLogic, vec![]);
    (logic, of(Script::Xudt, [&logic[..], &OWNER_FLAGS].concat()))
}

pub fn check(files: &Files, count: usize) -> Report {
    let (mut text, mut wrong) = (String::from("keys in and out of maps, like Rust's own:"), vec![]);
    for script in SCRIPTS {
        let (keys, result) = some_maps(files, script, count, 1);
        text += &format!(" {script} {keys} keys in {count} maps,");
        wrong.extend(result.err().map(|e| format!("{script}: {e}")));
    }
    let (logic, token) = token(files);
    if hex(&ckb_hash(files.get(Script::Xudt))) != XUDT_CODE_HASH {
        wrong.push("another xUDT".into());
    }
    let at = Script::IckbLogic.functions();
    let mut run = Run::call(at.cell_type_iter, at.main, &[OUT, 1, KEY]);
    (run.writes, run.reads) = (vec![(KEY, logic.to_vec())], vec![(OUT, 80)]);
    let end = Vm::new(files.get(Script::IckbLogic), 1, true, Engine::Assembly).run(&run);
    if end.pc != at.main || end.memory[0][16..] != [logic, token].concat() {
        wrong.push(format!("the hash of the token: {:?}", end.memory));
    }
    text += &format!(" and iCKB Logic builds the type hash {}", hex(&token));
    Report::new(text, wrong)
}
