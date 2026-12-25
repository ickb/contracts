use super::*;

// NervosDAO rounds the time from deposit to request up to whole cycles of 180 epochs. A request in the block where the first cycle ends is claimable right there; one block later it is accepted all the same, then waits for the end of the second cycle.
#[test]
fn a_request_one_block_past_the_cycle_end_waits_another_cycle() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let first_cycle_end = 35 + 180;
    for (index, claimable) in [(554, first_cycle_end), (555, first_cycle_end + 180)] {
        let mut claim = whole_claim_requested_in(&env, (first_cycle_end, index, 1_000));
        claim.inputs[0].since = epoch_since(claimable, 553, 1_000);
        claim.fail(&mut context, ERROR_DAO_INCORRECT_SINCE);
        claim.inputs[0].since = epoch_since(claimable, 554, 1_000);
        claim.verify(&mut context).expect("claimable from the end of its cycle");
    }
}
