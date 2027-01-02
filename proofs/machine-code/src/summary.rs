//! What a full run proved: the statements, and exactly which instructions ran in their proofs.
use crate::checks::{controls::CONTROLS, stack};
use crate::claims::proofs;
use crate::engine::decode::Op;
use crate::engine::*;
use crate::Outcome;
use std::collections::{BTreeMap, BTreeSet};

/// The first address behind the main function of each script.
const MAIN_END: [u64; 3] = [0x15bfc, 0x1515e, 0x13bfe];

/// Addresses as ranges of code, "start-end" with the end left out.
fn ranges(elf: &Elf, ran: &BTreeSet<u64>) -> String {
    let mut ranges: Vec<(u64, u64)> = vec![];
    for at in ran {
        let end = at + elf.instruction(*at).length;
        match ranges.last_mut() {
            Some(last) if last.1 == *at => last.1 = end,
            _ => ranges.push((*at, end)),
        }
    }
    ranges.iter().map(|(start, end)| format!("{start:x}-{end:x}")).collect::<Vec<_>>().join(" ")
}

fn print_ranges(files: &Files, ran: &BTreeMap<Script, BTreeSet<u64>>) {
    for (script, ran) in ran {
        println!("  {script}, {} instructions: {}", ran.len(), ranges(&Elf::new(files.get(*script)), ran));
    }
}

pub fn print_statement(s: &Statement) {
    println!("  PROVEN {} in {} steps: {}", s.name, s.steps, s.text);
    if !s.cases.is_empty() {
        println!(
            "  ends of its runs: {}",
            s.cases.iter().map(|(what, n)| format!("{what} ({n})")).collect::<Vec<_>>().join(", ")
        );
    }
    print_ranges(&Files::deployed(), &s.ran);
}

/// Prints the table and the totals. True if everything passed.
pub fn print(files: &Files, outcomes: &[Outcome]) -> bool {
    let mut found: BTreeMap<&str, Vec<&Statement>> = BTreeMap::new();
    let (mut failed, mut caught) = (0, 0);
    for outcome in outcomes {
        match outcome {
            Outcome::Proven(statements) => statements.iter().for_each(|s| found.entry(&s.name).or_default().push(s)),
            Outcome::Caught(_) => caught += 1,
            Outcome::Checked(report) if report.wrong.is_empty() => {}
            _ => failed += 1,
        }
    }
    let of = |name: &str| found.get(name).map_or(&[][..], |parts| parts);

    println!("\nThe instructions that ran in the proof of each statement:");
    let (mut proven, mut all, mut steps) = (vec![], 0, 0);
    let mut ran: BTreeMap<Script, BTreeSet<u64>> = SCRIPTS.map(|script| (script, BTreeSet::new())).into();
    for (name, parts) in proofs().iter().flat_map(|p| p.proves.iter().map(move |name| (name, p.parts))) {
        all += 1;
        if of(name).len() != parts {
            println!("{name}: NOT PROVEN");
            continue;
        }
        proven.push(name.clone());
        let mut here: BTreeMap<Script, BTreeSet<u64>> = BTreeMap::new();
        for s in of(name) {
            steps += s.steps;
            s.ran.iter().for_each(|(script, ran)| here.entry(*script).or_default().extend(ran));
        }
        println!("{name}{}", if here.is_empty() { ": about numbers, not code" } else { "" });
        print_ranges(files, &here);
        here.into_iter().for_each(|(script, more)| ran.get_mut(&script).unwrap().extend(more));
    }

    println!();
    for script in SCRIPTS {
        let (elf, ran) = (Elf::new(files.get(script)), &ran[&script]);
        let instructions: Vec<u64> =
            elf.instructions().into_iter().filter(|(_, i)| i.op != Op::Unknown).map(|(at, _)| at).collect();
        let main = script.functions().main..MAIN_END[script as usize];
        let (inside, outside): (Vec<u64>, Vec<u64>) =
            instructions.iter().filter(|at| main.contains(at)).partition(|at| ran.contains(at));
        let missing: Vec<String> = outside.iter().map(|at| format!("{at:x}")).collect();
        let missing = if missing.is_empty() { String::new() } else { format!(", all but {}", missing.join(" ")) };
        println!(
            "{script}: {} of {} instructions ran in a proof, {} of the {} in main{missing}",
            ran.len(),
            instructions.len(),
            inside.len(),
            inside.len() + outside.len()
        );
    }

    // what single proofs take from each other
    let statements = || found.values().flatten();
    let proves: BTreeSet<_> = statements().flat_map(|s| &s.proves).collect();
    let loose: BTreeSet<_> = statements().flat_map(|s| &s.uses).filter(|call| !proves.contains(call)).collect();
    let reads: BTreeSet<u64> = statements().flat_map(|s| &s.reads).copied().collect();
    let written =
        |s: &&Statement| s.written.get(&Script::IckbLogic).is_some_and(|written| !written.is_disjoint(&reads));
    let overwritten = statements().any(written);
    let lengths = if loose.is_empty() {
        "only at lengths that are proven".into()
    } else {
        format!("AT LENGTHS NOT PROVEN: {loose:?}")
    };
    println!("memcpy, memset, memcmp and memmove stand in for their code {lengths}");
    println!(
        "the {} bytes of hash constants in writable memory: {}",
        reads.len(),
        if overwritten { "WRITTEN by proven code" } else { "no proven code writes there" }
    );
    println!("{} of {all} statements proven, in {steps} steps", proven.len());
    println!("{caught} of {} controls caught by the proofs and confirmed in ckb-vm", CONTROLS.len());
    println!("{} of {} jobs passed", outcomes.len() - failed, outcomes.len());
    failed == 0 && proven.len() == all && caught == CONTROLS.len() && loose.is_empty() && !overwritten
}

/// Looks up each address of scripts.rs, and each function the stack check finds called, in the files scripts/tests/coverage links with names.
pub fn print_symbols(directory: &str) -> bool {
    let mut right = true;
    for script in SCRIPTS {
        let file = std::fs::read(format!("{directory}/{script}.sym")).expect("a file of the coverage tooling");
        let names = symbols(&file);
        println!("{script}");
        for (function, at) in script.named_functions() {
            let name = names.get(&at);
            right &= name.is_some();
            println!("  {at:x} {function}: {}", name.map_or("NO FUNCTION STARTS HERE", String::as_str));
        }
        let (called, deepest) = stack::functions(&Files::deployed(), script);
        println!("  the calls that take the most stack:");
        for at in called.iter().filter(|at| deepest.contains(at) || !names.contains_key(at)) {
            let name = names.get(at);
            right &= name.is_some();
            println!("  {at:x}: {}", name.map_or("NO FUNCTION STARTS HERE", String::as_str));
        }
    }
    right
}

/// The functions of an ELF file by address.
fn symbols(file: &[u8]) -> BTreeMap<u64, String> {
    let int = |at: usize, n: usize| file[at..at + n].iter().rev().fold(0usize, |v, b| v << 8 | *b as usize);
    let (headers, count) = (int(40, 8), int(60, 2));
    // a section: its kind, where its content is, its size, and the section with its strings
    let section = |i: usize| headers + 64 * i;
    let content = |s: usize| (int(s + 24, 8), int(s + 32, 8));
    let Some(table) = (0..count).map(section).find(|s| int(s + 4, 4) == 2) else { return BTreeMap::new() };
    let ((start, size), (strings, _)) = (content(table), content(section(int(table + 40, 4))));
    let functions = (start..start + size).step_by(24).filter(|s| file[s + 4] & 15 == 2);
    let name = |s: usize| {
        let bytes = file[strings + int(s, 4)..].iter().take_while(|b| **b != 0).copied().collect();
        String::from_utf8(bytes).unwrap_or_default()
    };
    functions.map(|s| (int(s + 8, 8) as u64, name(s))).collect()
}
