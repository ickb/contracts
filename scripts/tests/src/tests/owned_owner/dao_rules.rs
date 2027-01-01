use super::*;

/// Asserts that the scripts refuse the transaction with `err_code`, and the node by its own `node_rule`.
fn refused_by_both(spec: &TxSpec, context: &mut Context, node_rule: &str, err_code: i8) {
    let tx = spec.build(context);
    let result = context.verify_where_node_also_rejects(&tx, MAX_CYCLES, node_rule);
    assert_script_error(result.expect_err("the scripts refuse the transaction"), err_code);
}

// A claim pays the unused capacity grown by the rates, rounded down, plus the occupied capacity as it was: the pool lock and Owned Owner have the same size, so none of it earns interest. One shannon more is refused.
#[test]
fn a_claim_pays_the_maximum_withdraw_to_the_shannon() {
    const RATE: u64 = 11_234_567_890_123_457;
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let occupied = env.deposit(&env.ickb, 0).capacity;
    for unused in [1_000 * CKB, 1_000 * CKB + 1, 99_999_999_999_999, 1_000_000 * CKB] {
        for (deposited, requested) in [(RATE, 11_345_678_901_234_567), (RATE, RATE), (RATE, RATE + 1), (GENESIS_AR, 2 * GENESIS_AR - 1)] {
            let mut claim = whole_claim(&env);
            let request_block = gen_header(2_000_610, requested, 575, 2_000_000, 1100);
            claim.inputs[0].cell.capacity = occupied + unused;
            claim.inputs[0].header = Some(request_block.clone());
            claim.header_deps = vec![request_block, gen_header(1554, deposited, 35, 1000, 1000)];
            let grown = (u128::from(unused) * u128::from(requested) / u128::from(deposited)) as u64;
            claim.outputs[0].cell.capacity = occupied + grown + claim.inputs[1].cell.capacity;
            claim.verify(&mut context).expect("the exact maximum");
            claim.outputs[0].cell.capacity += 1;
            refused_by_both(&claim, &mut context, "Overflow", ERROR_DAO_INCORRECT_CAPACITY);
        }
    }
}

// The deposit sits 554/1000 into epoch 35. Its request can wait any number of cycles and sit in an epoch of another length: the claim opens at the first end of a cycle that the request didn't pass.
#[test]
fn a_claim_opens_at_the_end_of_the_cycle_of_its_request() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    for (requested, cycles) in [((35, 555, 1_000), 1), ((215, 277, 500), 1), ((215, 278, 500), 2), ((395, 554, 1_000), 2), ((395, 555, 1_000), 3)] {
        let mut claim = whole_claim_requested_in(&env, requested);
        claim.inputs[0].since = epoch_since(35 + 180 * cycles, 553, 1_000);
        claim.fail(&mut context, ERROR_DAO_INCORRECT_SINCE);
        claim.inputs[0].since = epoch_since(35 + 180 * cycles, 554, 1_000);
        claim.verify(&mut context).unwrap_or_else(|e| panic!("{requested:?}: {e}"));
    }
}

// The `since` of a claim may name the end of the cycle in any fraction, or any later epoch. It can't be zero, a block number, a timestamp or a relative epoch.
#[test]
fn a_claim_since_is_an_absolute_epoch_from_the_cycle_end_on() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let mut claim = whole_claim_requested_in(&env, (35, 555, 1_000));
    for since in [epoch_since(215, 277, 500), epoch_since(216, 0, 0), epoch_since(216, 0, 1), epoch_since(10_000, 0, 1)] {
        claim.inputs[0].since = since;
        claim.verify(&mut context).unwrap_or_else(|e| panic!("{since:#x}: {e}"));
    }
    let relative = 0x80 << 56 | epoch_since(216, 0, 1);
    for since in [epoch_since(215, 0, 1), 0, 20_000_000, 0x40 << 56 | 1_900_000_000, relative] {
        claim.inputs[0].since = since;
        claim.fail(&mut context, ERROR_DAO_INCORRECT_SINCE);
    }
    claim.inputs[0].since = epoch_since(300, 5, 5);
    refused_by_both(&claim, &mut context, "invalid since", ERROR_DAO_INCORRECT_EPOCH);
}

// With a DAO cell on either side a transaction has at most 64 outputs, the 64th included: here a withdrawal, then 64 new deposits with their receipt.
#[test]
fn withdrawals_and_deposits_stop_at_64_outputs() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let mut withdraw = withdrawal(&env, &env.user);
    withdraw.inputs.push(In::new(env.plain(10_000 * CKB)));
    withdraw.outputs.resize(64, env.plain(100 * CKB).into());
    withdraw.verify(&mut context).expect("64 outputs");
    withdraw.outputs.push(env.plain(100 * CKB).into());
    withdraw.fail(&mut context, ERROR_DAO_TOO_MANY_OUTPUT_CELLS);

    let mut outputs: Vec<Out> = vec![env.deposit(&env.ickb, 1_000 * CKB).into(); 64];
    outputs.push(env.receipt(64, 1_000 * CKB).into());
    let deposits = TxSpec { inputs: vec![In::new(env.plain(100_000 * CKB))], outputs, ..Default::default() };
    deposits.fail(&mut context, ERROR_DAO_TOO_MANY_OUTPUT_CELLS);
}

// A request repeats the capacity of the deposit at its index and names its block. The totals balance in every refused case.
#[test]
fn a_request_repeats_the_deposit_at_its_index() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let mut batch = withdrawals(&env, &[1_000 * CKB, 1_000 * CKB]);
    batch.inputs.push(In::new(env.udt(u128::from(2_000 * CKB))));
    batch.inputs.push(env.funding_input());
    batch.outputs.extend([env.owner(-2).into(), env.owner(-2).into()]);
    batch.verify(&mut context).expect("two requests at the indices of their deposits");

    let mut other_block = batch.clone();
    other_block.outputs.swap(0, 1);
    let mut too_small = batch;
    too_small.outputs[0].cell.capacity -= 1;
    too_small.outputs[1].cell.capacity += 1;
    let mut too_large = too_small.clone();
    too_large.outputs[0].cell.capacity += 2;
    too_large.outputs[1].cell.capacity -= 2;
    for spec in [other_block, too_small, too_large] {
        spec.fail(&mut context, ERROR_DAO_INVALID_WITHDRAWING_CELL);
    }
}

// iCKB takes a cell for a pool deposit only with 8 zero bytes and a DAO type without args. The DAO lets no other deposit be created, so none can enter the pool that iCKB wouldn't recognize.
#[test]
fn no_deposit_of_another_shape_can_be_created() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let create = |deposit: Cell| TxSpec { inputs: vec![In::new(env.plain(deposit.capacity))], outputs: vec![deposit.into()], ..Default::default() };
    // Under the pool lock without a receipt, no iCKB script runs and the DAO alone decides.
    let deposit = env.deposit(&env.ickb, 1_000 * CKB);
    create(deposit.clone()).verify(&mut context).expect("8 zero bytes");
    for len in [0, 7, 9, 16] {
        create(Cell { data: vec![0; len], ..deposit.clone() }).fail(&mut context, ERROR_DAO_SYSCALL);
    }
    let with_args = env.dao.clone().as_builder().args(Bytes::from(vec![0]).pack()).build();
    create(Cell { type_: Some(with_args), ..deposit }).fail(&mut context, ERROR_DAO_ARGS);
}

// The DAO reads the whole witness of a request into 32 KiB. The signature of a pool claim goes with the owner cell, whose witness has no such limit.
#[test]
fn only_the_witness_of_the_request_is_limited_to_32_kib() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let mut claim = whole_claim(&env);
    let index = WitnessArgs::from_slice(&header_dep_index_witness(1)).expect("witness args");
    let sized = |size: usize| {
        let with_lock = |len| index.clone().as_builder().lock(Some(Bytes::from(vec![1; len])).pack()).build().as_bytes();
        with_lock(size - with_lock(0).len())
    };
    claim.inputs[0].witness = sized(32_768);
    claim.inputs[1].witness = sized(50_000);
    claim.verify(&mut context).expect("32 KiB at the request, more at its owner");
    claim.inputs[0].witness = sized(32_769);
    claim.fail(&mut context, ERROR_DAO_WITNESS_TOO_LONG);
}

// The node takes request data in a DAO output only with a deposit at the same index.
#[test]
fn the_node_checks_the_data_of_every_dao_output() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let header = deposit_header(1554);
    let deposit = env.deposit(&env.ickb, 1_000 * CKB);
    let room = env.plain(200 * CKB);
    let mut verify = |position: usize, other: usize, lock: &Script| {
        let mut spec = TxSpec {
            inputs: (0..64).map(|_| In::new(room.clone())).collect(),
            outputs: vec![room.clone().into(); 64],
            header_deps: vec![header.clone()],
        };
        spec.inputs[position] = In::new(deposit.clone()).in_block(&header);
        spec.outputs[position] = owned(&env, deposit.capacity, 1554).into();
        spec.inputs[1].cell = Cell { capacity: room.capacity, ..env.udt(u128::from(1_000 * CKB)) };
        spec.outputs[1] = Cell { capacity: room.capacity, ..env.owner(position as i32 - 1) }.into();
        spec.inputs[other].cell.capacity = deposit.capacity;
        spec.outputs[other] = Cell { lock: lock.clone(), ..owned(&env, deposit.capacity, 1000) }.into();
        let tx = spec.build(&mut context);
        context.verify_where_node_also_rejects(&tx, MAX_CYCLES, &format!("The DAO output data at index {other} "))
    };
    for (position, other) in [(0, 32), (40, 8), (31, 63)] {
        verify(position, other, &env.user).unwrap_or_else(|e| panic!("{position} {other}: {e}"));
    }
    for (position, other) in [(0, 31), (0, 33), (40, 7)] {
        assert_script_error(verify(position, other, &env.user).unwrap_err(), ERROR_DAO_NEWLY_CREATED_CELL);
    }
    assert_script_error(verify(0, 32, &env.ickb).unwrap_err(), ERROR_SCRIPT_MISUSE);
}
