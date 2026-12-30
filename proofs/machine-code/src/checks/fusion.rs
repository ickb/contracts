//! ckb-vm runs some pairs and groups of instructions as one (macro-operation fusion). For every such group in a script,
//! in VM versions 1 and 2 and in both engines: is the fused result the plain one?
//!
//! Proven for all register values, with the plain instructions as exec.rs has them and the fused ones written down here
//! from ckb-vm 0.24.15. Both are run against ckb-vm too, on random and extreme values. `check_controls` does the same
//! for small programs whose fused result differs, to show that this is noticed.
use super::random::Random;
use super::vm::{fused, Engine, Fused, Run, Vm, ENGINES};
use super::Report;
use crate::engine::*;
use std::collections::BTreeMap;
use std::rc::Rc;

const TRIALS: usize = 3;
const VERSIONS: [u32; 2] = [1, 2];

/// The registers and the address after a group.
struct After {
    regs: Vec<Value>,
    pc: Value,
}

fn carry(a: &Value, b: &Value) -> Value {
    let sum = wide(&a.term(), 65) + wide(&b.term(), 65);
    wide(&sum.extract(64, 64), 64).into()
}

/// The state after one fused operation: instructions/execute.rs (interpreter) and machine/asm/execute_x64.S (assembly)
/// of ckb-vm. The order of the writes matters where two of the registers are the same.
fn run_fused(group: &Fused, before: &[Value], engine: Engine) -> After {
    let Fused { at, kind, length, rd, rs: [rs1, rs2, rs3, rs4], imm } = *group;
    let (regs, mut pc) = (std::cell::RefCell::new(before.to_vec()), Value::from(at + length));
    let get = |r: usize| regs.borrow()[r].clone();
    let put = |writes: &[(usize, Value)]| {
        writes.iter().filter(|(r, _)| *r != 0).for_each(|(r, v)| regs.borrow_mut()[*r] = v.clone());
    };
    let add = |a: &Value, b: &Value| alu(Alu::Add, a, b);
    let sub = |a: &Value, b: &Value| alu(Alu::Sub, a, b);
    let or = |a: &Value, b: &Value| alu(Alu::Or, a, b);
    let less = |a: &Value, b: &Value| alu(Alu::Sltu, a, b);
    match kind {
        "load_imm" => put(&[(rd, imm.into())]),
        "far_jump_rel" | "far_jump_abs" => {
            put(&[(RA, pc)]);
            let base = if kind == "far_jump_rel" { at as i64 } else { 0 };
            pc = ((base + imm) & !1).into();
        }
        _ => {
            let (a, b, d, e) = (get(rs1), get(rs2), get(rd), get(rs4));
            match (kind, engine) {
                ("wide_mulu" | "wide_divu", _) => {
                    let ops = if kind == "wide_mulu" { [Alu::Mulhu, Alu::Mul] } else { [Alu::Divu, Alu::Remu] };
                    let [first, second] = ops.map(|op| alu(op, &a, &b));
                    let writes = [(rd, first), (rs3, second)];
                    if engine == Engine::Assembly {
                        put(&[writes[1].clone(), writes[0].clone()])
                    } else {
                        put(&writes)
                    }
                }
                ("adcs", Engine::Assembly) => put(&[(rd, add(&a, &b)), (rs3, carry(&a, &b))]),
                ("adcs", _) => put(&[(rd, add(&a, &b)), (rs3, less(&add(&a, &b), &a))]),
                ("sbbs", _) => put(&[(rd, sub(&a, &b)), (rs3, less(&a, &b))]),
                ("add3a", Engine::Assembly) => {
                    let c = carry(&d, &a);
                    put(&[(rd, add(&d, &a)), (rs2, c.clone()), (rs3, add(&c, &e))]);
                }
                ("add3b", Engine::Assembly) => {
                    let c = carry(&a, &b);
                    put(&[(rd, add(&a, &b)), (rs1, c.clone()), (rs3, add(&c, &e))]);
                }
                ("add3c", Engine::Assembly) => put(&[(rd, add(&a, &b)), (rs3, add(&carry(&a, &b), &e))]),
                ("adc", Engine::Assembly) => {
                    let x = add(&d, &a);
                    let (first, second) = (carry(&d, &a), carry(&x, &b));
                    put(&[(rs1, or(&first, &second)), (rs2, second), (rd, add(&x, &b))]);
                }
                ("sbb", Engine::Assembly) => {
                    let x = sub(&d, &a);
                    let (first, second) = (less(&d, &a), less(&x, &b));
                    put(&[(rs2, second.clone()), (rs3, first.clone()), (rs1, or(&first, &second)), (rd, sub(&x, &b))]);
                }
                // the interpreter reads its registers again after each write
                ("add3a", _) => {
                    put(&[(rd, add(&d, &a))]);
                    put(&[(rs2, less(&get(rd), &get(rs1)))]);
                    put(&[(rs3, add(&get(rs2), &get(rs4)))]);
                }
                ("add3b", _) => {
                    put(&[(rd, add(&a, &b))]);
                    put(&[(rs1, less(&get(rd), &get(rs1)))]);
                    put(&[(rs3, add(&get(rs1), &get(rs4)))]);
                }
                ("add3c", _) => {
                    put(&[(rd, add(&a, &b))]);
                    put(&[(rs3, add(&less(&get(rd), &get(rs1)), &get(rs4)))]);
                }
                ("adc", _) => {
                    put(&[(rd, add(&d, &a))]);
                    put(&[(rs1, less(&get(rd), &get(rs1)))]);
                    put(&[(rd, add(&get(rd), &get(rs2)))]);
                    put(&[(rs2, less(&get(rd), &get(rs2)))]);
                    put(&[(rs1, or(&get(rs1), &get(rs2)))]);
                }
                ("sbb", _) => {
                    put(&[(rs1, sub(&d, &a))]);
                    put(&[(rs3, less(&get(rd), &get(rs1)))]);
                    put(&[(rd, sub(&get(rs1), &get(rs2)))]);
                    put(&[(rs2, less(&get(rs1), &get(rd)))]);
                    put(&[(rs1, or(&get(rs2), &get(rs3)))]);
                }
                _ => unsupported(format!("a fused {kind}")),
            }
        }
    }
    After { regs: regs.into_inner(), pc }
}

/// Values that make a fused result differ from the plain one.
struct Difference {
    at: u64,
    engine: Engine,
    regs: [u64; 32],
}

/// All groups of a file in one VM version: how often each kind occurs, where a result differs, and what went wrong.
fn scan(file: &[u8], version: u32) -> (BTreeMap<&'static str, usize>, Vec<Difference>, Vec<String>) {
    let (elf, mut random) = (Rc::new(Elf::new(file)), Random::new(version as u64, "fusion"));
    let unknowns = State::<()>::new(0).regs;
    let mut vms = ENGINES.map(|engine| (engine, [true, false].map(|fusion| Vm::new(file, version, fusion, engine))));
    let (mut kinds, mut differ, mut wrong) = (BTreeMap::new(), vec![], vec![]);
    for group in fused(file, version) {
        *kinds.entry(group.kind).or_default() += 1;
        let (mut ex, mut plain) = (Exec::<()>::new(&elf), State::new(group.at));
        while (group.at..group.at + group.length).contains(&plain.pc) {
            let mut open = vec![];
            if !ex.step(&mut plain, &mut open) {
                plain = open.pop().expect("one path");
            }
        }
        for (engine, [with, without]) in &mut vms {
            let after = run_fused(&group, &unknowns, *engine);
            let mut same: Vec<Bool> =
                after.regs.iter().zip(&plain.regs).filter(|(a, b)| a != b).map(|(a, b)| a.eq(b)).collect();
            same.push(after.pc.eq(plain.pc));
            match check(&all(&same), &[]) {
                Verdict::Proven => {}
                Verdict::Undecided(why) => wrong.push(format!("{group:?}: undecided, {why}")),
                Verdict::Counterexample(model) => {
                    let value = |r: usize| model.eval(&unknowns[r].term(), true).unwrap().as_u64().unwrap();
                    let regs = std::array::from_fn(|r| if r == 0 { 0 } else { value(r) });
                    differ.push(Difference { at: group.at, engine: *engine, regs });
                }
            }
            for _ in 0..TRIALS {
                let regs: [u64; 32] = std::array::from_fn(|r| if r == 0 { 0 } else { random.edge() });
                let known: Vec<(Bv, Bv)> = (1..32).map(|r| (unknowns[r].term(), number(regs[r] as u128, 64))).collect();
                let known: Vec<(&Bv, &Bv)> = known.iter().map(|(from, to)| (from, to)).collect();
                let filled = |v: &Value| match v {
                    Value::Known(v) => *v,
                    v => v.term().substitute(&known).simplify().as_u64().unwrap(),
                };
                let plain_pc = Value::from(plain.pc);
                for (vm, regs_after, pc, steps) in [
                    (&mut *with, &after.regs[..], &after.pc, 1),
                    (without, &plain.regs[..], &plain_pc, plain.steps as u64),
                ] {
                    let end = vm.run(&Run { pc: group.at, regs, steps, ..Default::default() });
                    // a jump out of the code sets the address before the next fetch fails, so there is no error yet
                    let right = (0..32).all(|r| end.regs[r] == filled(&regs_after[r])) && end.pc == filled(pc);
                    if end.error.is_some() || !right {
                        wrong.push(format!("ckb-vm disagrees on {group:?} in version {version}, {engine:?}: {end:?}"));
                    }
                }
            }
        }
    }
    (kinds, differ, wrong)
}

pub fn check_script(files: &Files, script: Script) -> Report {
    let (mut text, mut wrong) =
        (format!("{script}, groups of instructions run as one, all with the plain result:"), vec![]);
    for version in VERSIONS {
        let (kinds, differ, more) = scan(files.get(script), version);
        wrong.extend(more);
        wrong.extend(differ.iter().map(|d| format!("differs at {:#x} in version {version}, {:?}", d.at, d.engine)));
        let kinds: Vec<String> = kinds.iter().map(|(kind, n)| format!("{n} {kind}")).collect();
        text += &format!(" version {version}: {};", if kinds.is_empty() { "none".into() } else { kinds.join(", ") });
    }
    Report::new(text, wrong)
}

// --- programs that fusion changes ------------------------------------------------------------------------------------

fn r_type(funct7: u32, rs2: usize, rs1: usize, funct3: u32, rd: usize) -> u32 {
    funct7 << 25 | (rs2 as u32) << 20 | (rs1 as u32) << 15 | funct3 << 12 | (rd as u32) << 7 | 0x33
}

/// sub t0,t1,t0; sltu t2,t1,`third`; sub t1,t0,t3; sltu t3,t0,t1; or t0,t3,t2. A borrow only if `third` is t0.
fn borrow(third: usize) -> Vec<u32> {
    vec![
        r_type(32, T0, T1, 0, T0),
        r_type(0, third, T1, 3, T2),
        r_type(32, T3, T0, 0, T1),
        r_type(0, T1, T0, 3, T3),
        r_type(0, T2, T3, 6, T0),
    ]
}

/// A file with nothing but this code.
fn program(words: &[u32]) -> Vec<u8> {
    const START: u64 = 0x11000;
    let code: Vec<u8> = words.iter().chain(&[0x13; 4]).flat_map(|w| w.to_le_bytes()).collect();
    let mut file = b"\x7fELF\x02\x01\x01".to_vec();
    file.resize(16, 0);
    let (half, word) = (|v: u16| v.to_le_bytes().to_vec(), |v: u32| v.to_le_bytes().to_vec());
    let long = |v: u64| v.to_le_bytes().to_vec();
    let header = [
        half(2),
        half(243),
        word(1),
        long(START),
        long(64),
        long(0),
        word(0),
        half(64),
        half(56),
        half(1),
        half(64),
        half(0),
        half(0),
    ];
    let size = code.len() as u64;
    let segment = [word(1), word(5), long(0x1000), long(START), long(START), long(size), long(size), long(0x1000)];
    file.extend(header.concat());
    file.extend(segment.concat());
    file.resize(0x1000, 0);
    file.extend(code);
    file
}

pub fn check_controls() -> Report {
    let jump = |rs1: usize, imm: u32| imm << 20 | (rs1 as u32) << 15 | (RA as u32) << 7 | 0x67;
    // what, the instructions, and the versions in which fusion changes the result
    let controls: [(&str, Vec<u32>, &[u32]); 4] = [
        ("a subtraction with borrow", borrow(T0), &[]),
        ("the same with another register in its first sltu", borrow(T3), &[1, 2]),
        ("lui ra,0x80000; jalr ra,-1(ra)", vec![0x80000 << 12 | (RA as u32) << 7 | 0x37, jump(RA, 0xfff)], &[1, 2]),
        ("auipc a0,0; jalr ra,8(a0)", vec![(A0 as u32) << 7 | 0x17, jump(A0, 8)], &[1]),
    ];
    let mut wrong = vec![];
    for (what, words, versions) in &controls {
        let file = program(words);
        for version in VERSIONS {
            let (kinds, differ, more) = scan(&file, version);
            wrong.extend(more);
            if kinds.is_empty() && versions.contains(&version) || differ.is_empty() == versions.contains(&version) {
                wrong.push(format!("{what}: {} differences in version {version}", differ.len()));
            }
            for d in differ {
                // the values the solver gives, in ckb-vm
                let run = |fusion: bool, steps: u64| {
                    let end = Vm::new(&file, version, fusion, d.engine).run(&Run {
                        pc: d.at,
                        regs: d.regs,
                        steps,
                        ..Default::default()
                    });
                    (end.regs, end.pc)
                };
                if run(true, 1) == run(false, words.len() as u64) {
                    wrong.push(format!("{what}: ckb-vm sees no difference in version {version}"));
                }
            }
        }
    }
    Report::new("small programs that fusion changes are noticed, and ckb-vm confirms each", wrong)
}
