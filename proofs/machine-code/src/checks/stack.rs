//! Does the stack stay clear of the heap? For each script: the most stack it can use, worked out from its bytes
//! (engine/stack.rs), against the room between `sp` at the start and the end of `.bss`, where its heap ends.
//!
//! Then from the other side: the run of the test suite that goes deepest, repeated in ckb-vm. It has to go as deep as
//! recorded, not deeper than the bound, and through no instruction the bound knows nothing of.
use super::stack_trace::{deepest_run, Deepest};
use super::vm::{Vm, ENGINES};
use super::Report;
use crate::engine::stack::Stack;
use crate::engine::*;
use std::collections::BTreeSet;

const VERSIONS: [u32; 2] = [1, 2];

fn entry(file: &[u8]) -> u64 {
    u64::from_le_bytes(file[24..32].try_into().unwrap())
}

/// Where the memory ends that the script was given: its code, its data, and `.bss` with the heap in it.
fn end_of_data(elf: &Elf) -> u64 {
    elf.segments.iter().map(|s| s.start + s.size).max().unwrap()
}

/// A run in ckb-vm.
#[derive(Default)]
struct Traced {
    start: u64,
    lowest: u64,
    /// Without those that ckb-vm runs as a part of the one before.
    ran: BTreeSet<u64>,
}

/// The same run at both VM versions and in both engines, which have to agree, and its exit code.
fn traced(file: &[u8], run: &Deepest) -> Result<(Traced, Result<i8, String>), String> {
    let (mut all, mut ends) = (Traced::default(), vec![]);
    for (version, engine) in VERSIONS.iter().flat_map(|version| ENGINES.map(|engine| (*version, engine))) {
        let (mut start, mut lowest) = (None, u64::MAX);
        let end = Vm::new(file, version, true, engine).whole(&run.answers, |at, sp| {
            all.ran.insert(at);
            start.get_or_insert(sp);
            lowest = lowest.min(sp);
        });
        (all.start, all.lowest) = (start.unwrap(), lowest);
        ends.push((start, lowest, end));
    }
    let (_, _, end) = ends[0].clone();
    if ends.iter().all(|other| *other == ends[0]) {
        Ok((all, end))
    } else {
        Err(format!("the VM versions or engines differ: {ends:x?}"))
    }
}

/// The bound, or why it can't be had or is too much for this room.
fn bound(file: &[u8], start: u64) -> Result<(Stack, u64, u64), String> {
    let (elf, entry) = (Elf::new(file), entry(file));
    let stack = Stack::of(&elf, entry)?;
    let need = stack.functions[&entry].depth;
    match start.checked_sub(end_of_data(&elf)) {
        Some(room) if need <= room => Ok((stack, need, room)),
        room => Err(format!("{need} bytes of stack don't fit in the room of {}", room.unwrap_or(0))),
    }
}

/// Every function that can be called, and those of the deepest calls. The entry point isn't one.
pub fn functions(files: &Files, script: Script) -> (Vec<u64>, Vec<u64>) {
    let file = files.get(script);
    let stack = Stack::of(&Elf::new(file), entry(file)).expect("a bound");
    let called = stack.functions.keys().copied().filter(|at| *at != entry(file));
    (called.collect(), stack.deepest(entry(file)).into_iter().map(|(at, _)| at).collect())
}

pub fn check(files: &Files, script: Script) -> Report {
    let (file, run) = (files.get(script), deepest_run(script));
    let (traced, end) = match traced(file, &run) {
        Ok(traced) => traced,
        Err(why) => return Report::new(script.to_string(), vec![why]),
    };
    let (stack, need, room) = match bound(file, traced.start) {
        Ok(found) => found,
        Err(why) => return Report::new(script.to_string(), vec![why]),
    };
    let (depth, mut wrong) = (traced.start - traced.lowest, vec![]);
    if depth != run.depth {
        wrong.push(format!("the recorded run goes {depth} bytes deep, not {}", run.depth));
    }
    if depth > need {
        wrong.push(format!("a run goes {depth} bytes deep, past the bound of {need}"));
    }
    if let Err(why) = end {
        wrong.push(format!("the recorded run doesn't end: {why}"));
    }
    wrong.extend(traced.ran.difference(&stack.reached).map(|at| format!("{at:#x} ran, unknown to the bound")));

    let names = script.named_functions();
    let name = |at: u64| names.iter().find(|(_, f)| *f == at).map_or(String::new(), |(name, _)| format!(" {name}"));
    let calls = stack.deepest(entry(file));
    let missed = calls.iter().find(|(at, _)| !traced.ran.contains(at));
    let missed = missed.map_or(String::new(), |(at, _)| format!(", without getting to {at:x}{}", name(*at)));
    let chain: Vec<String> = calls.iter().map(|(at, own)| format!("{at:x}{} {own}", name(*at))).collect();
    let tables = stack.tables.iter().map(|(at, targets)| format!("{at:#x} to one of {targets:x?}"));
    let text = format!(
        "{script} uses at most {need} bytes of stack\n  \
         room: {room} bytes, from {:#x} down to the end of .bss at {:#x}, {} times as much\n  \
         deepest calls, with the bytes of each: {}\n  \
         {} functions with {} instructions can run, none calls itself; jumps through a table: {}\n  \
         deepest run of the test suite: {depth} bytes, sp down to {:#x}, {} below the bound{missed}",
        traced.start,
        traced.start - room,
        room / need,
        chain.join(" > "),
        stack.functions.len(),
        stack.reached.len(),
        tables.collect::<Vec<_>>().join(", "),
        traced.lowest,
        need.saturating_sub(depth),
    );
    Report::new(text, wrong)
}

// --- does it notice a wrong script? ----------------------------------------------------------------------------------

/// A change to limit_order, which the check has to refuse for this reason.
struct Control {
    at: u64,
    bytes: (&'static [u8], &'static [u8]),
    what: &'static str,
    /// None: it still fits.
    refused: Option<&'static str>,
    /// In ckb-vm the stack runs into the heap.
    hits_heap: bool,
}

/// `_start` puts `sp` lower before it calls `main`: lui t0, n; add sp, sp, t0. The arguments it gives up are unused.
const START: &[u8] = &[0x02, 0x45, 0x2c, 0x00, 0x01, 0x46];
const CONTROLS: [Control; 9] = [
    Control {
        at: 0x12908,
        bytes: (START, &[0xb7, 0xd2, 0xc9, 0xff, 0x16, 0x91]),
        what: "a frame of 0x363000 bytes",
        refused: Some("don't fit"),
        hits_heap: true,
    },
    Control {
        at: 0x12908,
        bytes: (START, &[0xb7, 0xe2, 0xc9, 0xff, 0x16, 0x91]),
        what: "a frame of 0x362000 bytes, the most whole pages that leave enough",
        refused: None,
        hits_heap: false,
    },
    Control {
        at: 0x135ea,
        bytes: (&[0x97, 0x40, 0x00, 0x00, 0xe7, 0x80, 0x60, 0xd4], &[0x97, 0x00, 0x00, 0x00, 0xe7, 0x80, 0xe0, 0xfd]),
        what: "a new map node calls itself instead of the allocator",
        refused: Some("recursion: 0x135c8 calls 0x135c8"),
        hits_heap: true,
    },
    Control {
        at: 0x135ea,
        bytes: (&[0x97, 0x40, 0x00, 0x00, 0xe7, 0x80, 0x60, 0xd4], &[0x97, 0xf0, 0xff, 0xff, 0xe7, 0x80, 0x60, 0x68]),
        what: "a new map node calls the insertion that made it",
        refused: Some("recursion: 0x12c70 calls 0x135c8 calls 0x12c70"),
        hits_heap: true,
    },
    Control {
        at: 0x13608,
        bytes: (&[0x05, 0x61], &[0x45, 0x61]),
        what: "addi sp, sp, 32 to 48: a frame given back too large",
        refused: Some("a return with sp off by 16"),
        hits_heap: false,
    },
    Control {
        at: 0x135c8,
        bytes: (&[0x01, 0x11], &[0x2a, 0x91]),
        what: "addi sp, sp, -32 to add sp, sp, a0: a frame of an unknown size",
        refused: Some("sp changed by an unknown number"),
        hits_heap: false,
    },
    Control {
        at: 0x135cc,
        bytes: (&[0x22, 0xe8], &[0x22, 0xec]),
        what: "sd s0, 16(sp) to 24(sp): over the return address",
        refused: Some("a jump to an unknown place"),
        hits_heap: false,
    },
    Control {
        at: 0x12a76,
        bytes: (&[0xa2, 0xe8], &[0x22, 0xe5]),
        what: "sd s0, 80(sp) to 136(sp): over the return address of the caller",
        refused: Some("a store into the frame of the caller"),
        hits_heap: false,
    },
    Control {
        at: 0x137d8,
        bytes: (&[0x32, 0x95], &[0x2a, 0x85]),
        what: "add a0, a0, a2 to mv a0, a0: a jump through a table that isn't there",
        refused: Some("a jump to an unknown place"),
        hits_heap: false,
    },
];

pub fn check_controls(files: &Files) -> Report {
    let (script, mut text, mut wrong) = (Script::LimitOrder, vec![], vec![]);
    let (deployed, run) = (files.get(script), deepest_run(script));
    let sp = match traced(deployed, &run) {
        Ok((traced, _)) => traced.start,
        Err(why) => return Report::new(script.to_string(), vec![why]),
    };
    let code = Elf::new(deployed);
    let code = code.code();
    let start = deployed.windows(code.data.len()).position(|w| w == code.data).unwrap();
    for c in &CONTROLS {
        let mut file = deployed.to_vec();
        let place = start + (c.at - code.start) as usize;
        let place = &mut file[place..place + c.bytes.0.len()];
        assert_eq!(place, c.bytes.0, "the deployed bytes at {:#x}", c.at);
        place.copy_from_slice(c.bytes.1);

        let found = match bound(&file, sp) {
            Ok((_, need, room)) => format!("{need} bytes fit in {room}"),
            Err(why) => why,
        };
        text.push(format!("{script} {:#x}, {}: {found}", c.at, c.what));
        if !found.contains(c.refused.unwrap_or("fit in")) {
            wrong.push(format!("{}: {found}", c.what));
        }
        match traced(&file, &run) {
            Ok((traced, exit)) => {
                let (lowest, end) = (traced.lowest, end_of_data(&Elf::new(&file)));
                text.push(format!("  in ckb-vm: sp down to {lowest:#x}, .bss ends at {end:#x}, {exit:?}"));
                if (lowest < end) != c.hits_heap {
                    wrong.push(format!("{}: sp down to {lowest:#x} in ckb-vm", c.what));
                }
            }
            Err(why) => text.push(format!("  in ckb-vm: {why}")),
        }
    }
    Report::new(text.join("\n  "), wrong)
}
