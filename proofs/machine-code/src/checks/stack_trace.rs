//! How deep the stack gets in the transactions of the test suite.
//!
//! `trace` runs that suite on a copy of ckb-vm that takes one instruction at a time and notes the lowest `sp` of each
//! script run (stack_recorder.rs). For each script it keeps the run that goes deepest: what the node answered to each
//! syscall is all a run depends on. Those runs are in deepest_runs.txt, so the check in stack.rs can repeat them.
use super::vm::Answer;
use crate::engine::{Files, Script, SCRIPTS};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A run of a script on the answers a node gave, and how many bytes of stack it took.
pub struct Deepest {
    pub depth: u64,
    pub answers: Vec<Answer>,
}

pub fn deepest_run(script: Script) -> Deepest {
    let line = include_str!("deepest_runs.txt").lines().find_map(|line| line.strip_prefix(&format!("{script} ")));
    read(line.expect("a run of each script"))
}

/// `<depth> <answer>..`, an answer being `<code>:<size>:<first bytes>`.
fn read(line: &str) -> Deepest {
    let mut words = line.split(' ');
    let depth = words.next().and_then(|n| n.parse().ok()).expect("a number");
    let answers = words.map(|answer| {
        let [code, size, data] = answer.split(':').collect::<Vec<_>>()[..] else { panic!("three parts") };
        let data = (0..data.len()).step_by(2).map(|i| u8::from_str_radix(&data[i..i + 2], 16).unwrap());
        Answer { code: code.parse().unwrap(), size: size.parse().unwrap(), data: data.collect() }
    });
    Deepest { depth, answers: answers.collect() }
}

/// Runs `cargo test --release` with these arguments in a copy of the scripts inside `directory`, on the changed ckb-vm.
/// Further runs in the same directory add to what it found. False if the tests fail or go deeper than deepest_runs.txt.
pub fn trace(directory: &str, tests: &[&str]) -> bool {
    fs::create_dir_all(directory).expect("a directory to write to");
    let directory = fs::canonicalize(directory).unwrap();
    let scripts = directory.join("scripts");
    if !scripts.exists() {
        copy(&directory);
    }
    let files = Files::deployed();
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let heads = SCRIPTS.map(|script| format!("{script} {}", hex(&files.get(script)[..0x1000]))).join("\n");
    let runs = directory.join("runs.txt");
    let status = Command::new("cargo")
        .args(["test", "--release"])
        .args(tests)
        .current_dir(scripts.join("tests"))
        .env_remove("RUSTUP_TOOLCHAIN") // the one of this program
        .envs([("ICKB_STACK_RUNS", runs.as_os_str()), ("ICKB_STACK_HEADS", heads.as_ref())])
        .status();
    let passed = status.expect("cargo").success();
    summary(&fs::read_to_string(runs).expect("runs of the scripts"), &directory) && passed
}

/// The scripts, and the ckb-vm they get.
fn copy(directory: &Path) {
    let scripts = fs::canonicalize(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts")).unwrap();
    let run = |command: &mut Command| assert!(command.status().expect("a program").success(), "{command:?}");
    let home = std::env::var("CARGO_HOME").unwrap_or(std::env::var("HOME").unwrap() + "/.cargo");
    let sources = fs::read_dir(home + "/registry/src").expect("the crates of cargo");
    let vm: PathBuf = sources.map(|s| s.unwrap().path().join("ckb-vm-0.24.15")).find(|p| p.exists()).expect("ckb-vm");
    run(Command::new("cp").arg("-r").args([&vm, &directory.join("ckb-vm")]));
    let change = |file: &str, changes: &[(&str, &str)]| {
        let file = directory.join("ckb-vm/src").join(file);
        let mut text = fs::read_to_string(&file).unwrap();
        for (from, to) in changes {
            assert!(text.contains(from), "ckb-vm has {from}");
            text = text.replacen(from, to, 1);
        }
        fs::write(file, text).unwrap();
    };
    change("lib.rs", &[("pub mod memory;", "pub mod memory;\npub mod recorder;")]);
    let run_loop = [
        (
            "self.machine.set_running(true);",
            "self.machine.set_running(true);
            let mut recorder = crate::recorder::Recorder::new(&mut self.machine);
            let length = if recorder.is_some() { 1 } else { TRACE_ITEM_LENGTH };",
        ),
        // A trace of one instruction, and the one before forgotten, so that each instruction comes by here.
        (
            "RET_DECODE_TRACE => {",
            "RET_DECODE_TRACE => {
                    if let Some(recorder) = &mut recorder {
                        if let Some(last) = recorder.last {
                            self.machine.inner_mut().as_mut().traces[calculate_slot(last)] = Trace::default();
                        }
                        recorder.see(&self.machine);
                    }",
        ),
        ("while i < TRACE_ITEM_LENGTH {", "while i < length {"),
        (
            "RET_ECALL => self.machine.ecall()?,",
            "RET_ECALL => {
                    recorder.iter_mut().for_each(|r| r.before(&mut self.machine));
                    self.machine.ecall()?;
                    recorder.iter_mut().for_each(|r| r.after(&mut self.machine));
                }",
        ),
    ];
    change("machine/asm/mod.rs", &run_loop);
    fs::write(directory.join("ckb-vm/src/recorder.rs"), include_str!("stack_recorder.rs")).unwrap();

    // `scripts` last, and under its name only once it is whole
    let part = directory.join("scripts.part");
    fs::create_dir(&part).expect("an unfinished copy is in the way");
    let content = fs::read_dir(scripts).unwrap().map(|e| e.unwrap().path()).filter(|p| !p.ends_with("target"));
    run(Command::new("cp").arg("-r").args(content).arg(&part));
    let manifest = part.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).unwrap() + "\n[patch.crates-io]\nckb-vm = { path = \"../ckb-vm\" }\n";
    fs::write(manifest, text).unwrap();
    fs::rename(part, directory.join("scripts")).unwrap();
}

/// What the recorder wrote. The deepest runs go to a file of their own, in the form of deepest_runs.txt.
fn summary(runs: &str, directory: &Path) -> bool {
    let (mut deepest, mut right) = (String::new(), true);
    for script in SCRIPTS {
        let mut versions = [0; 3];
        // by depth, those with answers and the shortest of them last
        let mut best = (0, false, 0, String::new());
        for line in runs.lines().filter_map(|line| line.strip_prefix(&format!("{script} "))) {
            let words: Vec<&str> = line.splitn(4, ' ').collect();
            let (version, start) = (words[0].parse::<usize>().unwrap(), words[1].parse::<u64>().unwrap());
            let depth = start - words[2].parse::<u64>().unwrap();
            versions[version] += 1;
            let answers = words.get(3).copied().unwrap_or("");
            let size = -(answers.len() as i64);
            if (depth, !answers.is_empty(), size) > (best.0, best.1, best.2) {
                best = (depth, !answers.is_empty(), size, format!("{script} {depth} {answers}\n"));
            }
        }
        let known = deepest_run(script).depth;
        let [zero, one, two] = versions;
        println!("{script}: {} bytes deep at most, in {one} runs at VM version 1, {two} at 2, {zero} at 0", best.0);
        if best.0 > known {
            println!("  deeper than the {known} bytes of the run in deepest_runs.txt");
        }
        right &= best.0 > 0 && best.0 <= known;
        deepest += &best.3;
    }
    let file = directory.join("deepest_runs.txt");
    println!("the deepest runs are in {}", file.display());
    fs::write(file, deepest).unwrap();
    right
}
