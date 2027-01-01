import Ickb.Example
/-
The axioms each result rests on. `lake build` prints them: `propext`, `Classical.choice` and
`Quot.sound` are the three every Lean development may use. Any other name, `sorryAx` first, would
be an unproved claim.
-/
open Ickb

#print axioms pool_backed
#print axioms step_pool_exact
#print axioms receipt_matches_deposits
#print axioms order_keeps_value
#print axioms genuine_spend
#print axioms lineage_owner_keeps_order
#print axioms master_spend_takes_a_naming_order
#print axioms stranded_for_good
#print axioms owner_has_pair
#print axioms pair_lockstep
#print axioms pair_spent_together
#print axioms pair_persists
#print axioms owned_paired_or_orphan
#print axioms orphan_created_without_script
#print axioms orphan_stuck
#print axioms valid_plus
#print axioms receipt_redeem_funded
#print axioms owner_claim_steps
#print axioms master_melt_steps
#print axioms master_melt_keeps_ickb
#print axioms Example.s3_exact
#print axioms Example.s4_surplus
#print axioms Example.s7_stranded
#print axioms Example.melted_order_not_genuine
#print axioms Example.s8_orphan
#print axioms Example.pair9
#print axioms Example.r10
#print axioms Example.fillA
#print axioms Example.rB
#print axioms Example.withdrawB
#print axioms Example.withdraw_without_burn_refused
#print axioms Example.redeem_unfunded
#print axioms Example.udt_cell_needs_126
