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

// The witness names the deposit header with an 8-byte index, of which NervosDAO reads the lowest byte only. The node reads all 8. So a claim with its deposit header at index 256 fails, and passes once that header moves to the front.
#[test]
fn a_claim_needs_its_deposit_header_within_the_first_256() {
    let mut context = Context::default();
    let env = Env::new(&mut context);
    let mut claim = whole_claim(&env);
    // Unused headers between the withdrawing block at 0 and the deposit block, now at 255.
    claim.header_deps.splice(1..1, (0..254).map(|k| deposit_header(1_600 + k)));
    claim.inputs[0].witness = header_dep_index_witness(255);
    claim.verify(&mut context).expect("the deposit header at 255");
    claim.header_deps.insert(1, deposit_header(1_599));
    claim.inputs[0].witness = header_dep_index_witness(256);
    claim.fail(&mut context, ERROR_DAO_INVALID_WITHDRAW_BLOCK);
    claim.header_deps.swap(1, 256);
    claim.inputs[0].witness = header_dep_index_witness(1);
    claim.verify(&mut context).expect("the same headers with the deposit's first");
}
