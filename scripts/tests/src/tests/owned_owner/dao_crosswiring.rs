use super::*;

/// Phase 1 withdrawing deposits of `amount1` and `amount2` with user1's xUDT, where the owner cells
/// after both requests give user1 the first request and user2 the second.
fn crosswired(env: &Env, user1_lock: &Script, user2_lock: &Script, amount1: u64, amount2: u64) -> TxSpec {
    let mut spec = withdrawals(env, &[amount1, amount2]);
    spec.inputs.push(In::new((env).udt(u128::from(amount1 + amount2)).under(user1_lock)));
    spec.inputs.push((env).funding_input());
    spec.outputs.push((env).owner(-1).under(user1_lock).into());
    spec.outputs.push((env).owner(-3).under(user2_lock).into());
    spec
}

// The DAO refuses a layout whose second request left the index of its deposit, whether its owner cells cross or not. So its index rule is no protection against crossed owners: the aligned batch below passes.
#[test]
fn dao_refuses_a_request_off_its_deposits_index_whatever_its_owner() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    for (first_owner, last_owner) in [(1, -3), (-1, -1)] {
        let mut spec = withdrawals(&env, &[1_000 * CKB, 1_100 * CKB]);
        spec.inputs.push(In::new(env.udt(u128::from(2_100 * CKB))));
        spec.inputs.push(env.funding_input());
        spec.outputs.insert(1, env.owner(first_owner).into());
        spec.outputs.push(env.owner(last_owner).into());
        let tx = spec.build(&mut context);
        // The node's DAO rule pairs a request with the deposit at its index, the same rule under test.
        assert_script_error(context.verify_where_node_also_rejects(&tx, MAX_CYCLES, "The DAO output data at index 2").unwrap_err(), ERROR_DAO_INVALID_WITHDRAWING_CELL);
    }
}

// This two-way batch keeps DAO index rules satisfied, so weak phase 1 input locks are enough to rotate later claim ownership.
#[test]
fn weak_lock_valid_dao_batch_can_crosswire_claims() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let user1_lock = named_always_success_lock(&mut context, b"user1");
    let user2_lock = named_always_success_lock(&mut context, b"user2");
    crosswired(&env, &user1_lock, &user2_lock, 1_000 * CKB, 1_100 * CKB)
        .verify(&mut context)
        .expect("under weak input locks, owned_owner accepts crosswired owner assignments when DAO index rules are still satisfied");
}

// The later phase 2 claim follows the crosswired owner cell, not the user's intended pairing, once phase 1 accepted the weak-lock batch.
#[test]
fn weak_lock_crosswired_batch_reassigns_phase2_claims() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let user1_lock = named_always_success_lock(&mut context, b"user1");
    let user2_lock = named_always_success_lock(&mut context, b"user2");
    let create = crosswired(&env, &user1_lock, &user2_lock, 1_000 * CKB, 1_200 * CKB);
    let live = create.accept(&mut context, "under weak input locks, the crosswired phase1 batch should verify");

    let withdraw_header2 = withdraw_header(2_000_621);
    TxSpec {
        inputs: vec![claim(live[1].clone(), &withdraw_header2, 0x2003e802340002f3, 1), live[2].clone()],
        outputs: vec![plain(&user1_lock, claim_capacity(&live[1].cell)).into()],
        header_deps: vec![withdraw_header2, deposit_header(1555)],
    }
    .verify(&mut context)
    .expect("under weak input locks, user1's owner cell should successfully claim the crosswired second withdrawal request");

    let withdraw_header1 = withdraw_header(2_000_610);
    TxSpec {
        inputs: vec![claim(live[0].clone(), &withdraw_header1, 0x2003e800000002f4, 1), live[2].clone()],
        outputs: vec![plain(&user1_lock, claim_capacity(&live[0].cell)).into()],
        header_deps: vec![withdraw_header1, deposit_header(1554)],
    }
    .fail(&mut context, ERROR_OWNED_OWNER_MISMATCH);
}

// The same weak-lock claim rotation generalizes beyond two users: a three-way phase 1 crosswire can rotate later phase 2 ownership.
#[test]
fn weak_lock_three_way_crosswire_rotates_claims() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let user1_lock = named_always_success_lock(&mut context, b"user1");
    let user2_lock = named_always_success_lock(&mut context, b"user2");
    let user3_lock = named_always_success_lock(&mut context, b"user3");

    let mut create = withdrawals(&env, &[1_000 * CKB, 1_100 * CKB, 1_200 * CKB]);
    create.inputs.push(In::new(env.udt(u128::from(3_300 * CKB)).under(&user1_lock)));
    create.inputs.push(env.funding_input());
    for (lock, distance) in [(&user1_lock, -2), (&user2_lock, -2), (&user3_lock, -5)] {
        create.outputs.push(Cell { capacity: 200 * CKB, ..env.owner(distance).under(lock) }.into());
    }
    let live = create.accept(&mut context, "under weak input locks, owned_owner accepts a three-way crosswired withdrawal batch when DAO index rules still hold");

    let withdraw_header2 = withdraw_header(2_000_621);
    let claim_of = |owner: &In, lock: &Script| TxSpec {
        inputs: vec![claim(live[1].clone(), &withdraw_header2, 0x2003e802340002f3, 1), owner.clone()],
        outputs: vec![plain(lock, claim_capacity(&live[1].cell)).into()],
        header_deps: vec![withdraw_header2.clone(), deposit_header(1555)],
    };
    claim_of(&live[3], &user1_lock)
        .verify(&mut context)
        .expect("under weak input locks, user1 should successfully claim user2's withdrawal request from a three-way crosswired batch");
    claim_of(&live[4], &user2_lock).fail(&mut context, ERROR_OWNED_OWNER_MISMATCH);
}
