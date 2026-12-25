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
