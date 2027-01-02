//! Do the proofs notice a wrong script? Each control changes one instruction in a copy of a script. The proof has to
//! fail, and ckb-vm has to confirm it: on some input the changed bytes give a wrong result where the deployed ones give
//! the right one. That input is the counterexample of the solver, or, where that is no complete input, the first hit of
//! a seeded search.
use super::functions::*;
use super::random::Random;
use super::{allocator, maps};
use crate::claims;
use crate::engine::{Code, Elf, Files, Script, Statement};
use Script::*;

type Confirm = fn(&Files, &Files, u64, Option<&Model>) -> Result<String, String>;

pub struct Control {
    pub script: Script,
    pub at: u64,
    /// The deployed bytes and the changed ones.
    bytes: (&'static [u8], &'static [u8]),
    pub what: &'static str,
    /// The proof that has to fail.
    pub prove: fn(&Files) -> Vec<Statement>,
    /// The statement that covers the instruction.
    pub statement: &'static str,
    confirm: Confirm,
}

/// Wrong on the changed bytes and right on the deployed ones?
fn function<S: Subject>(
    subject: S,
    changed: &Files,
    deployed: &Files,
    seed: u64,
    model: Option<&Model>,
) -> Result<String, String> {
    let from_solver: Vec<S::Input> = model.and_then(|m| subject.counterexample_input(m)).into_iter().collect();
    let mut wrong = wrong_inputs(&subject, changed, &from_solver);
    let mut source = "the counterexample";
    if wrong.is_empty() {
        source = "a search";
        let mut r = Random::new(seed, "control");
        let inputs: Vec<S::Input> = (0..2000).map(|_| subject.draw(&mut r)).collect();
        wrong = wrong_inputs(&subject, changed, &inputs);
    }
    let first = wrong.first().ok_or("nothing wrong on the changed bytes")?;
    let inputs: Vec<S::Input> = wrong.iter().map(|w| w.input.clone()).collect();
    match wrong_inputs(&subject, deployed, &inputs).first() {
        None => Ok(format!("{source}: {}", first.text)),
        Some(w) => Err(format!("wrong on the deployed bytes too: {}", w.text)),
    }
}

fn whole_maps<const N: usize>(
    changed: &Files,
    deployed: &Files,
    seed: u64,
    _: Option<&Model>,
) -> Result<String, String> {
    let run = |files: &Files| maps::some_maps(files, crate::engine::SCRIPTS[N], 6, seed).1;
    run(deployed).map_err(|e| format!("wrong on the deployed bytes: {e}"))?;
    run(changed).err().ok_or("nothing wrong on the changed bytes".into())
}

fn random_calls(changed: &Files, deployed: &Files, seed: u64, _: Option<&Model>) -> Result<String, String> {
    let run = |files: &Files| allocator::random_calls(files, IckbLogic, 20_000, seed).1;
    run(deployed).map_err(|e| format!("wrong on the deployed bytes: {e}"))?;
    run(changed).err().ok_or("nothing wrong on the changed bytes".into())
}

/// Every 4000th block is enough to notice.
fn allocator_sample(files: &Files) -> Vec<Statement> {
    claims::allocator::prove(files, IckbLogic, 0, 1, 4000)
}

pub const CONTROLS: [Control; 19] = [
    Control {
        script: IckbLogic,
        at: 0x153d4,
        bytes: (&[0x29, 0x46], &[0x2d, 0x46]),
        what: "li a2, 10 to 11: the fee above the soft cap is an eleventh",
        prove: claims::ickb_cells::prove,
        statement: "deposit_to_ickb",
        confirm: |c, d, seed, m| function(Conversion, c, d, seed, m),
    },
    Control {
        script: IckbLogic,
        at: 0x154f4,
        bytes: (&[0x83, 0x65, 0x41, 0x00], &[0x83, 0x65, 0x51, 0x00]),
        what: "lwu a1, 4(sp) to 5(sp): where the amount of a receipt is",
        prove: claims::ickb_cells::prove,
        statement: "receipt",
        confirm: |c, d, seed, m| function(Receipt, c, d, seed, m),
    },
    Control {
        script: IckbLogic,
        at: 0x1de62,
        bytes: (&[0x7d, 0x1a], &[0x79, 0x1a]),
        what: "addi s4, s4, -1 to -2: the last correction of the division",
        prove: claims::division::prove,
        statement: "udivti3",
        confirm: |c, d, seed, m| function(Division, c, d, seed, m),
    },
    Control {
        script: LimitOrder,
        at: 0x15320,
        bytes: (&[0x13, 0x08, 0x17, 0x00], &[0x13, 0x08, 0x27, 0x00]),
        what: "addi a6, a4, 1 to 2: a carry in the 256-bit addition",
        prove: claims::math256::prove,
        statement: "c256",
        confirm: |c, d, seed, m| function(Math::Add, c, d, seed, m),
    },
    Control {
        script: LimitOrder,
        at: 0x154da,
        bytes: (&[0xb3, 0x37, 0xf3, 0x00], &[0xb3, 0x27, 0xf3, 0x00]),
        what: "sltu to slt: a carry in the 256-bit product",
        prove: |files| claims::math256::prove_product(files, 1),
        statement: "c256_mul",
        confirm: |c, d, seed, m| function(Math::Mul, c, d, seed, m),
    },
    Control {
        script: LimitOrder,
        at: 0x129c0,
        bytes: (&[0x03, 0x35, 0x74, 0xff], &[0x03, 0x25, 0x74, 0xff]),
        what: "ld to lw: half of the index of a meta point",
        prove: claims::map_search::prove,
        statement: "metapoint_search_limit_order",
        confirm: |c, d, seed, m| function(Search::<true>, c, d, seed, m),
    },
    Control {
        script: IckbLogic,
        at: 0x1587c,
        bytes: (&[0x63, 0x9a, 0x05, 0x28], &[0x63, 0x8a, 0x05, 0x28]),
        what: "bnez to beqz: the ceiling of the tokens in an output",
        prove: claims::ickb_totals::prove,
        statement: "ickb_main",
        confirm: |c, d, seed, m| function(OutputTokens, c, d, seed, m),
    },
    Control {
        script: LimitOrder,
        at: 0x14e6a,
        bytes: (&[0x85, 0x45], &[0x81, 0x45]),
        what: "li a1, 1 to 0: a match refuses an equal value instead of a lower one",
        prove: claims::orders::prove_pairs,
        statement: "order_pairs",
        confirm: |c, d, seed, m| function(ValueCheck, c, d, seed, m),
    },
    Control {
        script: IckbLogic,
        at: 0x14460,
        bytes: (&[0x13, 0x96, 0x39, 0x00], &[0x13, 0x96, 0x29, 0x00]),
        what: "slli a2, s3, 3 to 2: a leaf split copies half the keys",
        prove: |files| claims::map_insert::prove(files, IckbLogic),
        statement: "map_insert_ickb_logic",
        confirm: whole_maps::<0>,
    },
    Control {
        script: IckbLogic,
        at: 0x14254,
        bytes: (&[0x93, 0x85, 0x1a, 0x00], &[0x93, 0x85, 0x2a, 0x00]),
        what: "addi a1, s5, 1 to 2: the iteration skips an entry",
        prove: |files| claims::map_iterate::prove(files, IckbLogic),
        statement: "map_iterate_ickb_logic",
        confirm: whole_maps::<0>,
    },
    Control {
        script: OwnedOwner,
        at: 0x132b8,
        bytes: (&[0x85, 0x04], &[0x89, 0x04]),
        what: "addi s1, s1, 1 to 2: the place of a child in its parent",
        prove: |files| claims::map_insert::prove(files, OwnedOwner),
        statement: "map_insert_owned_owner",
        confirm: whole_maps::<2>,
    },
    Control {
        script: LimitOrder,
        at: 0x132b6,
        bytes: (&[0x93, 0x85, 0x1a, 0x00], &[0x93, 0x85, 0x2a, 0x00]),
        what: "addi a1, s5, 1 to 2: the height after a new root",
        prove: |files| claims::map_insert::prove(files, LimitOrder),
        statement: "map_insert_limit_order",
        confirm: whole_maps::<1>,
    },
    Control {
        script: IckbLogic,
        at: 0x15ef4,
        bytes: (&[0x01, 0xec], &[0x01, 0xcc]),
        what: "bnez to beqz: whether the lock of an output has args",
        prove: |files| claims::identity::prove(files, IckbLogic),
        statement: "empty_args_ickb_logic",
        confirm: |c, d, seed, m| function(EmptyArgs::<0>, c, d, seed, m),
    },
    Control {
        script: IckbLogic,
        at: 0x1663c,
        bytes: (&[0x93, 0x82, 0x09, 0xf0], &[0x93, 0x82, 0xf9, 0xef]),
        what: "addi t0, s3, -256 to -257: room for the second part of a long lock",
        prove: |files| claims::identity::prove(files, IckbLogic),
        statement: "empty_args_ickb_logic",
        confirm: |c, d, seed, m| function(EmptyArgs::<0>, c, d, seed, m),
    },
    Control {
        script: IckbLogic,
        at: 0x16aae,
        bytes: (&[0xc1, 0x06], &[0xa1, 0x06]),
        what: "addi a3, a3, 16 to 8: how far a turn of memcpy moves on",
        prove: |files| claims::any_length::prove_one(&Code::new(files, IckbLogic)),
        statement: "memcpy_any",
        confirm: |c, d, seed, m| function(Copy, c, d, seed, m),
    },
    Control {
        script: IckbLogic,
        at: 0x16a58,
        bytes: (&[0x13, 0x07, 0x07, 0x02], &[0x13, 0x07, 0x87, 0x02]),
        what: "addi a4, a4, 32 to 40: how far a turn of memset moves on",
        prove: |files| claims::any_length::prove_one(&Code::new(files, IckbLogic)),
        statement: "memset_any",
        confirm: |c, d, seed, m| function(Fill, c, d, seed, m),
    },
    Control {
        script: IckbLogic,
        at: 0x198b0,
        bytes: (&[0x93, 0xd7, 0x86, 0x01], &[0x93, 0xd7, 0x96, 0x01]),
        what: "srli 24 to 25: a rotation in the hash",
        prove: claims::token_hash::prove,
        statement: "hash",
        confirm: |c, d, seed, m| function(Blake2b, c, d, seed, m),
    },
    Control {
        script: IckbLogic,
        at: 0x17576,
        bytes: (&[0x23, 0x80, 0xa5, 0x00], &[0x13, 0x00, 0x00, 0x00]),
        what: "sb to nothing: a block cut from a larger one isn't marked as used",
        prove: allocator_sample,
        statement: "allocator_ickb_logic",
        confirm: random_calls,
    },
    Control {
        script: IckbLogic,
        at: 0x17702,
        bytes: (&[0x3d, 0xe2], &[0x3d, 0xc2]),
        what: "bnez to beqz: a freed block joins a neighbour in use",
        prove: allocator_sample,
        statement: "allocator_ickb_logic",
        confirm: random_calls,
    },
];

impl Control {
    /// The files with the change in them.
    pub fn changed(&self, deployed: &Files) -> Files {
        let mut file = deployed.get(self.script).to_vec();
        let elf = Elf::new(&file);
        let code = elf.code();
        let start = file.windows(code.data.len()).position(|w| w == code.data).unwrap();
        let place = start + (self.at - code.start) as usize;
        let place = &mut file[place..place + self.bytes.0.len()];
        assert_eq!(place, self.bytes.0, "the deployed bytes at {:#x}", self.at);
        place.copy_from_slice(self.bytes.1);
        deployed.with(self.script, file)
    }

    /// What goes wrong in ckb-vm, or why it doesn't confirm the failure of the proof.
    pub fn confirm(&self, deployed: &Files, seed: u64, model: Option<&Model>) -> Result<String, String> {
        (self.confirm)(&self.changed(deployed), deployed, seed, model)
    }
}
