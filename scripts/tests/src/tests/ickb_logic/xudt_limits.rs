use super::*;

// xUDT keeps the lock hash of every transaction input, of any kind, in a table of 2,048: with one input more, no xUDT cell can move.
#[test]
fn a_transaction_with_xudt_holds_at_most_2048_inputs() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let mut inputs = vec![In::new(env.udt(5))];
    inputs.extend((1..2_048).map(|_| In::new(env.plain(100 * CKB))));
    let mut spec = TxSpec { inputs, outputs: vec![env.udt(5).into()], ..Default::default() };
    spec.verify(&mut context).expect("2,048 inputs");
    spec.inputs.push(env.funding_input());
    spec.fail(&mut context, ERROR_XUDT_TOO_MANY_LOCK);
}

// xUDT decodes the witness of its first input before it checks amounts. A witness it can decode, or an empty one, leaves the verdict to that check. One it can't decode stops the script with the decoder's error, even for a transfer that adds nothing. So a witness can block a transfer, never let supply grow.
#[test]
fn a_witness_xudt_cannot_decode_blocks_even_a_plain_transfer() {
    const HUGE: usize = 590_000;
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let owner = xudt_owner_script_witness(env.ickb.clone());
    let owner_with_args = |len: usize| {
        let script = env.ickb.clone().as_builder().args(Bytes::from(vec![1; len]).pack()).build();
        witness_with_input_type(xudt_owner_script_witness(script))
    };
    let mut transfer = |witness: Bytes, after: u128| {
        let inputs = vec![In { witness, ..In::new(env.udt(1)) }];
        TxSpec { inputs, outputs: vec![env.udt(after).into()], ..Default::default() }.verify(&mut context)
    };
    let genuine = witness_with_input_type(owner.clone());
    let decoded = [
        ("no bytes", Bytes::new()),
        ("an empty WitnessArgs", empty_witness()),
        ("the owner script in the field for outputs", witness_with_output_type(owner)),
        // The script takes 53 bytes besides its args, and xUDT reads it into 32,768.
        ("an owner script that fills the buffer", owner_with_args(32_715)),
        ("an owner script one byte past the buffer", owner_with_args(32_716)),
        ("a huge owner script", owner_with_args(HUGE)),
    ];
    for (what, witness) in decoded {
        transfer(witness.clone(), 1).unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_script_error(transfer(witness, 2).expect_err(what), ERROR_XUDT_AMOUNT);
    }
    let undecodable = [
        ("a bare signature", vec![7; SIGNATURE_SIZE].into(), 5),
        ("four bytes", vec![0xff; 4].into(), 7),
        ("zeros", vec![0; SIGNATURE_SIZE].into(), 8),
        ("huge zeros", vec![0; HUGE].into(), 8),
        ("a header index in the field xUDT reads", header_dep_index_witness(0), 8),
    ];
    for (what, witness, code) in undecodable {
        for after in [1, 2] {
            assert_script_error(transfer(witness.clone(), after).expect_err(what), code);
        }
    }
    // Every truncation of the genuine owner witness and four changes to each of its bytes.
    let truncated = (0..genuine.len()).map(|len| genuine.slice(..len));
    let changed = (0..genuine.len()).flat_map(|at| {
        let genuine = genuine.to_vec();
        [0, 0xff, genuine[at] ^ 1, genuine[at].wrapping_add(4)].map(|value| {
            let mut witness = genuine.clone();
            witness[at] = value;
            Bytes::from(witness)
        })
    });
    for witness in truncated.chain(changed) {
        let error = transfer(witness, 2).expect_err("the supply grows");
        assert_script_error_in(error, &[ERROR_XUDT_AMOUNT, 5, 7, 8]);
    }
}

// Such a lock traps no xUDT cell: a plain cell of the same lock put first carries its signature, and the witness of the xUDT input stays empty. It has to be there: without it, xUDT reads the witness at the index of its first output, here the signature again.
#[test]
fn a_lock_with_another_witness_layout_moves_xudt_behind_a_plain_cell() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let signature = Bytes::from(vec![7; SIGNATURE_SIZE]);
    let signed = |cell| In { witness: signature.clone(), ..In::new(cell) };
    let transfer = |inputs| TxSpec { inputs, outputs: vec![env.udt(1).into()], ..Default::default() };
    transfer(vec![signed(env.udt(1)), In::new(env.plain(500 * CKB))]).fail(&mut context, 5);
    transfer(vec![signed(env.plain(500 * CKB)), In::new(env.udt(1))]).verify(&mut context).expect("the plain cell carries the signature");

    let tx = transfer(vec![signed(env.plain(500 * CKB)), In::new(env.udt(1))]).build(&mut context);
    let short = tx.as_advanced_builder().set_witnesses(vec![tx.witnesses().get(0).expect("signature")]).build();
    fail(&context, &short, 5);
}
