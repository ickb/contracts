//! Runs the code of a script in ckb-vm, from any address and any state.
use ckb_vm::ckb_vm_definitions::{asm::calculate_slot, instructions as insts};
use ckb_vm::decoder::{build_decoder, Decoder};
use ckb_vm::instructions::{extract_opcode, instruction_length, R5type, Utype};
use ckb_vm::machine::asm::{AsmCoreMachine, AsmMachine};
use ckb_vm::memory::{sparse::SparseMemory, wxorx::WXorXMemory};
use ckb_vm::{Bytes, CoreMachine, DefaultCoreMachine, DefaultMachine, DefaultMachineBuilder, DefaultMachineRunner};
use ckb_vm::{Error, Memory, Register, SupportMachine, Syscalls, ISA_A, ISA_B, ISA_IMC, ISA_MOP};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// Free memory of the VM, for the stack of a call.
pub const STACK: u64 = 0x3f_0000;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Engine {
    /// What nodes run on x86-64 and ARM64.
    Assembly,
    Interpreter,
}
pub const ENGINES: [Engine; 2] = [Engine::Assembly, Engine::Interpreter];

/// What the node answers to one syscall: the code, the size of the data and its first bytes.
#[derive(Clone, Default)]
pub struct Answer {
    pub code: u64,
    pub size: u64,
    pub data: Vec<u8>,
}

/// Where to start and what to look at.
#[derive(Clone, Default)]
pub struct Run {
    pub pc: u64,
    pub stops: Vec<u64>,
    pub regs: [u64; 32],
    pub writes: Vec<(u64, Vec<u8>)>,
    pub reads: Vec<(u64, usize)>,
    pub answers: Vec<Answer>,
    pub steps: u64,
}

impl Run {
    /// A call of the function at `pc` that returns to `end`.
    pub fn call(pc: u64, end: u64, arguments: &[u64]) -> Run {
        let mut run = Run { pc, stops: vec![end], steps: 200_000, ..Default::default() };
        (run.regs[1], run.regs[2]) = (end, STACK);
        run.regs[10..10 + arguments.len()].copy_from_slice(arguments);
        run
    }
}

#[derive(Debug)]
pub struct End {
    pub error: Option<String>,
    pub pc: u64,
    pub regs: [u64; 32],
    pub memory: Vec<Vec<u8>>,
    /// a7, a2, a3, a4, a5 and the length of the buffer of each syscall.
    pub syscalls: Vec<[u64; 6]>,
}

impl End {
    /// Why the run didn't get to this address.
    pub fn stopped(&self, at: u64) -> Option<String> {
        match &self.error {
            Some(error) => Some(format!("{error} at {:#x}", self.pc)),
            None => (self.pc != at).then(|| format!("stops at {:#x}, a panic or no end", self.pc)),
        }
    }
}

#[derive(Default)]
struct Node {
    answers: VecDeque<Answer>,
    seen: Vec<[u64; 6]>,
}
struct Shared(Arc<Mutex<Node>>);

impl<M: SupportMachine> Syscalls<M> for Shared {
    fn initialize(&mut self, _: &mut M) -> Result<(), Error> {
        Ok(())
    }

    fn ecall(&mut self, m: &mut M) -> Result<bool, Error> {
        let mut node = self.0.lock().unwrap();
        let r = |i: usize| m.registers()[i].to_u64();
        let (request, buffer, length) = ([r(17), r(12), r(13), r(14), r(15)], r(10), M::REG::from_u64(r(11)));
        let answer = node.answers.pop_front().ok_or(Error::External("no answer left".into()))?;
        let room = m.memory_mut().load64(&length)?.to_u64();
        let [a, b, c, d, e] = request;
        node.seen.push([a, b, c, d, e, room]);
        if answer.code == 0 {
            m.memory_mut().store_bytes(buffer, &answer.data[..room.min(answer.size) as usize])?;
            m.memory_mut().store64(&length, &M::REG::from_u64(answer.size))?;
        }
        m.set_register(10, M::REG::from_u64(answer.code));
        Ok(true)
    }
}

type Core = DefaultCoreMachine<u64, WXorXMemory<SparseMemory<u64>>>;
enum Machine {
    Assembly(AsmMachine),
    Interpreter(Box<DefaultMachine<Core>>),
}

/// A machine with a script loaded. Memory carries over from run to run.
pub struct Vm {
    machine: Machine,
    decoder: Decoder,
    node: Arc<Mutex<Node>>,
}

/// With fusion, as nodes have it, ckb-vm runs some groups of instructions as one.
fn isa(version: u32, fusion: bool) -> u8 {
    let atomics = if version == 1 { 0 } else { ISA_A };
    ISA_IMC | ISA_B | atomics | if fusion { ISA_MOP } else { 0 }
}

fn no_arguments() -> std::iter::Empty<Result<Bytes, Error>> {
    std::iter::empty()
}

impl Vm {
    pub fn new(file: &[u8], version: u32, fusion: bool, engine: Engine) -> Vm {
        let (isa, node, file) = (isa(version, fusion), Arc::<Mutex<Node>>::default(), Bytes::copy_from_slice(file));
        let syscalls = Box::new(Shared(node.clone()));
        let machine = match engine {
            Engine::Assembly => {
                let core = <Box<AsmCoreMachine> as SupportMachine>::new(isa, version, u64::MAX);
                let mut m = AsmMachine::new(DefaultMachineBuilder::new(core).syscall(syscalls).build());
                m.load_program(&file, no_arguments()).unwrap();
                Machine::Assembly(m)
            }
            Engine::Interpreter => {
                let core = <Core as SupportMachine>::new(isa, version, u64::MAX);
                let mut m = DefaultMachineBuilder::new(core).syscall(syscalls).build();
                m.load_program(&file, no_arguments()).unwrap();
                Machine::Interpreter(Box::new(m))
            }
        };
        Vm { machine, decoder: build_decoder::<u64>(isa, version), node }
    }

    pub fn run(&mut self, run: &Run) -> End {
        *self.node.lock().unwrap() = Node { answers: run.answers.clone().into(), seen: vec![] };
        let decoder = &mut self.decoder;
        let mut end = match &mut self.machine {
            Machine::Assembly(m) => {
                let mut left = drive(&mut m.machine, run).err();
                let mut steps = 0;
                while left.is_none() && steps < run.steps {
                    // A jump runs on into any cached trace of its target, so drop the one just built: a step stays one
                    // step.
                    let slot = calculate_slot(*m.machine.pc());
                    left = m.step(decoder).err();
                    m.machine.inner_mut().traces[slot].address = u64::MAX;
                    steps += 1;
                    if run.stops.contains(m.machine.pc()) {
                        break;
                    }
                }
                look(&mut m.machine, run, left)
            }
            Machine::Interpreter(m) => {
                let mut left = drive(&mut **m, run).err();
                let mut steps = 0;
                while left.is_none() && steps < run.steps {
                    left = m.step(decoder).err();
                    steps += 1;
                    if run.stops.contains(m.pc()) {
                        break;
                    }
                }
                look(&mut **m, run, left)
            }
        };
        end.syscalls = std::mem::take(&mut self.node.lock().unwrap().seen);
        end
    }

    /// Runs the script from its entry point to its end, as a node does, and shows each address and the `sp` there.
    /// The exit code, or why there is none.
    pub fn whole(&mut self, answers: &[Answer], mut seen: impl FnMut(u64, u64)) -> Result<i8, String> {
        *self.node.lock().unwrap() = Node { answers: answers.to_vec().into(), seen: vec![] };
        let decoder = &mut self.decoder;
        let end = match &mut self.machine {
            Machine::Assembly(m) => {
                m.machine.set_running(true);
                let mut end = Ok(());
                while end.is_ok() && m.machine.running() {
                    seen(*m.machine.pc(), m.machine.registers()[2]);
                    let slot = calculate_slot(*m.machine.pc());
                    end = m.step(decoder);
                    m.machine.inner_mut().traces[slot].address = u64::MAX; // as in `run`
                }
                end.map(|_| m.machine.exit_code())
            }
            Machine::Interpreter(m) => {
                m.set_running(true);
                let mut end = Ok(());
                while end.is_ok() && m.running() {
                    seen(*m.pc(), m.registers()[2]);
                    end = m.step(decoder);
                }
                end.map(|_| m.exit_code())
            }
        };
        end.map_err(|e| format!("{e:?}"))
    }

    /// Writes and reads memory without running anything.
    pub fn peek(&mut self, writes: Vec<(u64, Vec<u8>)>, reads: Vec<(u64, usize)>) -> Vec<Vec<u8>> {
        self.run(&Run { writes, reads, ..Default::default() }).memory
    }
}

fn drive<M: SupportMachine>(m: &mut M, run: &Run) -> Result<(), Error> {
    m.set_running(true);
    m.set_cycles(0);
    m.set_max_cycles(1 << 30); // so that a jump to itself ends
    for (i, r) in run.regs.iter().enumerate().skip(1) {
        m.set_register(i, M::REG::from_u64(*r));
    }
    m.update_pc(M::REG::from_u64(run.pc));
    m.commit_pc();
    run.writes.iter().try_for_each(|(at, bytes)| m.memory_mut().store_bytes(*at, bytes))
}

fn look<M: SupportMachine>(m: &mut M, run: &Run, error: Option<Error>) -> End {
    let regs = std::array::from_fn(|i| m.registers()[i].to_u64());
    let mut byte = |at| m.memory_mut().load8(&M::REG::from_u64(at)).map(|b| b.to_u8());
    // what can't be read comes back empty
    let memory = run
        .reads
        .iter()
        .map(|(at, n)| (0..*n as u64).map(|i| byte(at + i)).collect::<Result<_, _>>().unwrap_or_default());
    let memory = memory.collect();
    End { error: error.map(|e| format!("{e:?}")), pc: m.pc().to_u64(), regs, memory, syscalls: vec![] }
}

/// A group of instructions that ckb-vm runs as one.
#[derive(Clone, Debug)]
pub struct Fused {
    pub at: u64,
    pub kind: &'static str,
    pub length: u64,
    pub rd: usize,
    /// The source registers rs1 to rs4, where the kind has them.
    pub rs: [usize; 4],
    pub imm: i64,
}

/// All of them, from every address the code could be entered at.
pub fn fused(file: &[u8], version: u32) -> Vec<Fused> {
    let isa = isa(version, true);
    let mut m: DefaultMachine<Core> =
        DefaultMachineBuilder::new(<Core as SupportMachine>::new(isa, version, u64::MAX)).build();
    m.load_program(&Bytes::copy_from_slice(file), no_arguments()).unwrap();
    let mut decoder = build_decoder::<u64>(isa, version);
    let groups = (0..4 << 20).step_by(2).filter_map(|at| {
        let i = decoder.decode(m.memory_mut(), at).ok()?;
        let kind = match extract_opcode(i) {
            insts::OP_ADC => "adc",
            insts::OP_SBB => "sbb",
            insts::OP_ADCS => "adcs",
            insts::OP_SBBS => "sbbs",
            insts::OP_ADD3A => "add3a",
            insts::OP_ADD3B => "add3b",
            insts::OP_ADD3C => "add3c",
            insts::OP_WIDE_MUL => "wide_mul",
            insts::OP_WIDE_MULU => "wide_mulu",
            insts::OP_WIDE_MULSU => "wide_mulsu",
            insts::OP_WIDE_DIV => "wide_div",
            insts::OP_WIDE_DIVU => "wide_divu",
            insts::OP_FAR_JUMP_REL => "far_jump_rel",
            insts::OP_FAR_JUMP_ABS => "far_jump_abs",
            insts::OP_CUSTOM_LOAD_IMM => "load_imm",
            _ => return None,
        };
        let (r, imm) = (R5type(i), Utype(i).immediate_s() as i64);
        Some(Fused {
            at,
            kind,
            length: instruction_length(i) as u64,
            rd: r.rd(),
            rs: [r.rs1(), r.rs2(), r.rs3(), r.rs4()],
            imm,
        })
    });
    groups.collect()
}
