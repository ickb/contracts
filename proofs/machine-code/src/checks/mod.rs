//! Tests of the tools the proofs rest on, all against ckb-vm.
pub mod allocator;
pub mod controls;
pub mod executor;
pub mod functions;
pub mod fusion;
pub mod maps;
pub mod random;
pub mod stack;
pub mod stack_trace;
pub mod vm;

/// What a check looked at, and what was wrong.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Report {
    pub text: String,
    pub wrong: Vec<String>,
}

impl Report {
    pub fn new(text: impl Into<String>, wrong: Vec<String>) -> Report {
        Report { text: text.into(), wrong }
    }
}
