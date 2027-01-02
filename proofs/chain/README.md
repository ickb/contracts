# Chain Proof

The tests show what the deployed scripts answer on one transaction. This folder proves what follows for a whole chain: any number of cells, transactions and blocks, whatever every other script does.

The proofs are in [Lean 4](https://lean-lang.org). A Lean proof is a program that the Lean kernel checks step by step. So when the build passes, every statement below holds for the model, with no case left to trust. What stays to trust is that the model matches the chain: this page says what the model assumes, then how it is compared with the deployed bytes.

## The Model

- **Chain** ([`Chain.lean`](Ickb/Chain.lean), [`Step.lean`](Ickb/Step.lean)): cells with capacity, lock, type and data, each live cell with its out point plus the header of its block. A chain is any sequence of blocks or valid transactions from an empty state. Input locks run, types of inputs or outputs run, output locks never do.
- **Scripts** ([`Logic.lean`](Ickb/Logic.lean), [`Order.lean`](Ickb/Order.lean), [`Owned.lean`](Ickb/Owned.lean), [`Xudt.lean`](Ickb/Xudt.lean)): `ickb_logic`, `limit_order`, `owned_owner` and the iCKB `xUDT`, rewritten from their source in its own order. The first three return the exit code, `xUDT` only whether it accepts.
- **Every other script** is an unknown that may accept anything, the NervosDAO included. Each theorem holds for every choice of it, except the examples, where it accepts everything.

## What Is Proven

Names in code font are theorems. [`Axioms.lean`](Ickb/Axioms.lean) lists them all.

- **The pool is backed** ([`Pool.lean`](Ickb/Pool.lean)): on every chain, the iCKB supply plus the value of live receipts is at most the value of live pool deposits (`pool_backed`). When `ickb_logic` runs, the surplus stays the same (`step_pool_exact`). When it doesn't run, the pool stays backed too. The surplus can then grow, since a deposit created without a receipt adds to it (`Example.s4_surplus`).
- **Receipts match deposits** ([`Receipts.lean`](Ickb/Receipts.lean)): the transaction that created a live receipt also created, amount by amount, exactly the deposits its receipts count. Each has between 1,000 and 1,000,000 CKB of unused capacity and sits in the block of the receipt (`receipt_matches_deposits`).
- **Orders keep value** ([`Lineage.lean`](Ickb/Lineage.lean)): the real order of a master is the one minted beside it, then each order a fill continued it into. While the master is live, exactly one live cell is its real order, with the terms of the mint and at least its value at each of its prices (`order_keeps_value`). Whoever spends that cell without the master leaves a real order worth at least as much (`genuine_spend`).
- **False, LO-01:** that the cell a master melts is its real order. A melt only takes some order cell that names the master (`master_spend_takes_a_naming_order`, `Example.melted_order_not_genuine`). Once the master is gone, the real order never melts (`stranded_for_good`). It still fills, as the [stranding test](../../scripts/tests/src/tests/limit_order/fake_match_lineage.rs) shows.
- **Withdrawal claims stay paired** ([`Pairs.lean`](Ickb/Pairs.lean)): every live owner cell has exactly one owned cell, a live withdrawal request (`owner_has_pair`). The two are only spent together, so only by whoever unlocks the owner cell (`pair_spent_together`, `pair_lockstep`). No transaction of anyone else parts them (`pair_persists`).
- **False, the converse:** a cell under the `owned_owner` lock, created where the script didn't run, has no owner cell and can never be spent (`orphan_stuck`, `Example.s8_orphan`).
- **Holders can move** ([`Liveness.lean`](Ickb/Liveness.lean), [`Funded.lean`](Ickb/Funded.lean)): from any state, the modelled scripts accept three transactions of a holder. A live receipt from an earlier block is redeemed, with cells of the holder added to pay for it (`receipt_redeem_funded`). An owner cell is claimed with its request (`owner_claim_steps`). A master is melted with its real order (`master_melt_keeps_ickb`, `master_melt_steps`). This says nothing on capacity, fees, `since` or the NervosDAO, which the model leaves out.

[`Example.lean`](Ickb/Example.lean) runs eleven transactions through the model, each checked by the kernel: the flows, plus the false cases above.

## What Is Assumed

- **Hashes:** no two scripts share a hash, nor do two transactions.
- **Witness route:** a witness never turns on the owner mode of `xUDT` for iCKB. That route loads `ickb_logic` as a library, which fails since the binary has no symbol table ([witness tests](../../scripts/tests/src/tests/ickb_logic/xudt_owner_witness_fallback.rs)).
- **xUDT:** the rest of its owner mode and its amount check, as read from [`xudt_rce.c`](https://github.com/nervosnetwork/ckb-production-scripts/blob/abdcb117b512e35910fa8e30241a7a354e5cacf0/c/xudt_rce.c).
- **Consensus:** inputs are distinct live cells, a transaction hash never repeats, header deps are earlier blocks, an output holds its occupied capacity, the accumulated rate starts at 10^16 and never falls.
- **Genesis:** the chain starts with no cell of these four scripts and none typed by the NervosDAO. Any other cell changes nothing, since the model can create it too.
- **Left out:** cycles, memory, sizes and the 2,048-input limit of `xUDT` only refuse more. Capacity, fees, `since` and the NervosDAO rules are absent, so the model accepts more than the chain. More transactions give more chains, so what holds on every chain of the model holds on the real one. That doesn't carry over to the examples of what is false, which the suite runs on the binaries ([stranding](../../scripts/tests/src/tests/limit_order/fake_match_lineage.rs), [orphan](../../scripts/tests/src/tests/owned_owner/pair_formation.rs)), nor to the last result.

## The Model Against the Bytes

A test ties the model to the deployed binaries, not a proof. [`lean_model.rs`](../../scripts/tests/src/tests/fuzz/lean_model.rs) writes each transaction of the fuzzer with the exit code of every script group, as the script verifier of the node gives it on `scripts/build/release`. [`Compare.lean`](Compare.lean) recomputes each group with the functions the proofs are about, then compares which groups run and every exit code, for `xUDT` only whether it accepts.

Two runs of 30,000 cases give 59,072 transactions with 258,052 groups of the modelled scripts, of which the binaries reject 79,670. The model disagrees on none. Nine exit codes are never reached: 1 and 3 of `ickb_logic`, 1, 2, 6 and 19 of `limit_order`, 1, 2 and 3 of `owned_owner`. The model never gave them either.

The suite also runs the LO-01 chain of `Example.lean` on the binaries ([stranding test](../../scripts/tests/src/tests/limit_order/fake_match_lineage.rs)).

## Running

With podman, plus rustup for the comparison, from the root of the repository:

```bash
proofs/chain/run.sh proofs    # under a minute
proofs/chain/run.sh           # proofs, comparison and controls: about 12 minutes
```

Times are from a 24-core desktop. The second one counts the release build of the test suite. The first run also builds the image from the [`Containerfile`](Containerfile), about 10 minutes more: Lean 4.37.1, a 661 MB download pinned by checksum. What to expect:

- **Proofs:** 33 lines such as `'Ickb.pool_backed' depends on axioms: [propext, Classical.choice, Quot.sound]`, then `proofs: 33 results, no axiom beyond Lean's three`. Those three are the logic every Lean proof may use. Any other name there, `sorryAx` first, would mark a statement taken on trust.
- **Comparison:** two lines that end in `disagreements on which groups run 0, on exit codes 0`. `ICKB_FUZZ_CASES=300` gives a short run.
- **Controls:** seven lines with `caught`, then `controls: all 7 caught`.

## Seeing It Fail

A proof that can't fail shows nothing. So the controls weaken one rule of the model at a time, then build again. Four drop a check of a script: the receipt check of `ickb_logic`, the amount check of `xUDT`, the value check of `limit_order`, the owner count of `owned_owner`. Each time the proofs stop in the file that needs the rule, while the comparison finds from 424 to 2,440 groups where the binaries disagree. Three more weaken the chain itself or the cells a holder may add, which stops the proofs too.

To try one by hand, change a rule in a script file or a number in a statement of `Ickb/`, then run `proofs/chain/run.sh proofs`: the build names the first proof that fails.
