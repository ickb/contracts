//! Not a part of this program: checks/stack_trace.rs puts this file into a copy of ckb-vm, which the test suite of the
//! scripts then runs on. For each run of an iCKB script it writes a line to the file ICKB_STACK_RUNS names:
//!
//!     <script> <VM version> <sp at the start> <lowest sp> [<answer of a syscall>..]
//!
//! An answer is its code, the size of the data and the first bytes of it. Only runs that go deeper than all before have
//! them, or as deep with less data.
use crate::registers::{A0, A1, A7, SP};
use crate::{Memory, Register, SupportMachine};
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Mutex;

/// Where the file of a script is loaded, and how much of it tells the scripts apart. The ELF header lies there.
const START: u64 = 0x1_0000;
const HEAD: u64 = 0x1000;

type Deepest = HashMap<(String, u32), (u64, usize)>;
static DEEPEST: Mutex<Option<Deepest>> = Mutex::new(None);

pub struct Recorder {
    script: String,
    version: u32,
    start: u64,
    lowest: u64,
    answers: String,
    /// The syscall that runs now: its number, its buffer, where the length of that stands, and the length.
    syscall: [u64; 4],
    /// The address of the instruction before.
    pub last: Option<u64>,
}

fn word<M: SupportMachine>(m: &mut M, at: u64) -> u64 {
    m.memory_mut().load64(&M::REG::from_u64(at)).map_or(0, |word| word.to_u64())
}

impl Recorder {
    /// None for other scripts: these run as always.
    pub fn new<M: SupportMachine>(m: &mut M) -> Option<Recorder> {
        let heads = std::env::var("ICKB_STACK_HEADS").ok()?;
        let head = m.memory_mut().load_bytes(START, HEAD).ok()?;
        let head: String = head.iter().fold(String::new(), |s, b| s + &format!("{b:02x}"));
        let script = heads.lines().find_map(|line| line.strip_suffix(&head))?.trim().to_string();
        let entry = m.memory_mut().load64(&M::REG::from_u64(START + 24)).ok()?;
        assert_eq!(m.pc().to_u64(), entry.to_u64(), "a run that starts in the middle");
        let sp = m.registers()[SP].to_u64();
        let (version, answers) = (m.version(), String::new());
        Some(Recorder { script, version, start: sp, lowest: sp, answers, syscall: [0; 4], last: None })
    }

    /// Before each instruction.
    pub fn see<M: SupportMachine>(&mut self, m: &M) {
        self.lowest = self.lowest.min(m.registers()[SP].to_u64());
        self.last = Some(m.pc().to_u64());
    }

    pub fn before<M: SupportMachine>(&mut self, m: &mut M) {
        let [number, buffer, length] = [A7, A0, A1].map(|r| m.registers()[r].to_u64());
        self.syscall = [number, buffer, length, word(m, length)];
    }

    pub fn after<M: SupportMachine>(&mut self, m: &mut M) {
        let ([number, buffer, length, room], code) = (self.syscall, m.registers()[A0].to_u64());
        if number == 93 {
            return;
        }
        let size = word(m, length);
        write!(self.answers, " {code}:{size}:").unwrap();
        if code == 0 {
            let data = m.memory_mut().load_bytes(buffer, size.min(room)).expect("the answer");
            data.iter().for_each(|b| write!(self.answers, "{b:02x}").unwrap());
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let mut deepest = DEEPEST.lock().unwrap_or_else(|e| e.into_inner());
        let deepest = deepest.get_or_insert_with(HashMap::new);
        let best = deepest.entry((self.script.clone(), self.version)).or_insert((u64::MAX, 0));
        let here = (self.lowest, self.answers.len());
        let answers = if here < *best { std::mem::take(&mut self.answers) } else { String::new() };
        *best = here.min(*best);
        let line = format!("{} {} {} {}{answers}\n", self.script, self.version, self.start, self.lowest);
        let file = std::env::var("ICKB_STACK_RUNS").expect("ICKB_STACK_RUNS");
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(file).expect("a file to write");
        std::io::Write::write_all(&mut file, line.as_bytes()).expect("a file to write");
    }
}
