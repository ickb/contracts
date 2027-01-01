use super::*;

// An xUDT whose args start with the ickb_logic hash but aren't the iCKB args is another token, which ickb_logic ignores while xUDT still takes ickb_logic for its owner. So whoever makes ickb_logic run mints it without limit: any extra byte leaves the flag of iCKB, which counts a redeemed receipt; no flag at all counts a withdrawal; the output-type flag counts a new deposit. The same transactions with one more unit of the real iCKB are refused.
#[test]
fn tokens_whose_args_only_start_like_ickb_mint_without_limit() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let amount = 1_000 * CKB;
    let redemption = mint(&env, env.receipt(1, amount), u128::from(amount), true);
    let header = gen_header(1554, GENESIS_AR, 35, 1000, 1000);
    let deposit = env.deposit(&env.ickb, amount);
    let withdrawal = TxSpec {
        inputs: vec![In::new(deposit.clone()).in_block(&header), In::new(env.udt(u128::from(amount))), env.funding_input()],
        outputs: vec![request(&deposit, &env.owned_owner, 1554).into(), env.owner(-1).into()],
        header_deps: vec![header],
    };
    let new_deposit = TxSpec {
        inputs: vec![In::new(env.plain(2_000 * CKB))],
        outputs: vec![deposit.into(), env.receipt(1, amount).into()],
        ..Default::default()
    };
    let flows: [(TxSpec, &[u8]); 3] = [(redemption, &[0, 0, 0, 0x80, 0xaa]), (withdrawal, &[]), (new_deposit, &[0, 0, 0, 0x40])];
    for (flow, suffix) in flows {
        let args = [env.ickb.calc_script_hash().as_slice(), suffix].concat();
        let token = data1_script(&mut context, "xudt", args.into());
        let beside = |cell: Cell| {
            let mut spec = flow.clone();
            spec.outputs.push(cell.into());
            spec
        };
        let minted = Cell { type_: Some(token), ..env.udt(u128::MAX) }.sized();
        beside(minted).verify(&mut context).unwrap_or_else(|e| panic!("args ending in {suffix:?}: {e}"));
        // In the deposit xUDT refuses it as well, and either script may be reported.
        let refused = beside(env.udt(1)).verify(&mut context).expect_err("one more unit of iCKB");
        assert_script_error_in(refused, &[ERROR_AMOUNT_MISMATCH, ERROR_XUDT_AMOUNT]);
    }
}
