use super::*;
use ckb_testtool::ckb_script::{ScriptError, ScriptGroupType, TransactionScriptsVerifier, TxVerifyEnv};
use ckb_testtool::ckb_types::core::EpochNumberWithFraction;

/// Runs only the group of `xudt`, so its own verdict shows whatever the other scripts decide:
/// the cycles it takes, or its exit code.
fn xudt_alone(context: &Context, tx: &TransactionView, xudt: &Script) -> Result<u64, i8> {
    assert_eq!(context.node_rejection(tx), None);
    let meta = |out_point: OutPoint| {
        let (cell, data) = context.get_cell(&out_point).expect("live cell");
        CellMetaBuilder::from_cell_output(cell, data).out_point(out_point).build()
    };
    let resolved = ResolvedTransaction {
        transaction: tx.clone(),
        resolved_cell_deps: tx.cell_deps_iter().map(|dep| meta(dep.out_point())).collect(),
        resolved_inputs: tx.input_pts_iter().map(meta).collect(),
        resolved_dep_groups: Vec::new(),
    };
    // An epoch past both hard forks, which data1 needs.
    let tip = HeaderBuilder::default().epoch(EpochNumberWithFraction::new(20_000, 0, 1)).build();
    TransactionScriptsVerifier::new(Arc::new(resolved), context.clone(), mainnet(), Arc::new(TxVerifyEnv::new_submit(&tip)))
        .verify_single(ScriptGroupType::Type, &xudt.calc_script_hash(), MAX_CYCLES)
        .map_err(|error| match error {
            ScriptError::ValidationFailure(_, code) => code,
            other => panic!("xUDT stopped without an exit code: {other}"),
        })
}

/// One iCKB unit in, two out.
fn growth(env: &Env) -> TxSpec {
    TxSpec { inputs: vec![In::new(env.udt(1)), env.funding_input()], outputs: vec![env.udt(2).into()], ..Default::default() }
}

// Grow the supply beside every script that comes close to ickb_logic, as input lock, input type, output type and output lock: its code under other args or hash types, the other iCKB scripts, the DAO, xUDT itself. xUDT compares whole script hashes, so it keeps its amount check each time. It also keeps it beside the genuine ickb_logic as an output lock, which never runs.
#[test]
fn supply_does_not_grow_beside_a_look_alike_of_ickb_logic() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let mut look_alikes = env.script_pool();
    look_alikes.push(env.ickb.clone().as_builder().hash_type(ScriptHashType::Data).build());
    for script in look_alikes {
        let locked = plain(&script, 1_000 * CKB);
        let typed = Cell { type_: Some(script.clone()), data: vec![0; 16], ..env.plain(500 * CKB) };
        let mut places = vec![("output lock", vec![], vec![locked.clone()])];
        if script != env.ickb {
            places.extend([("input lock", vec![locked], vec![]), ("input type", vec![typed.clone()], vec![]), ("output type", vec![], vec![typed])]);
        }
        for (place, inputs, outputs) in places {
            let mut spec = growth(&env);
            spec.inputs.extend(inputs.into_iter().map(In::new));
            spec.outputs.extend(outputs.into_iter().map(Out::from));
            let tx = spec.build(&mut context);
            assert_eq!(xudt_alone(&context, &tx, &env.xudt), Err(ERROR_XUDT_AMOUNT), "{place} {script}");
        }
    }
}

// Grow the supply beside a genuine ickb_logic output type, the receipt of a valid deposit: iCKB leaves that owner flag of xUDT off, so xUDT refuses as well as ickb_logic. The same deposit without the growth passes.
#[test]
fn supply_does_not_grow_beside_a_new_receipt() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let amount = 1_000 * CKB;
    let mut spec = growth(&env);
    spec.inputs.push(In::new(env.plain(3_000 * CKB)));
    spec.outputs.extend([env.deposit(&env.ickb, amount).into(), env.receipt(1, amount).into()]);
    let tx = spec.build(&mut context);
    assert_eq!(xudt_alone(&context, &tx, &env.xudt), Err(ERROR_XUDT_AMOUNT));
    assert_script_error_in(context.verify(&tx, MAX_CYCLES).expect_err("the supply grows"), &[ERROR_XUDT_AMOUNT, ERROR_AMOUNT_MISMATCH]);
    spec.outputs[0] = env.udt(1).into();
    spec.verify(&mut context).expect("a deposit beside an even transfer");
}

// The two routes iCKB does use: with ickb_logic as an input type or an input lock, xUDT accepts any amount and leaves the verdict to ickb_logic, which runs in the same transaction and refuses.
#[test]
fn the_input_routes_hand_the_verdict_to_ickb_logic() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let amount = 1_000 * CKB;
    let by_type = mint(&env, env.receipt(1, amount), u128::from(amount) + 1, true);
    let mut by_lock = growth(&env);
    by_lock.inputs.push(In::new(plain(&env.ickb, amount)));
    for (spec, code) in [(by_type, ERROR_AMOUNT_MISMATCH), (by_lock, ERROR_SCRIPT_MISUSE)] {
        let tx = spec.build(&mut context);
        xudt_alone(&context, &tx, &env.xudt).expect("xUDT leaves the amount to its owner");
        fail(&context, &tx, code);
    }
}
