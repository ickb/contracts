//! The executor against ckb-vm, one instruction at a time: every distinct instruction of a script runs in the executor
//! with unknown values, which are then filled in, and with known ones, and in both engines of ckb-vm, from random and
//! extreme states.
use super::random::Random;
use super::vm::{Run, Vm, ENGINES};
use super::Report;
use crate::engine::decode::{Condition, Op};
use crate::engine::*;
use std::collections::BTreeMap;

const FREE_MEMORY: u64 = 0x20_0000;
const TRIALS: usize = 6;

/// A value with the unknowns filled in.
fn filled(v: &Bv, known: &[(Bv, Bv)]) -> u64 {
    v.substitute(&known.iter().map(|(from, to)| (from, to)).collect::<Vec<_>>()).simplify().as_u64().unwrap()
}

pub fn check(files: &Files, script: Script, part: usize, parts: usize) -> Report {
    let code = Code::new(files, script);
    let segment = code.elf.code();
    let (mut distinct, mut wrong) = (BTreeMap::new(), vec![]);
    for (at, i) in code.elf.instructions() {
        let o = (at - segment.start) as usize;
        let bytes = &segment.data[o..o + i.length as usize];
        match i.op {
            // only the padding behind a call that doesn't return is no instruction
            Op::Unknown if bytes != [0, 0] => wrong.push(format!("{at:#x}: an instruction the executor doesn't know")),
            // a jump to itself never comes back
            Op::Unknown | Op::Ecall => {}
            Op::Jal if i.imm == 0 => {}
            _ => drop(distinct.entry(bytes).or_insert(at)),
        }
    }
    let mut vms = ENGINES.map(|engine| Vm::new(files.get(script), 1, false, engine));
    let (mut random, mut ex) = (Random::new(part as u64, "executor"), code.exec::<()>());
    let (memory, unknown) = (Block::new("m"), State::<()>::new(0).regs);
    let (mut steps, mut count) = (0, 0);
    for at in distinct.into_values().skip(part).step_by(parts) {
        count += 1;
        let i = code.elf.instruction(at);
        let in_memory = matches!(i.op, Op::Load { .. } | Op::Store { .. });
        let start = |regs: [Value; 32]| {
            let mut s = State::<()>::new(at);
            s.regs = regs;
            if in_memory {
                s.regs[i.rs1] = memory.at(-i.imm).into();
            }
            s
        };
        let mut step = |s: State<()>| {
            let (mut s, mut open) = (s, vec![]);
            if ex.step(&mut s, &mut open) {
                open.push(s);
            }
            open
        };
        // a jump through a register needs a known target
        let from_unknown = if i.op == Op::Jalr { vec![] } else { step(start(unknown.clone())) };
        for _ in 0..TRIALS {
            let mut values: [u64; 32] = std::array::from_fn(|r| if r == 0 { 0 } else { random.edge() });
            if matches!(i.op, Op::Branch(Condition::Eq | Condition::Ne)) && random.one_in(2) && i.rs1 * i.rs2 != 0 {
                values[i.rs2] = values[i.rs1];
            }
            if i.op == Op::Jalr {
                let target = segment.start + 2 * random.below(segment.data.len() as u64 / 2 - 8);
                values[i.rs1] = target.wrapping_sub(i.imm as u64);
            }
            let (base, content) = (FREE_MEMORY + random.below(4096), random.bytes(8));
            if in_memory {
                values[i.rs1] = base.wrapping_sub(i.imm as u64);
            }
            let mut known = vec![(memory.address(), number(base as u128, 64))];
            known.extend((0..8).map(|o| (memory.untouched(o), number(content[o as usize] as u128, 8))));
            known.extend((1..32).map(|r| (unknown[r].term(), number(values[r] as u128, 64))));
            let mut s = start(values.map(Value::Known));
            s.put(&memory.at(0), content.iter().copied().map(Cell::Byte));
            let mut ends = step(s);
            assert_eq!(ends.len(), 1, "one path with known values");
            if i.op != Op::Jalr {
                let taken = from_unknown.iter().filter(|s| {
                    s.path.iter().all(|c| {
                        let substitutions: Vec<_> = known.iter().map(|(from, to)| (from, to)).collect();
                        is_true(&c.substitute(&substitutions))
                    })
                });
                ends.extend(taken.cloned());
                assert_eq!(ends.len(), 2, "one path for each input");
            }
            let run = Run {
                pc: at,
                regs: values,
                writes: vec![(base, content)],
                reads: vec![(base, 8)],
                steps: 1,
                ..Default::default()
            };
            for vm in &mut vms {
                let end = vm.run(&run);
                steps += 1;
                for s in &ends {
                    let regs: [u64; 32] =
                        std::array::from_fn(|r| s.regs[r].known().unwrap_or_else(|| filled(&s.regs[r].term(), &known)));
                    let memory = filled(&s.number(&memory.at(0), 8), &known).to_le_bytes();
                    if end.error.is_some() || (end.pc, end.regs, &end.memory[0][..]) != (s.pc, regs, &memory) {
                        wrong.push(format!("{at:#x} {i:?}: {end:?}"));
                    }
                }
            }
        }
    }
    Report::new(format!("{script}: {count} distinct instructions, {steps} steps of ckb-vm"), wrong)
}
