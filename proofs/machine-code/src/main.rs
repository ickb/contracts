//! Proofs that the deployed machine code of the iCKB scripts does what the source says, for all inputs. README.md
//! explains what that means, and what it takes for granted.
mod checks;
mod claims;
mod engine;
mod summary;

use checks::controls::CONTROLS;
use checks::Report;
use engine::{Failure, Files, Statement, Unsupported, SCRIPTS};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What a job found out.
#[derive(Serialize, Deserialize)]
pub enum Outcome {
    Proven(Vec<Statement>),
    Checked(Report),
    /// A control was caught by the proof and confirmed in ckb-vm: how.
    Caught(String),
    Failed(String),
}

/// A part of a proof, a check or a control.
pub struct Job {
    pub name: String,
    run: Box<dyn Fn(&Files) -> Outcome + Send + Sync>,
}

const CHECK_PARTS: usize = 3;

fn jobs() -> Vec<Job> {
    let mut jobs = vec![];
    let mut add = |name: String, run: Box<dyn Fn(&Files) -> Outcome + Send + Sync>| jobs.push(Job { name, run });
    for proof in claims::proofs() {
        let run = std::sync::Arc::new(proof.run);
        for part in 0..proof.parts {
            let name = if proof.parts == 1 {
                proof.name.clone()
            } else {
                format!("{}, part {} of {}", proof.name, part + 1, proof.parts)
            };
            let run = run.clone();
            add(format!("prove {name}"), Box::new(move |files| Outcome::Proven(run(files, part))));
        }
    }
    let mut check = |name: String, run: Box<dyn Fn(&Files) -> Report + Send + Sync>| {
        add(format!("check {name}"), Box::new(move |files| Outcome::Checked(run(files))));
    };
    for script in SCRIPTS {
        for part in 0..CHECK_PARTS {
            let name = format!("executor {script}, part {} of {CHECK_PARTS}", part + 1);
            check(name, Box::new(move |files| checks::executor::check(files, script, part, CHECK_PARTS)));
        }
    }
    for script in SCRIPTS.into_iter().chain([engine::Script::Xudt]) {
        check(format!("fusion {script}"), Box::new(move |files| checks::fusion::check_script(files, script)));
    }
    check("fusion controls".into(), Box::new(|_| checks::fusion::check_controls()));
    for script in SCRIPTS {
        check(format!("stack {script}"), Box::new(move |files| checks::stack::check(files, script)));
    }
    check("stack controls".into(), Box::new(checks::stack::check_controls));
    check("functions".into(), Box::new(|files| checks::functions::check(files, 20_000)));
    for part in 0..checks::functions::LENGTH_PARTS {
        let name = format!("lengths, part {} of {}", part + 1, checks::functions::LENGTH_PARTS);
        check(name, Box::new(move |files| checks::functions::check_lengths(files, part)));
    }
    check("maps".into(), Box::new(|files| checks::maps::check(files, 150)));
    check("allocator".into(), Box::new(|files| checks::allocator::check(files, 100_000)));
    for n in 0..CONTROLS.len() {
        add(format!("control {n}"), Box::new(move |files| control(files, n)));
    }
    jobs
}

// --- running ---------------------------------------------------------------------------------------------------------

thread_local! {
    /// Where this thread panicked, and with which message.
    static PANIC: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Runs a proof. One that fails panics: on a claim that doesn't hold, on what the executor can't decide, or on an
/// assertion about the state it finds.
fn attempt(run: impl FnOnce() -> Vec<Statement>) -> Result<Vec<Statement>, Failure> {
    catch_unwind(AssertUnwindSafe(run)).map_err(|payload| {
        let at = PANIC.take();
        let other = |what: String| Failure { what, counterexample: None, undecided: false };
        match payload.downcast::<Failure>() {
            Ok(failure) => *failure,
            Err(payload) => match payload.downcast::<Unsupported>() {
                Ok(what) => other(format!("can't follow {}", what.0)),
                Err(_) => other(at),
            },
        }
    })
}

/// Changes a script and runs its proof: it has to fail where the control says, and ckb-vm has to go wrong.
fn control(files: &Files, n: usize) -> Outcome {
    let control = &CONTROLS[n];
    let change = format!("{} {:#x}, {}", control.script, control.at, control.what);
    let changed = control.changed(files);
    let failure = match attempt(|| (control.prove)(&changed)) {
        Err(failure) if !failure.undecided => failure,
        Err(failure) => return Outcome::Failed(format!("{change}\n  not decided: {}", failure.what)),
        Ok(_) => return Outcome::Failed(format!("{change}\n  the proof still passes")),
    };
    let proof = claims::proofs().into_iter().find(|p| p.proves.iter().any(|s| s == control.statement)).unwrap();
    let broken = &proof.proves[engine::finished()];
    if broken != control.statement {
        return Outcome::Failed(format!("{change}\n  breaks {broken}, not {}: {}", control.statement, failure.what));
    }
    match control.confirm(files, n as u64, failure.counterexample.as_ref()) {
        Ok(wrong) => Outcome::Caught(format!("{change}\n  breaks {broken}: {}\n  in ckb-vm: {wrong}", failure.what)),
        Err(why) => Outcome::Failed(format!("{change}\n  breaks {broken}: {}\n  not confirmed: {why}", failure.what)),
    }
}

fn run_job(job: &Job, files: &Files) -> Outcome {
    let mut outcome = None;
    let result = attempt(|| {
        outcome = Some((job.run)(files));
        vec![]
    });
    match result {
        Ok(_) => outcome.unwrap(),
        Err(failure) => {
            let values = failure.counterexample.map(|c| format!(" with {c:?}")).unwrap_or_default();
            Outcome::Failed(format!("{}{values}", failure.what))
        }
    }
}

/// Runs a job in a process of its own: threads that share a solver library wait for each other most of the time.
fn run_apart(job: &Job) -> Outcome {
    let program = std::env::current_exe().expect("this program");
    let output =
        std::process::Command::new(program).args(["job", &job.name]).stderr(std::process::Stdio::inherit()).output();
    let output = output.expect("a process");
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| Outcome::Failed(format!("ended early, {}", output.status)))
}

/// Runs jobs side by side, one per core.
fn run(jobs: &[Job], show: bool) -> Vec<Outcome> {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let at_once = std::env::var("JOBS").ok().and_then(|n| n.parse().ok()).unwrap_or(cores);
    let (next, results) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let work = || loop {
        let i = next.fetch_add(1, Ordering::Relaxed);
        let Some(job) = jobs.get(i) else { return };
        let start = Instant::now();
        let (outcome, time) = (run_apart(job), start.elapsed());
        let mut results = results.lock().unwrap();
        report(&job.name, &outcome, time, show, (results.len() + 1, jobs.len()));
        results.push((i, outcome));
    };
    std::thread::scope(|scope| (0..at_once).for_each(|_| drop(scope.spawn(work))));
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(i, _)| *i);
    results.into_iter().map(|(_, outcome)| outcome).collect()
}

fn report(name: &str, outcome: &Outcome, time: Duration, show: bool, (done, all): (usize, usize)) {
    let failed = matches!(outcome, Outcome::Failed(_)) || matches!(outcome, Outcome::Checked(r) if !r.wrong.is_empty());
    let word = if failed { "FAILED" } else { "passed" };
    println!("[{done}/{all}] {word} after {:.0} s: {name}", time.as_secs_f64());
    match outcome {
        Outcome::Failed(why) => println!("  {why}"),
        Outcome::Checked(r) if failed || show => {
            println!("  {}", r.text);
            r.wrong.iter().take(5).for_each(|w| println!("  WRONG: {w}"));
        }
        Outcome::Caught(how) if show => println!("  {how}"),
        Outcome::Proven(statements) if show => statements.iter().for_each(summary::print_statement),
        _ => {}
    }
}

fn main() {
    // the solver takes the same way every time
    z3::set_global_param("smt.random_seed", "1");
    std::panic::set_hook(Box::new(|info| PANIC.set(info.to_string().replace('\n', " "))));
    let (files, jobs) = (Files::deployed(), jobs());
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let passed = match &arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => summary::print(&files, &run(&jobs, false)),
        ["list"] => {
            jobs.iter().for_each(|job| println!("{}", job.name));
            true
        }
        ["job", name] => {
            let job = jobs.iter().find(|job| job.name == *name).expect("a job");
            serde_json::to_writer(std::io::stdout(), &run_job(job, &files)).expect("a reader");
            true
        }
        ["trace", directory, ref tests @ ..] => checks::stack_trace::trace(directory, tests),
        ["symbols", directory] => summary::print_symbols(directory),
        [words] => {
            let chosen: Vec<Job> = jobs.into_iter().filter(|job| job.name.contains(words)).collect();
            if chosen.is_empty() {
                eprintln!("no job has {words} in its name");
            }
            let outcomes = run(&chosen, true);
            !outcomes.is_empty()
                && outcomes.iter().all(|o| match o {
                    Outcome::Failed(_) => false,
                    Outcome::Checked(report) => report.wrong.is_empty(),
                    _ => true,
                })
        }
        _ => {
            eprintln!(
                "usage: cargo run --release [-- list | <part of a job's name> | symbols <directory>\
                 | trace <directory> [<arguments of cargo test>..]]"
            );
            false
        }
    };
    std::process::exit(!passed as i32);
}
