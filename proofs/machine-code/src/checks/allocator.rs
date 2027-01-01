//! The allocator in ckb-vm, through __rust_alloc and __rust_dealloc, against a list of the blocks in use: each inside
//! its heap, large enough, apart from all others, its content kept, and the heap whole again once all is freed.
use super::random::Random;
use super::vm::{Engine, Run, Vm};
use super::Report;
use crate::engine::nodes::layout;
use crate::engine::{Files, Script, SCRIPTS};

/// (alignment, size) of what the scripts ask for besides the nodes of their maps.
const SIZES: [(u64, u64); 14] = [
    (1, 1),
    (1, 4),
    (1, 20),
    (1, 32),
    (1, 36),
    (1, 53),
    (1, 57),
    (1, 64),
    (1, 65),
    (1, 89),
    (1, 256),
    (1, 300),
    (8, 24),
    (8, 48),
];

#[derive(Default, Debug)]
pub struct Seen {
    blocks: usize,
    most: usize,
    null: usize,
    unaligned: usize,
}

struct InUse {
    at: u64,
    content: Vec<u8>,
}

struct Calls {
    vm: Vm,
    script: Script,
    writes: Vec<(u64, Vec<u8>)>,
}

impl Calls {
    fn call(&mut self, f: u64, arguments: &[u64]) -> Result<u64, String> {
        let run =
            Run { writes: std::mem::take(&mut self.writes), ..Run::call(f, self.script.functions().main, arguments) };
        let end = self.vm.run(&run);
        if let Some(why) = end.stopped(run.stops[0]) {
            return Err(why);
        }
        Ok(end.regs[10])
    }

    fn alloc(&mut self, align: u64, size: u64) -> Result<u64, String> {
        self.call(self.script.functions().rust_alloc, &[size, align])
    }

    fn free(&mut self, block: InUse) -> Result<(), String> {
        let (at, size) = (block.at, block.content.len());
        if self.vm.peek(std::mem::take(&mut self.writes), vec![(at, size)])[0] != block.content {
            return Err(format!("the content of {at:#x} changed"));
        }
        self.call(self.script.functions().rust_dealloc, &[at, size as u64, 1]).map(|_| ())
    }
}

pub fn random_calls(files: &Files, script: Script, count: usize, seed: u64) -> (Seen, Result<(), String>) {
    let mut seen = Seen::default();
    let result = make_calls(files, script, count, seed, &mut seen);
    (seen, result)
}

fn make_calls(files: &Files, script: Script, count: usize, seed: u64, seen: &mut Seen) -> Result<(), String> {
    // the large heap, and the small one behind it
    let low = [0x1f1f2, 0x1a20a, 0x18982][script as usize];
    let (middle, high) = (low + 0x81000, low + 0x82000);
    let (mut r, l) = (Random::new(seed, "calls"), layout(script));
    let mut calls = Calls { vm: Vm::new(files.get(script), 1, true, Engine::Assembly), script, writes: vec![] };
    let (mut used, mut grow): (Vec<InUse>, u64) = (vec![], 60);
    for i in 0..count {
        if i % 500 == 0 {
            grow = r.pick(&[45, 60, 95]);
        }
        if !used.is_empty() && r.below(100) >= grow {
            let block = used.swap_remove(r.below(used.len() as u64) as usize);
            calls.free(block)?;
            continue;
        }
        let any = 1 + r.below(600_000);
        let (align, size) = match r.below(100) {
            0..3 => (1, r.pick(&[any, 262_144, 262_145, 1 << 40])),
            3..50 => r.pick(&SIZES),
            _ => (8, r.pick(&[l.leaf, l.inner])),
        };
        let at = calls.alloc(align, size)?;
        if at == 0 {
            seen.null += 1;
            continue;
        }
        let end = if at < middle { middle } else { high };
        let small_or_aligned = size <= 64 || at < middle && at % 64 == 0;
        if at < low || at + size > end || !small_or_aligned {
            return Err(format!("{size} bytes at {at:#x}"));
        }
        if used.iter().any(|b| at < b.at + b.content.len() as u64 && b.at < at + size) {
            return Err(format!("{size} bytes at {at:#x} overlap a block in use"));
        }
        let content = r.bytes(size as usize);
        calls.writes.push((at, content.clone()));
        used.push(InUse { at, content });
        seen.blocks += 1;
        seen.most = seen.most.max(used.len());
        seen.unaligned += (at % align != 0) as usize;
    }
    used.into_iter().try_for_each(|block| calls.free(block))?;
    if calls.alloc(1, 262_144)? == 0 {
        return Err("the heap doesn't grow back together".into());
    }
    Ok(())
}

pub fn check(files: &Files, count: usize) -> Report {
    let (mut text, mut wrong) =
        (format!("{count} random calls of the allocator per script, all blocks apart and intact:"), vec![]);
    for script in SCRIPTS {
        let (Seen { blocks, most, null, unaligned }, result) = random_calls(files, script, count, 1);
        text += &format!(" {script} {blocks} blocks, up to {most} at once, {null} times null, {unaligned} small ones not aligned as asked;");
        wrong.extend(result.err().map(|e| format!("{script}: {e}")));
    }
    Report::new(text, wrong)
}
