use super::*;
use ckb_testtool::ckb_script::{ScriptGroupType, TransactionScriptsVerifier, TxVerifyEnv};
use ckb_testtool::ckb_types::core::hardfork::{HardForks, CKB2021, CKB2023};
use ckb_chain_spec::consensus::ConsensusBuilder;
use std::fmt::Write as _;

// The comparison of the Lean model in `proofs/chain` with the deployed binaries: each fuzz transaction is
// written out cell by cell, followed by the exit code of every script group as the script verifier
// of the node runs it on the release binaries. The Lean `compare` executable reads the file,
// recomputes each modelled group with the functions its proofs are about and reports every
// disagreement. The proofs hold for the model, so this test is what ties them to the bytes.
//
// Scripts are written as `code:hash_type:args`: code 1 DAO, 2 ickb_logic, 3 xUDT, 4 owned_owner,
// 5 limit_order, any other code hash as 1000 + its first 4 bytes.

fn script_token(env: &Env, s: &Script) -> String {
    let code = s.code_hash();
    let id = if code == env.dao.code_hash() {
        1
    } else if code == env.ickb.code_hash() {
        2
    } else if code == env.xudt.code_hash() {
        3
    } else if code == env.owned_owner.code_hash() {
        4
    } else if code == env.limit_order.code_hash() {
        5
    } else {
        1000 + u64::from(u32::from_le_bytes(code.as_slice()[..4].try_into().expect("4 bytes")))
    };
    let hash_type: u8 = s.hash_type().into();
    format!("{id}:{hash_type}:{}", hex_or_dash(&s.args().raw_data()))
}

fn hex_or_dash(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        "-".to_string()
    } else {
        hex::encode(bytes)
    }
}

fn cell_tokens(env: &Env, c: &Cell) -> String {
    format!(
        "{} {} {} {}",
        c.capacity,
        script_token(env, &c.lock),
        c.type_.as_ref().map_or("-".to_string(), |t| script_token(env, t)),
        hex_or_dash(&c.data)
    )
}

/// Every script group's exit code (0 accepted, `x` when the VM stops without an exit code).
fn group_results(context: &Context, tx: &TransactionView) -> Option<Vec<(ScriptGroupType, Script, String)>> {
    let meta = |out_point: OutPoint| {
        let (cell, data) = context.cells.get(&out_point)?;
        let mut meta = CellMetaBuilder::from_cell_output(cell.clone(), data.clone()).out_point(out_point.clone());
        if let Some(info) = context.transaction_infos.get(&out_point) {
            meta = meta.transaction_info(info.clone());
        }
        Some(meta.build())
    };
    let resolved_inputs = tx.inputs().into_iter().map(|i| meta(i.previous_output())).collect::<Option<Vec<_>>>()?;
    let resolved_cell_deps = tx.cell_deps().into_iter().map(|d| meta(d.out_point())).collect::<Option<Vec<_>>>()?;
    let rtx = ResolvedTransaction { transaction: tx.clone(), resolved_cell_deps, resolved_inputs, resolved_dep_groups: Vec::new() };
    let consensus = ConsensusBuilder::default()
        .hardfork_switch(HardForks { ckb2021: CKB2021::new_dev_default(), ckb2023: CKB2023::new_dev_default() })
        .build();
    let tip = HeaderBuilder::default().number(0).build();
    let verifier = TransactionScriptsVerifier::new(
        Arc::new(rtx),
        context.clone(),
        Arc::new(consensus),
        Arc::new(TxVerifyEnv::new_submit(&tip)),
    );
    let mut results = Vec::new();
    for (hash, group) in verifier.groups() {
        let code = match verifier.verify_single(group.group_type, hash, FUZZ_MAX_CYCLES) {
            Ok(_) => "0".to_string(),
            Err(err) => {
                let text = err.to_string();
                text.split("error code ").nth(1).and_then(|s| s.split(' ').next()).map_or("x".to_string(), |c| c.to_string())
            }
        };
        results.push((group.group_type, group.script.clone(), code));
    }
    Some(results)
}

fn dump_case(out: &mut String, case_seed: u64, max_mutations: u64) -> bool {
    let mut rng = Rng(case_seed);
    // Deployment out points from a fixed seed, so the same case seed writes the same bytes.
    let mut context = Context::new_with_deterministic_rng();
    let env = Env::new(&mut context);
    let (mut spec, _) = generate_case(&mut rng, &env);
    let mutations = if rng.chance(1, 5) { 0 } else { rng.range(1, max_mutations) };
    for _ in 0..mutations {
        mutate(&mut rng, &env, &mut spec);
    }
    spec.balance();
    // The same cell spent twice is no transaction; the scripts never see one.
    let mut points: Vec<_> = spec.inputs.iter().map(|i| i.out_point.as_bytes()).collect();
    points.sort();
    if points.windows(2).any(|p| p[0] == p[1]) {
        return false;
    }
    let tx = spec.build(&mut context);
    let Some(results) = group_results(&context, &tx) else {
        return false;
    };
    let unlisted = gen_header(1_999, GENESIS_AR, 35, 1000, 1000);
    let mut headers: Vec<Byte32> = Vec::new();
    let mut id = |h: &HeaderView| match headers.iter().position(|x| *x == h.hash()) {
        Some(i) => i,
        None => {
            headers.push(h.hash());
            headers.len() - 1
        }
    };
    writeln!(out, "T {case_seed:#x} {}", hex::encode(env.xudt.args().raw_data())).expect("write");
    for i in &spec.inputs {
        let h = i.header.as_ref().unwrap_or(&unlisted);
        let index: u32 = i.out_point.index().unpack();
        writeln!(
            out,
            "I {} {index} {} {} {}",
            hex::encode(i.out_point.tx_hash().as_slice()),
            id(h),
            extract_dao_data(h.dao()).0,
            cell_tokens(&env, &i.cell)
        )
        .expect("write");
    }
    for o in &spec.outputs {
        writeln!(out, "O {}", cell_tokens(&env, &o.cell)).expect("write");
    }
    for h in &spec.header_deps {
        writeln!(out, "D {}", id(h)).expect("write");
    }
    for (group_type, script, code) in results {
        let role = if group_type == ScriptGroupType::Lock { "L" } else { "T" };
        writeln!(out, "G {role} {} {code}", script_token(&env, &script)).expect("write");
    }
    writeln!(out, "E").expect("write");
    true
}

#[test]
#[ignore]
fn dump_fuzz_cases_for_the_lean_model() {
    let path = std::env::var("ICKB_MODEL_DUMP").expect("ICKB_MODEL_DUMP: output file");
    let seed = env_u64("ICKB_FUZZ_SEED").unwrap_or(DEFAULT_SEED);
    let cases = env_u64("ICKB_FUZZ_CASES").unwrap_or(DEFAULT_CASES);
    let max_mutations = env_u64("ICKB_MODEL_MUTATIONS").unwrap_or(3);
    let mut master = Rng(seed);
    let mut out = String::new();
    let mut written = 0;
    for _ in 0..cases {
        if dump_case(&mut out, master.next(), max_mutations) {
            written += 1;
        }
    }
    std::fs::write(&path, out).expect("write dump");
    println!("model dump: seed {seed:#x}, {cases} cases, {written} written to {path}");
}
