# iCKB Contracts Security Review

- **Review period:** 2026-05-01 to 2026-12-30. The review keeps evolving. The repository history records each revision.
- **Reviewed contracts commit:** [`454cfa9`](https://github.com/ickb/contracts/tree/454cfa966052a621c4e8b67001718c29ee8191a2). This is the last commit that changed `scripts/contracts/**` or `scripts/Cargo.toml`.
- **Executable evidence:** the current `scripts/tests/**` suite and `proofs/**` in this repository state.
- **Scope:** `iCKB Logic`, `Owned Owner`, `Limit Order` and the shared `utils` crate.
- **Cross-references:** the [iCKB whitepaper](https://github.com/ickb/whitepaper/blob/master/README.md) and the Nervos L1 reference implementations.
- **Prior external audit:** [Scalebit (2024-09-10)](https://scalebit.xyz/reports/20240911-ICKB-Final-Audit-Report.pdf). It reported three issues: two informational and one minor.

## Executive Summary

The review asks one question about the deployed scripts: does any transaction they accept break a protocol invariant? Four invariants carry the protocol:

1. [No iCKB from nothing](#invariant-1-no-ickb-from-nothing): iCKB supply moves only with the value of pool deposits and receipts.
2. [Receipts match deposits](#invariant-2-receipts-match-deposits): every receipt counts deposits created with it.
3. [Limit orders keep their value](#invariant-3-limit-orders-keep-their-value): a fill never lowers the value of an order at its own ratio.
4. [Withdrawal claims stay one to one](#invariant-4-withdrawal-claims-stay-one-to-one): each withdrawal request pairs with exactly one owner cell.

Each holds whenever its owning script runs. The one live issue, the known `Limit Order` confusion attack LO-01, comes from state created without running the scripts. The other limits are of the same kind or sit outside the contracts:

- Receiptless deposits enter the pool without running `iCKB Logic`. Their creator gives their iCKB value away. Whoever withdraws them can gain, always out of the CKB of that creator. No test shows theft or duplicated principal.
- The user lock binds recipients. The iCKB scripts don't. So integrations with locks that don't sign the whole transaction can have outputs redirected.
- One transaction can outgrow the memory of a script: 330 limit orders at once stop it in the worst order found. The same cells then move in smaller transactions.

The evidence binds to the code on chain: a byte-exact rebuild gives back the deployed binaries from this source. Every accepted transaction in the suite (hand-written scenarios, a structured fuzzer, an exhaustive small-scope search) goes through the same transaction verifiers the node runs, plus an invariant oracle. So does every committed transaction that touches the iCKB scripts, up to the blocks [Chain Replay](#chain-replay) names. None breaks an invariant. Two [proofs](#proofs) go further: the deployed machine code does what the source says for every amount, and the pool stays backed on chains of any length, in a model of the scripts.

Mutation testing measures how much a clean run proves. A trace of part of these runs shows which machine code they execute. The reachable parts it showed untested now have tests, while a reading of the rest found none that could change a verdict. The compiled-in dependencies were judged from their code. The known defects of the compiler were checked against the same bytes, though a few hundred reports stay [undecided](#compiler-defects). Liveness tests show that the most extreme states users reach through the scripts stay spendable within one block.

## Findings Summary

| ID    | Status | Component     | Finding                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| ----- | ------ | ------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| LO-01 | Known  | `Limit Order` | `limit_order` runs only when a transaction creates or spends a master cell or spends an order. A transaction that only creates order cells runs no check, because CKB [doesn't execute output locks](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/script/src/types.rs#L642-L666). So anyone can create phantom orders pointing at no master, or fake orders pointing at the live master of someone else. A fake order can trick the owner into melting it with their master, which strands their real order. |

## What Users and Integrators Must Know

Whoever builds on iCKB has to handle these limits, those that lose money first:

- **Create both halves together.** CKB [doesn't run output locks](#script-grouping). So a pool deposit without its receipt, a withdrawal request without its owner cell or an order without its master can pass, dry run included, and its value is lost to its maker ([orphan request test](scripts/tests/src/tests/owned_owner/pair_formation.rs)). Send nothing else to the three script locks.
- **Accept only wallet locks you know to sign the whole transaction.** The scripts never check who receives the outputs, so under any other lock whoever assembles the transaction can redirect them ([Authorization Boundary](#authorization-boundary)). Most wallet locks are also [named by `type`](https://github.com/ckb-devrel/ccc/blob/d656fd880516c57c4fd43bf22c3b557b1ba8131d/packages/core/src/client/clientPublicMainnet.advanced.ts#L157-L362): whoever can spend their code cell can change what they accept. Nobody can spend the one of secp256k1.
- **Recognize iCKB by its full type script hash,** [`0xd485c2271949c232e3f5d46128336c716f90bcbf3cb278696083689fbbcd407a`](https://github.com/ickb/whitepaper/blob/master/README.md#ickb-xudt-mainnet). Anyone can mint worthless tokens whose args only start with the `iCKB Logic` hash ([look-alike test](scripts/tests/src/tests/ickb_logic/look_alike_tokens.rs)). Check the hash on every cell an indexer returns: its type filter [matches by prefix](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/util/indexer/src/service.rs#L277-L298).
- **Melt only the real order.** Fakes can name the same master, so [follow the spends from the mint](#limits-lo-01). For iCKB orders with one price the iCKB SDK is enough: it may pick a fake, but only one worth at least the mint at the price of the order. It skips orders with two prices.
- **Wait for confirmations.** A redemption names the block of its deposit in its [`header_deps`](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0022-transaction-structure/0022-transaction-structure.md#header-deps). If a reorganization drops that block, the redemption is void, as is any payment made with its iCKB. The user can redeem again, whoever was paid has nothing.
- **Retry with one of the same inputs.** A transaction the pool refused because of a conflict [is kept](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/tx-pool/src/process.rs#L483-L491) and can still commit later. A second attempt should spend one of the user's own inputs of the first, so that only one can commit.
- **Request a withdrawal in time.** `NervosDAO` [rounds the lock time up](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c#L212-L240) to cycles of 180 epochs, about 30 days. A request that commits just after the cycle of its deposit ends locks the CKB for one more, without compensation ([late request test](scripts/tests/src/tests/owned_owner/claim_limits.rs)). Skip deposits near that end, and check again right before sending: a signed request doesn't expire.
- **Price an order for the time it may wait.** Its ratio is fixed, while the CKB value of iCKB [only grows](https://github.com/ickb/whitepaper/blob/master/README.md#ickbckb-exchange-rate-idea). So an old order sells iCKB too cheap, or offers too little for it and may never fill. Anyone who pays the transaction fees can move one with the same price both ways back and forth, each time to a new out point ([back-and-forth test](scripts/tests/src/tests/limit_order/match_progression.rs)).
- **Cancel an order by its newest cell.** A melt can spend the newest pending cell, which keeps the fills before it. A melt of an older cell has to replace the fills after it: it pays more than their fees, for [at most 100 transactions](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/tx-pool/src/pool.rs#L610-L624).
- **Don't count on a deposit that fits.** Deposits leave the pool whole, and anyone can add one of any size without a receipt, even worth 0 iCKB ([limits](#limits-1)). A holder with less iCKB than any is worth needs a buyer or has to add a deposit first. Up to about 1,000 CKB worth can still wait for a buyer ([exit alone](#liveness)).
- **Stay within 64 outputs and 2,048 inputs.** `NervosDAO` allows [64 outputs](#nervosdao-interaction) when a DAO cell is spent or created: 32 requests with their owner cells. `xUDT` allows [2,048 inputs](https://github.com/nervosnetwork/ckb-production-scripts/blob/26b0b4f15bb6eeb268b70d7ae006e244b7c06649/c/xudt_rce.c#L433) of any kind ([input count test](scripts/tests/src/tests/ickb_logic/xudt_limits.rs)).
- **Put deposit headers first in a claim.** `NervosDAO` reads [only the lowest byte](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c#L94) of their index, so they must sit at 0 to 255 ([header index test](scripts/tests/src/tests/owned_owner/claim_limits.rs)): at most 256 deposit blocks per claim.
- **Give `xUDT` a witness it can decode.** It refuses even a plain transfer when the witness of its first input holds a bare signature or an `input_type` for another script. A lock that signs in another format needs a plain cell of its own first, for the signature, plus an empty witness at the iCKB input, set before signing. Without it, `xUDT` reads the witness at the index of its first output ([witness tests](scripts/tests/src/tests/ickb_logic/xudt_limits.rs)).

## Protocol Model and Assumptions

iCKB is an inflation-protected CKB token (`xUDT`) that turns NervosDAO deposits into a liquid, fungible asset. The protocol owns all CKB deposits in a shared pool. Users deposit CKB and receive iCKB. Later they can burn iCKB to request the withdrawal of any deposit in that pool. The CKB comes at the end of the current 180-epoch cycle of that deposit.

Three on-chain scripts govern that flow:

1. **iCKB Logic:** lock of deposit cells, type of receipt cells. It enforces the balance equation and the deposit-receipt accounting.
2. **Owned Owner:** pairs withdrawal request cells with owner cells, so users can claim NervosDAO phase 2 withdrawals.
3. **Limit Order:** lets users exchange CKB and UDTs through orders, without handling NervosDAO and iCKB rules themselves.

### Key Flows

**Deposit (two phases):**

- Phase 1: CKB goes into NervosDAO deposit cells (lock = iCKB Logic, type = DAO). Receipts (type = iCKB Logic) track the deposits.
- Phase 2: receipts become iCKB `xUDT` tokens at the accumulated rate (AR) of the deposit block.

**Withdrawal:**

- Phase 1: burning iCKB releases deposits from the pool into NervosDAO withdrawal requests.
- Phase 2: standard NervosDAO withdrawal (outside iCKB scope).

A single transaction can combine these operations.

### Script Grouping

Each iCKB script has two roles: a lock on one kind of cell and a type on another. Whenever it runs in either role, it validates every cell of the transaction that uses it, not only its own group. The only states it can't check are those created by transactions where it doesn't run, because CKB doesn't execute output locks: fake orders (LO-01), receiptless deposits, plus cells under one of the three locks without the shape or the partner it expects. The last kind can never be spent, which strands only what its creator put there.

CKB groups scripts [by both hash and role](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/script/src/types.rs#L175-L176): lock groups come from input locks only, while type groups come from both input and output types ([`types.rs:642-666`](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/script/src/types.rs#L642-L666)). So a transaction that spends a deposit and also carries a receipt executes `iCKB Logic` twice, once per role. Both runs read the same cells (`Source::Input` and `Source::Output`, not group-local sources) with the same checks. CKB requires [every script group to pass](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/script/src/verify.rs#L180-L197), so one run can't pass while the other fails (scenario 5B).

### xUDT Owner Mode

Only two `xUDT` owner-mode routes are live in the deployed configuration. Both also execute `iCKB Logic`, so owner mode stays within iCKB accounting.

iCKB `xUDT` args are built as [`[ickb_logic_hash, XUDT_ARGS_FLAGS]`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L116-L126) with [`XUDT_ARGS_FLAGS = 0x80000000`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/constants.rs#L1-L2).

The [owner-mode update](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0052-extensible-udt/0052-extensible-udt.md#owner-mode-update) of RFC 0052 has four triggers: matching `input lock`, matching `input type`, matching `output type` and a witness `owner_script` whose hash matches the owner hash in args. The upstream [`xudt_rce.c` flag parsing](https://github.com/nervosnetwork/ckb-production-scripts/blob/26b0b4f15bb6eeb268b70d7ae006e244b7c06649/c/xudt_rce.c#L383-L458) enables `input lock` by default, `input type` when `flags & 0x80000000` is non-zero, `output type` only when `flags & 0x40000000` is non-zero. So under the iCKB args the live paths are:

- A receipt (input type = iCKB Logic): needed for phase 2 minting.
- A deposit (input lock = iCKB Logic): fires during withdrawal.

The [witness `owner_script` path](https://github.com/nervosnetwork/ckb-production-scripts/blob/26b0b4f15bb6eeb268b70d7ae006e244b7c06649/c/xudt_rce.c#L645-L649) loads the owner script [as a library](https://github.com/nervosnetwork/ckb-production-scripts/blob/26b0b4f15bb6eeb268b70d7ae006e244b7c06649/c/xudt_rce.c#L91-L113). Here that script can only be `iCKB Logic` itself, a [CKB entrypoint](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/main.rs#L23-L35) whose binary has no dynamic symbol table. So the loader stops, `xUDT` goes on to its amount check and refuses any growth. The [owner-witness tests](scripts/tests/src/tests/ickb_logic/xudt_owner_witness_fallback.rs) show it wherever `xUDT` reads this witness, with a loadable library as control. The [owner-route tests](scripts/tests/src/tests/ickb_logic/xudt_owner_routes.rs) show the same refusal beside look-alikes of `iCKB Logic`.

### NervosDAO Interaction

The [deposit phase 1 section of the iCKB whitepaper](https://github.com/ickb/whitepaper/blob/master/README.md#deposit-phase-1) pins `NervosDAO` to a [historical `dao.c`](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c). That version enforces the known [64-output-cell limit](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c#L565-L591) with an [`output_withdrawing_mask` bitset](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c#L445). iCKB inherits the limit as a platform constraint, but its own correctness doesn't depend on it.

Key constraints of that `dao.c`:

- A withdrawal request must sit at the [same output index](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c#L518-L523) as the consumed deposit.
- A withdrawal request must have [the same capacity as the deposit](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c#L356-L365).
- [`validate_withdrawing_cell`](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c#L339-L385) doesn't check the lock of a withdrawal request. Current CKB nodes still apply the [DaoScriptSizeVerifier](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/verification/src/transaction_verifier.rs#L865-L982): for deposits committed at or after block 10,000,000, the withdrawing lock must have exactly the serialized size of the consumed deposit lock. Older deposits are exempt.
- AR is read from [`deposit_data.dao[8]`](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c#L282-L283), matching the iCKB [`AR_OFFSET = 160 + 8`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/utils/src/utils.rs#L51).

### Header Access

Header access is why deposits take two phases. From [`script/src/syscalls/load_header.rs`](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/script/src/syscalls/load_header.rs):

- For `Source::Input`: it returns the header of the block holding the transaction that created the cell. That block hash must appear in [`header_deps`](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/script/src/syscalls/load_header.rs#L61-L66).
- For `Source::Output`: it always returns `INDEX_OUT_OF_BOUND` ([`load_header.rs:79`](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/script/src/syscalls/load_header.rs#L79)).

### Authorization Boundary

With the [lock script](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0022-transaction-structure/0022-transaction-structure.md#lock-script) / [type script](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0022-transaction-structure/0022-transaction-structure.md#type-script) split, the user lock enforces ownership while `ickb_logic` enforces value conservation. Its [balance equation](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L28-L34) and [cell classification](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L69-L81) never look at who receives the output `iCKB` or the phase-1 DAO claim.

Under the [current assumption that user locks bind the whole transaction](https://github.com/ickb/whitepaper/blob/master/README.md#ancillary-scripts), that split is acceptable: the user signature commits to the full transaction. The scripts can't check it. So an integration with a weaker lock, such as the delegated and `OTX` patterns the whitepaper warns about, inherits the reassignment below:

- **Weak locks:** recipients can be reassigned in both `iCKB Logic` and `Owned Owner` ([phase-2](scripts/tests/src/tests/ickb_logic/phase2_recipient_binding.rs) and [withdrawal](scripts/tests/src/tests/owned_owner/weak_lock_output_rebinding.rs) weak-lock redirect tests).
- **Signed transactions:** once `sighash` binds the full transaction, the same redirects fail, in phase-2 minting and in withdrawals, alone or mixed (sighash binding tests in the same two files).
- **Witness binding:** the [later-group and noncontiguous input-group signing tests](scripts/tests/src/tests/signing.rs) run the `secp256k1_blake160_sighash_all` lock and confirm which witnesses its signature covers.

The iCKB interface offers [every signer of the CCC library](https://github.com/ickb/stack/blob/92d7178bad89071a09563c6e70e00548a911c675/interface/src/app/Interface.tsx#L14-L27). This repository tests the binding of secp256k1 only (see [what else ran](#also-run-not-in-this-repository)). An app should accept only locks it knows, since a wallet pairing may bring any other.

## How the Deployed Bytes Were Tested

The deployment can't be patched ([Non-Upgradable Deployment](#non-upgradable-deployment)), so every result here is evidence about the bytes on chain, not regression protection. No check below found the deployed scripts accepting a transaction that breaks an invariant.

### Reference Repositories

| Repository                                                                                                                                    | Commit                                                                                                             |
| --------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| [ickb/contracts](https://github.com/ickb/contracts/tree/454cfa966052a621c4e8b67001718c29ee8191a2)                                             | [`454cfa9`](https://github.com/ickb/contracts/tree/454cfa966052a621c4e8b67001718c29ee8191a2)                       |
| [ickb/whitepaper](https://github.com/ickb/whitepaper/tree/master)                                                                             | [`master`](https://github.com/ickb/whitepaper/tree/master)                                                         |
| [nervosnetwork/ckb](https://github.com/nervosnetwork/ckb/tree/2592ddf0502cd4adfe886db893cccc866db3c60f)                                       | [`2592ddf`](https://github.com/nervosnetwork/ckb/tree/2592ddf0502cd4adfe886db893cccc866db3c60f)                    |
| [nervosnetwork/ckb-system-scripts](https://github.com/nervosnetwork/ckb-system-scripts/tree/814eb82c44f560dbdad2be97eb85464062920237)         | [`814eb82`](https://github.com/nervosnetwork/ckb-system-scripts/tree/814eb82c44f560dbdad2be97eb85464062920237)     |
| [nervosnetwork/ckb-production-scripts](https://github.com/nervosnetwork/ckb-production-scripts/tree/26b0b4f15bb6eeb268b70d7ae006e244b7c06649) | [`26b0b4f`](https://github.com/nervosnetwork/ckb-production-scripts/tree/26b0b4f15bb6eeb268b70d7ae006e244b7c06649) |
| [nervosnetwork/rfcs](https://github.com/nervosnetwork/rfcs/tree/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe)                                     | [`4b502ff`](https://github.com/nervosnetwork/rfcs/tree/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe)                   |

The `nervosnetwork/ckb` pin is release `v0.210.0`. It takes its genesis NervosDAO binary prebuilt from the `ckb-system-scripts` 0.5.4 crate, whose data hash [the suite pins](scripts/tests/src/tests.rs) to the one on mainnet. The `v0.5.4` tag of that repository holds a `dao.c` byte-identical to the pinned one. Up to that commit, the last code change to `dao.c` came in an [earlier one](https://github.com/nervosnetwork/ckb-system-scripts/blob/f25c5ae8824c4907ad94326a0113a03defab9bfc/c/dao.c). Later upstream changes never reached the genesis binary.

### Source Matches the Deployed Bytes

Building the contracts at this repository state, in the image the [build recipe](scripts/README.md#building-the-scripts) pins by digest, gives back all three deployed binaries byte for byte: same data hashes as `scripts/build/release`. The recipe runs the same `cargo build` that capsule 0.10.5 ran, without capsule or cross. So the source analysis and the mutation testing below bind to the deployed code.

### The Test Harness

The suite runs the deployed binaries in `ckb-testtool`. Its `Context::verify_tx` executes the scripts but none of the other transaction checks of the node. So [every test verifies](scripts/tests/src/tests.rs) through `VerifyRealistic`, which adds two checks:

- **Node verifiers:** every transaction also goes through `ckb-verification` 1.2.1 under mainnet consensus, so a rejection test shows something only the scripts refuse. Its transaction verifier is unchanged from node v0.210.0. It covers capacity, the NervosDAO maximum withdraw and the DAO lock-size and output-data rules. Left out are the checks that waiting satisfies (`since` and cellbase maturity), plus whether each header dep is on the chain, which only widens what the tests explore. The few rejection tests whose point overlaps a node rule, such as a malformed DAO witness, name that rule explicitly. The chain replay below shows it rejects none of the transactions the real chain accepted.
- **Invariant oracle:** on every transaction the scripts accept, it re-derives the four invariants from the transaction and its resolved input cells, not from script code paths. It checks each one only when its owning script executes. It still parses cells with the same rules as the scripts (data lengths, the soft-capped conversion, the order encoding). So it catches a binary that differs from its source or a composition the scripts get wrong, but not a rule both get wrong. A [positive-control test](scripts/tests/src/tests/fuzz/oracle.rs) feeds it a broken transaction for each main rule, most off by a single unit, beside exact ones it must let pass. So an oracle that no longer reports one of them fails the suite. Its smaller checks, such as the deposit bounds, the empty receipt and the shape of an owned cell, have no case there.

Output locks never execute, so the creation-time blind spots of each invariant section stay outside the oracle. It also never checks recipients (see [Authorization Boundary](#authorization-boundary)).

A fresh `cargo test --locked` run in `scripts/tests` passes 289 tests. It ignores three: the exhaustive search, the chain replay and the run that writes fuzz transactions out for the [chain proof](#proofs). The hand-written scenarios reproduce the attacks and boundary cases this report links to a test, including [transaction shapes replayed](scripts/tests/src/tests/replay.rs) from observed protocol flows.

### Structured Fuzzing

[The fuzzer](scripts/tests/src/tests/fuzz.rs) composes one to eight valid segments into a transaction, in a random valid order:

- iCKB deposit phase 1 and phase 2
- withdrawal phase 1 and phase 2 through `Owned Owner`
- limit order mint, match and melt, in both directions and from both mint and match state
- a plain NervosDAO deposit

Then it applies up to three mutations:

- capacities, data fields and data lengths
- swaps, duplicates and removals of cells
- lock and type swaps, including same-code scripts with non-empty args or under hash type `data2`
- header accumulated rates and header deps
- iCKB moved between outputs
- deposits rescaled together with their receipts
- order outputs nudged one unit off their match
- a DAO cell wrapped into an owned-owner pair
- out point re-pointing

Mutated cases the node would reject are dropped before the scripts run. An unmutated case that fails to verify fails the test, which keeps the generator honest. Every generated header sits below block 10,000,000, so the node never applies its DAO lock-size rule, which only widens what the oracle checks.

- **Volume:** 12 million cases. Of these, 9,033,755 passed the node check and ran through the scripts. No accepted one broke an invariant. Run as `ICKB_FUZZ_CASES=1000000` with seeds `0x5eed0021` to `0x5eed002c`, in `--release`.
- **Coverage:** the fuzzer triggered every validation error of the three scripts except `DuplicatedMaster` and `AttemptToChangeFulfilled`, which [Invariant 3](#invariant-3-limit-orders-keep-their-value) explains are unreachable. It also never triggered these syscall-level codes: `IndexOutOfBound` in all three scripts, `LengthNotEnough` in `iCKB Logic` and `Owned Owner`, `ItemMissing` in `Owned Owner` and `Limit Order`.
- **CI:** the default suite runs 100 fixed-seed cases. It checks that transactions with each segment kind verify unmutated, and that some of them get refused once mutated.

### Exhaustive Small-Scope Search

Random cases can miss a narrow combination, so [the exhaustive search](scripts/tests/src/tests/fuzz/exhaustive.rs) enumerates every transaction of up to three inputs and three outputs, five cells in all, in every order. It draws them from a fixed set of 24 input and 33 output archetypes, plus one funding input and one change output. The archetypes sit where the checks switch:

- deposits at the 1,000 and 1,000,000 CKB bounds and one shannon past them
- the soft-cap boundary
- receipts and iCKB cells that match or miss by one
- owner distances that point right or wrong
- mint-state, half-filled and fulfilled orders
- look-alikes under same-code scripts with non-empty args

All amounts derive from one deposit block whose accumulated rate makes conversions round down.

- **Result:** 37,797,412 transactions. Of these, the node would reject 6,917,397 and the scripts reject 30,643,433. The scripts accept 236,582, none breaking an invariant.
- **Coverage:** every valid flow archetype is accepted somewhere, including phase-2 claims, withdrawals at the bounds and receipt redemption at the soft cap and at the maximum. These invalid archetypes are never accepted: an empty receipt, a receipt one shannon off its deposits, receipts and owners of a sibling script. An owner two cells before its owned cell isn't accepted here either, but only because that valid layout needs more cells than the search has. Deposits outside the bounds are accepted only where `iCKB Logic` doesn't run: the documented receiptless blind spot.
- **Cost:** about 2 hours as 20 parallel shards in `--release` on a 12-core laptop, `ICKB_EXHAUSTIVE_SHARD=i/20`. The default suite runs a small slice as a health check.

### Chain Replay

All 656 committed mainnet transactions that touch the iCKB scripts, up to block 21,346,347, replay through the oracle and the node check with no violation. So do all 11,215 on testnet, up to block 23,497,673: testnet runs the same deployment, with the same script hashes. [The fetcher](scripts/tests/mainnet/src/main.rs) checks every re-encoded transaction and header hash against the RPC. It also stores every cell dep, dep group members included. [The replay test](scripts/tests/src/tests/fuzz/mainnet.rs) runs on its fixtures without network.

The replay also executes every script group of each transaction, against the code cells the chain used and under the consensus rules of its own block. All 11,871 pass and take exactly the cycles a node recorded for them, across the iCKB scripts, `xUDT`, `NervosDAO` and every user lock. So the harness runs scripts as the chain does. They all pass under the rules of today too, where scripts referenced by `type` run on a newer VM.

### Mutation Testing

`cargo-mutants` 27.1.0 mutated `scripts/contracts` once, as a local report. It also made six mutants in the loader of the test harness (`scripts/tests/src/lib.rs`), which the counts below leave out. The suite loads prebuilt binaries, so a `$CARGO` wrapper rebuilt the three contracts for RISC-V from each mutated copy, with clang compiling the C part of ckb-std. It then ran the whole suite against them with `CAPSULE_TEST_ENV=debug`. It skipped only the deployed-hash test, which no rebuild can pass. Against the unmutated rebuild, every other test passes.

| Crate         | Caught | Missed | Unviable |
| ------------- | ------ | ------ | -------- |
| `ickb_logic`  | 77     | 0      | 5        |
| `limit_order` | 87     | 0      | 14       |
| `owned_owner` | 19     | 0      | 2        |
| `utils`       | 46     | 2      | 30       |

Unviable mutants don't compile. The two survivors are equivalent: `||` to `&&` in `from_hex`, which only validates compile-time constants that are already valid. One caught mutant is equivalent too: the soft cap `>` to `>=` gives the same value at the boundary, so it fails only the check that the vector generator still matches the contract sources. Two caught mutants needed tests of their own:

- `>` to `>=` on the `u64::MAX` output ceiling in `check_output`, caught by a [boundary test that runs `iCKB Logic`](scripts/tests/src/tests/ickb_logic/xudt_amount_limits.rs).
- `has_dao_type` returning `Ok(true)`, caught by [request-shaped data under a non-DAO type](scripts/tests/src/tests/owned_owner/script_misuse.rs).

The fuzz test alone, at its 100-case CI budget, catches 196 of the 229 caught mutants. Running 20,000 fuzz cases against each of the other 33 detects 22. Of the 11 it misses, 10 change no invariant. The last is a remaining blind spot: `is_deposit_data` returning `true`. Its accepted transactions need an iCKB-locked withdrawal request spent with exactly its value burned, which takes several coordinated changes. The [iCKB-locked request test](scripts/tests/src/tests/ickb_logic/creation_blind_spots.rs) catches it.

### Instruction Coverage

The checks above don't show how much of the code on chain they run. A binary also holds code the compiler and the libraries add. So [the coverage tooling](scripts/tests/coverage/README.md) records every machine instruction the three deployed binaries execute during a run. It works on the deployed bytes themselves: the copies that carry function names equal them byte for byte in every loaded section.

The record covers the default suite, 900,000 more fuzz cases (seeds `0x5eed0101` to `0x5eed0106`, 150,000 each, of which 678,376 reached the scripts), two slices of the exhaustive search (77,203 transactions run) and the replay of both chains up to mainnet block 20,978,907 and testnet block 23,022,391.

It showed code that a transaction can reach and that no run had ever executed:

- **Map splits:** each script keeps its bookkeeping in a sorted map, in nodes of 11 entries. `iCKB Logic` had never split a node that fills up, `Limit Order` only in testnet transactions.
- **Long scripts:** a script of more than 256 bytes takes a second read into heap memory.
- **Division correction:** the 128-bit division of the iCKB conversion guesses the result, then corrects the guess when needed. One correction needs an amount below 77 CKB at current rates, which only a receiptless deposit holds.
- **Large sums:** the upper half of the 128-bit sums of `iCKB Logic` only comes into play past 2^64 units, more than any chain state holds.
- **Out of memory:** no run had used up the memory of a script.

[The reach tests](scripts/tests/src/tests/fuzz/reach.rs) now run each of these and check the verdict both ways: accepted when right, refused when one entry among many is off by one unit. Three more spots, found in what was left, now have tests too: a split with the new entry in the middle of a node, checked both ways, then a script reading its own long args and `Owned Owner` running out of memory, which can only refuse.

With these tests, the runs execute:

- **iCKB Logic:** 8,995 of 14,033 instructions (64.1%)
- **Limit Order:** 6,259 of 8,642 instructions (72.4%)
- **Owned Owner:** 4,562 of 6,753 instructions (67.6%)

The default suite alone executes the same ones: the last five that only the long fuzz runs had reached now have tests.

Every instruction that still never runs falls in one of three groups. The counts are for `iCKB Logic`, `Limit Order` and `Owned Owner`, in that order:

- **Message formatting** (3,443, 1,006 and 1,040 instructions): functions that are never entered, almost all of them code that builds panic messages, which the release build never prints ([`debug!`](https://github.com/nervosnetwork/ckb-std/blob/a6b9b66570e6f7f5c41a76249db6fb663011cf3c/src/debug.rs) compiles to nothing). Any of them with callers is called only from code that never runs.
- **Stops** (708, 668 and 581): paths that end by stopping the script. They are overflow checks that the [Arithmetic Bounds](#arithmetic-bounds) rule out, checks inside the standard library that its own logic guarantees, out-of-memory exits other than the ones the tests trigger.
- **The rest** (887, 709 and 570), read piece by piece:
  - failures a node never returns, such as a field load that fails with anything but the end of the list, a wrong length for a header field or a script with a broken encoding
  - transactions with no inputs or no outputs, which the [node refuses](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/verification/src/transaction_verifier.rs#L383-L406)
  - other lengths for hashing and script building, which run once per execution on the same bytes (the `xUDT` script of iCKB)
  - the top word of the 256-bit sums in `Limit Order`, which stay below 2^192, plus the upper words of its one subtraction, which works on 64-bit amounts
  - library paths these programs never need: memory copies for other layouts, a heap that isn't zero-filled, a single block above 1 MiB, more than 64 small blocks alive at once, a divisor above 64 bits
  - `DuplicatedMaster` and `AttemptToChangeFulfilled` in `Limit Order` (see [Invariant 3](#invariant-3-limit-orders-keep-their-value))

No never-executed instruction was found that a transaction can reach and that would change a verdict.

### Proofs

Two proofs cover what runs can only sample. Each README says how to run its proof and see it fail once something is changed.

- **[Machine code](proofs/machine-code/README.md):** a solver takes the instructions of the deployed binaries and shows that they do what the source says, for every amount and hash and any number of cells. It covers the three `main` functions, the conversion with its division, the 256-bit arithmetic, the script and token hashes, the sorted maps, the memory allocator and the memory routines at the lengths the scripts use. The stack never reaches the heap. It assumes that the solver, its tools and the statements are right, that the VM runs RISC-V as specified, that the node answers in valid encoding and that no store to a computed address hits a return address on the stack. That one loop turn, tree level or allocator call stands for all of them is argued by hand, as is how the steps of the division add up. Script args have any length: too long for the memory, they end in a panic. Cycle limits are left out.
- **[Whole chain](proofs/chain/README.md):** a model in Lean 4 covers any number of cells, transactions and blocks, whatever other scripts do. The pool stays [backed](#from-one-transaction-to-the-whole-chain). Every live receipt counts deposits created with it. While a master lives, exactly one live cell is its real order, with the terms of the mint and at least its value. An owner cell and its request are only spent together. The model assumes the consensus rules, that no hash repeats and `xUDT` as its source reads. It leaves out capacity, fees, `since` and the NervosDAO rules, so it accepts more than the chain. A test ties it to the deployed bytes, not a proof: both give the same exit code, for `xUDT` the same verdict, on 258,052 script groups from 59,072 fuzz transactions.

### Also Run, Not in This Repository

These checks ran on the deployed bytes in December 2026, but their code isn't here, so take them as context only. None found a broken invariant. A model of the acceptance rules of the three scripts, written from the whitepaper before reading the source, gave the same verdict on 286,412 transactions but for seven kinds of difference, none of which breaks an invariant. It can't see a mistake the whitepaper shares. Simulated chains with 67,871 accepted transactions, a sample, gave no party more than others had offered. 2,205,768 transactions tried 19 locks with 21 types on one or two cells, larger combinations only in part. A private chain of node v0.210.0 ran every flow, reorganizations included. Of 7,665 changes to iCKB transactions signed under 15 wallet lock setups (JoyID, Omnilock, PW Lock, Nostr and multisig among them), the locks let through only those to the witness of another lock group. NervosDAO and `xUDT` were rebuilt byte for byte from their public sources, `xUDT` at commit `abdcb11`: the pinned one only renames identifiers.

### Compiled-In Dependencies

A defect in a library compiled into the binaries would be a defect in the contracts. So each one was judged from its code on 11 November 2026: the source of every later release, the open issues of its repository plus RustSec. The two open issues named below are the only ones on code the scripts run:

- **ckb-std 0.15.3:** [the 72 later commits](https://github.com/nervosnetwork/ckb-std/compare/a6b9b66570e6f7f5c41a76249db6fb663011cf3c...4657ce2ace29df60d97862800da7c2d998b70d1d) leave the behavior of the syscall wrappers, loaders and entry point as it was. One aligns the heap to 64 bytes, to save cycles. In the deployed binaries small blocks aren't aligned as Rust asks, which [changes nothing](proofs/machine-code/README.md#what-isnt-proven), since ckb-vm loads and stores at any address. The open [ckb-std#150](https://github.com/nervosnetwork/ckb-std/issues/150), a writable `.rodata` that CKB-VM v2 refuses, doesn't apply: the deployed `.rodata` isn't writable, while code and data sit on separate pages.
- **Memory routines:** the four C routines of ckb-std that copy, fill and compare memory, the same bytes in all three binaries, are [proven](#proofs) at the lengths the scripts use.
- **buddy-alloc 0.5.1:** 0.5.2 rewrote its free-list writes after [a report](https://github.com/jjyr/buddy-alloc/issues/16) that an optimized build lost one of them, which could hand out the same memory twice. In all three binaries, blocks in use are [proven](#proofs) never to overlap.
- **uint 0.9.5 and primitive-types 0.12.2:** the add, subtract, multiply, compare and conversions the scripts use don't change behavior up to `uint` 0.10.2 and `primitive-types` 0.14.0.
- **molecule 0.7.5 and ckb-gen-types 0.112.1:** `ckb-gen-types` 1.1.2 and `molecule` 0.9.2 change nothing the scripts run. The one advisory of molecule, [RUSTSEC-2021-0103](https://rustsec.org/advisories/RUSTSEC-2021-0103.html), was fixed in 0.7.2.
- **ckb-hash 0.112.1 and blake2b-ref 0.3.1:** `ckb-hash` 1.1.1 changes nothing the scripts run; `blake2b-ref` has no later release. The deployed hash is [proven](#proofs) for the one script `iCKB Logic` hashes, the iCKB token. The open [blake2b-ref.rs#3](https://github.com/jjyr/blake2b-ref.rs/issues/3) is an automated note on a byte reader that reads within the buffers it is given.
- **The rest of the tree:** the scripts call no code of `byteorder`, `hex`, `fixed-hash` and `gcd`, all at their latest release on that date. `crunchy`, `cfg-if` and `static_assertions` only act at compile time.
- **Rust standard library:** the scripts reach a small part of it. Later fixes there only restructure code or add debug checks. The real bugs fixed since sit in functions these binaries don't contain, such as `Vec::insert`. The later fixes to the sorted map concern `append`, cursors, custom allocators and panic safety, while the scripts only insert, then consume. The 128-bit division has the same algorithm today. No open report found applies.

### Compiler Defects

The contracts were compiled once, with rustc 1.74.0 and its LLVM 17. A defect of that compiler that produces wrong code matters for as long as the contracts live, even when it is found years later. So an independent audit went through the known reports of wrong code, for Rust and for LLVM: about 2,200, filed up to early November 2026. Its code and its full list aren't in this repository either.

It judged each one from the 1.74.0 sources, not from the version a report names. Where it could, it checked exactly:

- **LLVM defects:** it rebuilt that LLVM and showed that it reproduces every compiled object of the contracts byte for byte. Then it applied each later fix that fits that LLVM and compared the functions that end up in the deployed binaries.
- **Rust defects:** it scanned the intermediate code of every function before and after the faulty step, on a rebuild of the standard library made with the settings of the shipped one.

The result, for the defects that are in 1.74.0 or may be:

- **Present, never fired:** [rust#158206](https://github.com/rust-lang/rust/issues/158206), [rust#150904](https://github.com/rust-lang/rust/issues/150904), [rust#158231](https://github.com/rust-lang/rust/issues/158231), [rust#118328](https://github.com/rust-lang/rust/issues/118328), [rust#137936](https://github.com/rust-lang/rust/issues/137936), [rust#146423](https://github.com/rust-lang/rust/issues/146423), [rust#162997](https://github.com/rust-lang/rust/issues/162997), [llvm#183906](https://github.com/llvm/llvm-project/issues/183906), [llvm#63763](https://github.com/llvm/llvm-project/issues/63763), [llvm#97702](https://github.com/llvm/llvm-project/issues/97702), [llvm#91178](https://github.com/llvm/llvm-project/issues/91178), [llvm#218569](https://github.com/llvm/llvm-project/issues/218569), [llvm#233085](https://github.com/llvm/llvm-project/issues/233085), [llvm#215533](https://github.com/llvm/llvm-project/issues/215533), [llvm#236396](https://github.com/llvm/llvm-project/issues/236396), [llvm#115976](https://github.com/llvm/llvm-project/issues/115976), [llvm#236347](https://github.com/llvm/llvm-project/issues/236347), [rust#164237](https://github.com/rust-lang/rust/issues/164237), [rust#120819](https://github.com/rust-lang/rust/issues/120819), [rust#163311](https://github.com/rust-lang/rust/issues/163311), [rust#107975](https://github.com/rust-lang/rust/issues/107975), [rust#130388](https://github.com/rust-lang/rust/issues/130388), [llvm#54682](https://github.com/llvm/llvm-project/issues/54682), [llvm#99436](https://github.com/llvm/llvm-project/issues/99436), [llvm#111585](https://github.com/llvm/llvm-project/issues/111585), [llvm#113869](https://github.com/llvm/llvm-project/issues/113869). With the fix applied, the faulty rule switched off or the faulty step watched, no deployed function changes.
- **Present, out of reach:** [rust#137646](https://github.com/rust-lang/rust/issues/137646), [rust#163856](https://github.com/rust-lang/rust/issues/163856), [rust#131834](https://github.com/rust-lang/rust/issues/131834) and [rust#119160](https://github.com/rust-lang/rust/issues/119160) need code shapes the deployed functions don't have, such as a virtual call that really runs. [rust#141101](https://github.com/rust-lang/rust/issues/141101) and [rust#132898](https://github.com/rust-lang/rust/issues/132898) don't change the compiled code.
- **Present, fired, same behavior:** the fix for [llvm#84200](https://github.com/llvm/llvm-project/issues/84200) changes two deployed functions: the same instructions, in another order. The fix for [llvm#84653](https://github.com/llvm/llvm-project/issues/84653) changes seven: each still computes the same condition from the same values. [llvm#68683](https://github.com/llvm/llvm-project/issues/68683) writes a value into a field that is left undefined on an error path. [llvm#59679](https://github.com/llvm/llvm-project/issues/59679) adds one register move to one function, which computes the same.
- **Not shown to fire:** [rust#137668](https://github.com/rust-lang/rust/issues/137668), [rust#164599](https://github.com/rust-lang/rust/issues/164599), [rust#145956](https://github.com/rust-lang/rust/issues/145956) and [rust#163777](https://github.com/rust-lang/rust/issues/163777), judged without an exhaustive search.

About 1,500 more reports don't apply: other targets, floating point, link-time optimization, steps this build doesn't run.

The audit has limits. It couldn't decide a few hundred reports: most are open ones without a fix, or fixes that don't fit LLVM 17. It counts a function as deployed when the deployed code refers to it directly. It doesn't cover the four memory routines, which another compiler built, while its check of the 128-bit division is partly approximate. The [machine-code proof](#proofs) covers both as far as the scripts use them: it starts from the deployed bytes, whatever compiled them.

### Arithmetic Bounds

Can a sum or a product overflow? The scripts are built with overflow checks (`overflow-checks = true` in the release profile of [`scripts/Cargo.toml`](scripts/Cargo.toml)), so an overflow stops the script instead of wrapping around. The deployed bytes carry those checks: [a sum past 2^128 stops the script](scripts/tests/src/tests/fuzz/reach.rs), in cases built so that a wrapped sum would balance.

No value a chain can hold comes near an overflow anyway:

- **iCKB conversion:** [proven](#proofs), its division included, for every amount and every rate above 0.
- **iCKB sums:** every header counts all CKB issued in 64 bits ([RFC 0023](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0023-dao-deposit-withdraw/0023-dao-deposit-withdraw.md#calculation)), so all pool deposits together are worth less than 2^64 iCKB. Supply and receipts never exceed them (see [From One Transaction to the Whole Chain](#from-one-transaction-to-the-whole-chain)). Each iCKB output is capped at `u64::MAX`. So every 128-bit sum stays far below its limit.
- **Limit Order:** CKB amounts and ratio multipliers have 64 bits, UDT amounts 128. The largest sum the script forms is `(2^128 - 1) * (2^64 - 1) + 2^64 * (2^64 - 1)`, below 2^192. So its 256-bit operations never overflow, for any token. The operations themselves are [proven](#proofs).

## Invariant 1: No iCKB From Nothing

When `iCKB Logic` runs, input iCKB plus the value of redeemed receipts equals output iCKB plus the value of spent pool deposits. When it doesn't run, iCKB supply never grows.

### The Rule

[`entry.rs:32`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L32) enforces the balance equation:

```rust
if in_udt_ickb + in_receipts_ickb != out_udt_ickb + in_deposits_ickb {
    return Err(Error::AmountMismatch);
}
```

Every flow is an instance of it: deposit phase 1 is `0 + 0 == 0 + 0`, deposit phase 2 is `0 + receipt_value == out_udt + 0`, a withdrawal is `in_udt + 0 == out_udt + deposit_value`. A mixed transaction combines them. Four properties make the equation mean what it says:

- **Cell classification:** [`celltype.rs:60-82`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L60-L82) classifies every cell in the transaction by its lock and type script hashes, plus the DAO data shape when the DAO hash is present.
- **One conversion:** [`deposit_to_ickb`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L71-L84) values receipts and deposits alike.
- **Exact script identity:** [`has_empty_args`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/utils/src/utils.rs#L14-L36) requires empty args on the running script and on [every output lock](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/utils/src/utils.rs#L29-L31) with the same code hash and hash type. Output types need no check, because they execute and check themselves.
- **No silent wrapping:** [`overflow-checks = true`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/Cargo.toml#L6) makes any overflow abort the script. Each output iCKB amount must also be at most `u64::MAX` ([`entry.rs:123-125`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L123-L125)).

| Lock                               | Type                       | Classification         | Line                                                                                                                                    |
| ---------------------------------- | -------------------------- | ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| iCKB Logic                         | DAO deposit (8 zero bytes) | `Deposit`              | [L69](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L69) |
| iCKB Logic                         | anything else              | `ScriptMisuse` (error) | [L72](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L72) |
| other                              | iCKB Logic                 | `Receipt`              | [L75](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L75) |
| other                              | iCKB xUDT                  | `Udt`                  | [L78](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L78) |
| DAO deposit (8 zero bytes) as lock | any                        | `ScriptMisuse` (error) | [L62](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L62) |
| iCKB xUDT as lock                  | any                        | `ScriptMisuse` (error) | [L63](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L63) |
| other                              | other                      | `Unknown` (ignored)    | [L81](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L81) |

`ScriptType::None` only stands for [missing type scripts](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L48-L50). [`script_type()`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L95-L112) never returns `None` for locks, so the [`(ScriptType::None, _)`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L64) arm is unreachable.

The conversion:

```rust
let ickb_amount = amount * ar_0 / ar_m;
if ickb_amount > ICKB_SOFT_CAP_PER_DEPOSIT {
    return Ok(ickb_amount - (ickb_amount - ICKB_SOFT_CAP_PER_DEPOSIT) / 10);
}
```

The product always fits in `u128` ([Arithmetic Bounds](#arithmetic-bounds)). Integer division loses at most one shannon per operation.

### Attacks and Why They Fail

- **(1A) Direct xUDT minting bypass:** blocked. Both live owner-mode routes ([xUDT Owner Mode](#xudt-owner-mode)) run `iCKB Logic`, so the balance equation applies. The witness route never grants owner mode, as shown there.
- **(1C) Inflate a receipt value through the accumulated rate of its block:** blocked. [`extract_accumulated_rate`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/utils/src/utils.rs#L54-L61) calls `load_header`, which reads the block hash from [`CellMeta.transaction_info.block_hash`](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/script/src/syscalls/load_header.rs#L56-L60). It succeeds only when that block is also in [`header_deps`](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/script/src/syscalls/load_header.rs#L61-L66). The transaction creator can't override that link.
- **(2A) Withdraw a deposit without burning iCKB:** blocked. With no iCKB or receipts on input, `0 + 0 != 0 + deposit_value` fails with `AmountMismatch`. Only a receiptless deposit can be worth 0 iCKB, and then no iCKB value leaves the pool.
- **(2B) Spend a deposit through NervosDAO without `iCKB Logic`:** blocked. Deposits use `iCKB Logic` as their lock. CKB always executes input locks (the [lock-script rule](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0022-transaction-structure/0022-transaction-structure.md#lock-script)).
- **(2C) Read value through a cell dep:** no attack vector. A [cell dep](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0022-transaction-structure/0022-transaction-structure.md#code-locating) stays live and runs none of its scripts. A receipt, a pool deposit and an iCKB cell named only as cell deps [mint nothing](scripts/tests/src/tests/ickb_logic/xudt_owner_routes.rs).
- **(3A) Deposit oversized, then withdraw the same deposit:** no arbitrage. The soft-cap fee at minting and the discount at withdrawal come from the same `deposit_to_ickb` call with the same inputs ([`entry.rs:58-59`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L58-L59) for receipts, [`entry.rs:52`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L52) for deposits). So the minted and burned amounts are equal.
- **(3B) Cherry-pick the cheapest deposits:** no mispricing. [`deposit_to_ickb`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L76) computes `amount * AR_0 / AR_m`. So deposits with a higher `AR_m` cost less nominal iCKB, because the formula values them lower. That matches the [maximum withdraw](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0023-dao-deposit-withdraw/0023-dao-deposit-withdraw.md#calculation) of RFC 0023 and the [exchange rate](https://github.com/ickb/whitepaper/blob/master/README.md#ickbckb-exchange-rate-calculation) of the whitepaper. The formula values only unoccupied capacity, while the phase 2 claim also returns the occupied capacity of the deposit (82 CKB for a standard deposit cell). So below the soft cap a small deposit returns more per iCKB burned: an extra 0.082 CKB per iCKB from a deposit worth 1,000 iCKB, against 0.00082 CKB from one worth 100k. This is the [penalty on small deposits](https://github.com/ickb/whitepaper/blob/master/README.md#deposit-phase-1) the whitepaper intends: the depositor pays it while the withdrawer collects it ([small-versus-standard withdrawal test](scripts/tests/src/tests/ickb_logic/economic_precision.rs)). Above the soft cap the discount also returns more (about 9.9% at 1M CKB at the genesis rate). So the best deposits to withdraw are those that return the most CKB per iCKB burned, among those with the same claim date.
- **(3C) Accumulate rounding errors over many small deposits:** blocked by exact shannon precision. The [rounding mint, withdrawal and non-genesis-AR soft-cap boundary tests](scripts/tests/src/tests/ickb_logic/economic_precision.rs) show that whole-CKB or rounded claims fail with `AmountMismatch` unless the exact value and operation order are used: integer AR normalization comes before the per-deposit haircut.
- **(4C) A cell with an `iCKB Logic` lock and a non-DAO type:** can't be spent. Output locks don't run, so it can be created. When it is spent, `iCKB Logic` rejects `(ScriptType::IckbLogic, _)` with `ScriptMisuse` ([`celltype.rs:72`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L72)), as the [lock-only non-DAO output test](scripts/tests/src/tests/ickb_logic/creation_blind_spots.rs) shows.
- **(4D) A NervosDAO withdrawal request counted as a deposit:** blocked. [`is_deposit_data`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/utils/src/dao.rs#L17-L22) requires exactly 8 zero bytes, while a request stores its deposit block number. So a request classifies as `Unknown` under any other lock. Under an `iCKB Logic` lock it fails with `ScriptMisuse` ([iCKB-locked request test](scripts/tests/src/tests/ickb_logic/creation_blind_spots.rs)).
- **(5C) A non-empty-args `iCKB Logic` variant:** blocked. Different args give a different script hash, so [`script_type()`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L95-L112) doesn't recognize the cell. Run as its own group, it fails `has_empty_args`. The poisoning regressions in [phase2_sibling_classification.rs](scripts/tests/src/tests/ickb_logic/phase2_sibling_classification.rs) cover output and input siblings. The same code under hash type `data2` with empty args passes `has_empty_args`, but it also has a different hash. So it runs as an independent copy of the protocol with its own token. The fuzzer mixes such copies into its transactions. Under hash type `data` the three binaries stop at their first call. So a cell locked that way can never be spent, while `has_empty_args` doesn't refuse its creation ([hash type test](scripts/tests/src/tests/fuzz/reach.rs)).
- **(6B) `u128` overflow in the balance equation:** blocked by `overflow-checks` and practical bounds ([Arithmetic Bounds](#arithmetic-bounds)).
- **(6C) Division by zero in `deposit_to_ickb`:** impossible. The [RFC 0023 accumulated-rate rule](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0023-dao-deposit-withdraw/0023-dao-deposit-withdraw.md#calculation) sets `AR_0 = 10 ^ 16` and `AR_i = AR_{i-1} + floor(AR_{i-1} * s_i / C_{i-1})`, so every `AR_m` is non-zero.
- **(6D) Underflow in `extract_unused_capacity`:** impossible. The node enforces `capacity >= occupied_capacity` for every cell. The suite runs that verifier on every accepted transaction. So the subtraction at [`utils.rs:48`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/utils/src/utils.rs#L48) is safe.
- **(6G) Spend a receipt and its deposit from the same block together:** no profit. Both read the same accumulated rate, so `receipt_value == deposit_value`. The balance equation then forces `out_udt = 0`. The [same-block receipt and deposit test](scripts/tests/src/tests/ickb_logic/mixed_flow_composition.rs) shows that minting 0 passes while minting 1 fails with `AmountMismatch`.

### Limits

- **Receiptless deposits:** CKB doesn't execute output locks. So a DAO-shaped output under the `iCKB Logic` lock can be created without a receipt. [`cell_type_iter`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/celltype.rs#L68-L75) later counts it as a pool deposit, with no provenance check. Its creator receives no iCKB, so it only adds value that no minted iCKB matches. Whoever withdraws it burns its exact iCKB value, then gains its occupied capacity, plus the soft-cap discount when it is oversized. One accepted path redeems a split receipt beside a self-funded receiptless aggregate deposit and mints only the soft-cap difference. In the tested case, a receipt for two 100k CKB deposits plus a separately funded 200k CKB aggregate yield 10k iCKB plus the CKB of the aggregate back, instead of the 200k iCKB of the receipt. The other 190k iCKB of value stay in the pool, effectively burned. The [receiptless deposit tests](scripts/tests/src/tests/ickb_logic/receiptless_deposit_blind_spot.rs) cover the admission, this path up to DAO phase 2, its oversized variant and the refused deposit-alone variant, with no theft of third-party principal or duplicated recovery. Fresh phase-1 deposits in the same transaction [don't bypass the soft cap](scripts/tests/src/tests/ickb_logic/soft_cap.rs).
- **Prefix parsing:** trailing bytes in receipt and `xUDT` data are read as a prefix, while truncated encodings are rejected ([receipt trailing-bytes and truncated receipt tests](scripts/tests/src/tests/ickb_logic/receipt_encoding.rs), [trailing and short `xUDT` output-data tests](scripts/tests/src/tests/ickb_logic/phase2_xudt_output_data.rs)).
- **Recipients:** the equation never looks at who receives the output iCKB (see [Authorization Boundary](#authorization-boundary)).

## Invariant 2: Receipts Match Deposits

Every receipt created counts pool deposits created in the same transaction, one for one per amount, each with 1,000 to 1,000,000 CKB of unused capacity.

### The Rule

[`check_output`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L86-L140) keys a `BTreeMap<u64, Accounting>` by amount:

- each output deposit adds one under its [unused capacity](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/utils/src/utils.rs#L47-L49);
- each output receipt adds its quantity under its [deposit amount](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/utils.rs#L18-L40);
- every amount must end with `deposited == receipted` ([`entry.rs:132-137`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L132-L137)).

It also requires each deposit created with a receipt to hold `1000 CKB <= unused capacity <= 1M CKB` ([`entry.rs:101-106`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L101-L106), bounds at [`constants.rs:5-6`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/constants.rs#L5-L6)). Each receipt must count at least one deposit ([`entry.rs:114-116`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L114-L116)). A receipt and its deposits sit in the same block, so at redemption the receipt is worth what its deposits are worth.

### Attacks and Why They Fail

- **(1B) A receipt that claims more deposits than exist:** blocked. The [over-counted receipt test](scripts/tests/src/tests/ickb_logic/receipt_matching.rs) shows a receipt can't claim more same-sized deposits than the transaction creates.
- **(1D) A receipt never backed by deposits:** blocked. The type of a receipt is `iCKB Logic`, so creating it runs the accounting above ([200 receipts without deposits](scripts/tests/src/tests/fuzz/reach.rs)). The [UTXO model](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0022-transaction-structure/0022-transaction-structure.md#value-storage) of CKB keeps the created cell immutable.
- **(4A) A receipt for zero deposits:** blocked. The [zero-quantity receipt test](scripts/tests/src/tests/ickb_logic/receipt_matching.rs) shows its creation fails, so no such receipt can exist as an input.
- **(4B) A receipt amount without a matching deposit:** blocked. The [unmatched receipt-amount test](scripts/tests/src/tests/ickb_logic/receipt_matching.rs) shows it fails with `ReceiptMismatch`.
- **(4E) Inflate the unused capacity of a deposit:** blocked. CKB requires [occupied capacity to fit within cell capacity](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0022-transaction-structure/0022-transaction-structure.md#cell-data). `extract_unused_capacity` subtracts the occupied capacity the host reports, which the deposit structure fixes (`c_o = 82 CKB` for the standard shape in the [exchange-rate calculation](https://github.com/ickb/whitepaper/blob/master/README.md#ickbckb-exchange-rate-calculation) of the whitepaper).
- **(4F) Reset the age of a deposit by re-depositing at the same index:** blocked ([whitepaper#18](https://github.com/ickb/whitepaper/issues/18)). When a DAO deposit is consumed, [`validate_withdrawing_cell`](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c#L337-L389) requires a withdrawal request at the same index, storing the deposit block number. The zero data of a fresh deposit fails [that comparison](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c#L382-L385). The [same-index reset test](scripts/tests/src/tests/ickb_logic/mixed_flow_composition.rs) withdraws and re-deposits in one transaction. It verifies with the request at the deposit index and fails with error `-20` when they swap. The receiptless aggregate-deposit variant is the separate limit of [Invariant 1](#invariant-1-no-ickb-from-nothing).
- **(6A) Boundary values:** correct. The minimum check uses `<` ([`entry.rs:101`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L101)) and the maximum `>` ([`entry.rs:104`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L104)). So exactly 1,000 and exactly 1,000,000 CKB are both allowed ([deposit_bounds.rs](scripts/tests/src/tests/ickb_logic/deposit_bounds.rs)).
- **A cell that is both an order and a receipt:** each script reads a cell locked by `limit_order` and typed by `iCKB Logic` through its own prefix of the same data. Matching it for one shannon raises the receipt quantity from one to two. So the [receipt-typed order test](scripts/tests/src/tests/ickb_logic/mixed_flow_composition.rs) verifies only when the match creates the two deposits the continued receipt counts and mints exactly the redeemed value. It fails with `ReceiptMismatch` when one deposit is missing, with `AmountMismatch` when the minted amount is one unit off.
- **(6H) Someone withdraws a deposit before its receipt is redeemed:** pool accounting stays balanced. The receipt value was fixed at creation, so its holder still redeems it normally. The withdrawer paid [`deposit_to_ickb`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/ickb_logic/src/entry.rs#L71-L84) for the deposit.

### Limits

The bounds are part of the output check. It runs only when the creating transaction also executes `iCKB Logic`, as it does with a receipt. A receiptless deposit is created without that check, so the pool can hold deposits of any size. One below the minimum, even one worth 0 iCKB, is still withdrawn at its exact iCKB value ([receiptless below-the-minimum test](scripts/tests/src/tests/ickb_logic/receiptless_deposit_blind_spot.rs)). Integrations must not assume pool deposits lie within the bounds.

## Invariant 3: Limit Orders Keep Their Value

An order spent without its master continues into exactly one order with the same master and info. Its value at its own ratio doesn't decrease. Its fill respects the minimum match. A master moves only with an order that names it, which can be a fake one ([LO-01](#limits-lo-01)).

### The Rule

[`Limit Order`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/limit_order/src/entry.rs) supports three operations: `Mint` (create order plus master), `Match` (partial or full fill) and `Melt` (destroy order plus master). Orders store exchange ratios (`ckb_to_udt`, `udt_to_ckb`) and a minimum match size.

**Value conservation:** [`entry.rs:103-105`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/limit_order/src/entry.rs#L103-L105) rejects a match that lowers the order value. It computes in [`C256`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/utils/src/c256.rs), a checked `U256`, so it can't overflow:

```rust
if i.ckb * ckb_mul + i.udt * udt_mul > o.ckb * ckb_mul + o.udt * udt_mul
```

**Concave ratios:** [`entry.rs:233-235`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/limit_order/src/entry.rs#L233-L235) makes sure a round trip through both ratios never loses value for the maker:

```rust
if c2u.ckb_mul * u2c.udt_mul < c2u.udt_mul * u2c.ckb_mul
```

**Minimum match:** [`entry.rs:108-129`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/limit_order/src/entry.rs#L108-L129) refuses a partial fill below the minimum the order itself sets: 2^n shannons with n from 0 to 64, or their worth in UDT at the ratio of the order. A low n still allows dust fills. A fill that completes the order is exempt, so a minimum above what the order holds allows only that one.

**Strict data length:** when `limit_order` executes, order data must be exactly `UDT_SIZE + ORDER_SIZE` (89) bytes ([`entry.rs:166`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/limit_order/src/entry.rs#L166)).

### Attacks and Why They Fail

- **(5E) Lower the value of an order in a match:** blocked by the conservation check above ([decreasing-value test](scripts/tests/src/tests/limit_order/match_progression.rs)).
- **Re-wire real orders to other masters:** blocked whenever it would cost an owner something. The continuation that names a master must keep the info and the value of the order of that master. So a swap that lowers the value of one order fails ([three tests](scripts/tests/src/tests/limit_order/crosswire_blockers.rs)), as does one that changes its info ([different-info mainnet test](scripts/tests/src/tests/limit_order/crosswire_blockers.rs)). Any other swap is harmless: both orders stay redeemable by the master in their data ([cloned-order permutation test](scripts/tests/src/tests/limit_order/crosswire_live_match.rs)).
- **Crossed mint pairings:** a mint can pair any of its order outputs with any of its master outputs, one order per master ([mint tests](scripts/tests/src/tests/limit_order/crosswire_mint_creation.rs)). The minter creates and controls all of them, so a crossed pairing is a choice the minter made.
- **Unreachable errors:** consensus-valid cells can't reach two defensive errors. For `AttemptToChangeFulfilled`, on the CKB -> UDT side a continuation shares the lock, type and data length of the order, so it can't hold less CKB than a fulfilled order. On the UDT -> CKB side, a fulfilled order has no UDT left to decrease. The [vector replay](scripts/tests/src/tests/protocol_vectors.rs) asserts that it skips exactly the two vectors that assume such a shrinking CKB -> UDT cell, whose two sides imply different occupied capacities. [`DuplicatedMaster`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/limit_order/src/entry.rs#L42-L45) can't either: an input master is keyed by its out point, an output master by its output index. No two cells share either.

### Limits: LO-01

**(5F) Confusion attack:** the one live issue, as [LO-01](#findings-summary) states it. An order cell is the lock-only `(true, false)` case in [`limit_order/entry.rs:48-56`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/limit_order/src/entry.rs#L48-L56), so order outputs can name any master without running `limit_order`. The executed cases:

- Phantom orders can be created without a master, then keep advancing through fake match state ([phantom](scripts/tests/src/tests/limit_order/phantom_lineage.rs) and [fake match](scripts/tests/src/tests/limit_order/fake_match_lineage.rs) lineage tests).
- A fake order for a foreign token, with unrelated pricing and order information, can melt against a real master and strand the real order: the [real-order stranding test](scripts/tests/src/tests/limit_order/fake_match_lineage.rs).

The issue is [documented in the whitepaper](https://github.com/ickb/whitepaper/blob/master/README.md#confusion-attack-on-limit-order). Its mitigation is off-chain: melt only the cell reached by following the spends from the mint order created beside the master. While the master lives there is exactly one, worth at least the mint ([chain proof](proofs/chain/README.md#what-is-proven)).

The iCKB Stack uses a cheaper rule for orders with one price ([`mintOrderOf`](https://github.com/ickb/stack/blob/92d7178bad89071a09563c6e70e00548a911c675/sdk/src/order/order.ts#L206-L240), [`isValid` and `resolve`](https://github.com/ickb/stack/blob/92d7178bad89071a09563c6e70e00548a911c675/sdk/src/order/cells.ts#L131-L172)). Of the live orders that name the master, it keeps those with the token and terms of that mint order, at least its value and at least its progress. Then it prefers the most progress, then the most value. This can still pick a fake order, but only one that holds real funds worth at least the mint at the price of the order. So the owner ends as if the order had been filled, while the real one is stranded. The rule isn't safe for orders with two prices: they have no progress and can gain value with every fill, so a fake worth the mint can replace a real one worth more. The stack skips those.

**Other traded types:** `limit_order` reads the first 16 data bytes as the traded amount, whatever the type of the order. So an order is safe only on a type that conserves them, such as `xUDT`. On another type a filler may raise them for free and take the CKB. Only the maker of such an order can lose.

## Invariant 4: Withdrawal Claims Stay One to One

In inputs and in outputs separately, each owned cell is a NervosDAO withdrawal request paired with exactly one owner cell.

### The Rule

[`Owned Owner`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/owned_owner/src/entry.rs) pairs owned cells (NervosDAO withdrawal requests) with owner cells through a `MetaPoint`. The `MetaPoint` comes from the `owned_distance` field of the owner cell: at mint the owner stores a signed distance, so `owned_index == owner_index + owned_distance`. At melt both cells are consumed together. For inputs and outputs separately:

- Each metapoint must have exactly `owned == 1` and `owner == 1` ([`entry.rs:57-60`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/owned_owner/src/entry.rs#L57-L60)).
- Owned cells must be NervosDAO withdrawal requests: DAO type and non-zero data ([`entry.rs:45-47`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/owned_owner/src/entry.rs#L45-L47)).
- A cell using the script as both lock and type is rejected ([`entry.rs:53`](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/owned_owner/src/entry.rs#L53)).

### Attacks and Why They Fail

- **(5D) An orphaned owner cell:** blocked when `Owned Owner` executes. The [orphan-owner rejection test](scripts/tests/src/tests/owned_owner/pair_formation.rs) rejects it right away. The [two-owner](scripts/tests/src/tests/owned_owner/pair_formation.rs) and [two-owned](scripts/tests/src/tests/owned_owner/pair_formation.rs) mismatch tests reject the count mismatches.
- **Rotate a live claim into a fresh pair:** blocked ([fresh-pair](scripts/tests/src/tests/owned_owner/live_claim_rotation.rs) and [new-pair](scripts/tests/src/tests/owned_owner/live_claim_rotation.rs) rotation block tests).
- **Cross-wire the owners of a batch:** only the user locks prevent it (see the limits below). NervosDAO just refuses a layout where a request [leaves the index of its deposit](scripts/tests/src/tests/owned_owner/dao_crosswiring.rs).
- **Signed lifecycle:** a [secp-protected sparse pair](scripts/tests/src/tests/owned_owner/positive_distance_claims.rs) completes phase 1 with a noncontiguous signed input group, then the signed owner spend in DAO phase 2.

### Limits

- **Weak-lock cross-wiring:** when the input locks of a phase-1 withdrawal don't bind its outputs, whoever assembles it can cross-wire the owner cells (see [Authorization Boundary](#authorization-boundary)). Later DAO claims are then reassigned across mixed foreign-plus-iCKB batches or fully iCKB batches ([mixed foreign-plus-iCKB](scripts/tests/src/tests/owned_owner/mixed_asset_crosswiring.rs), [two-way](scripts/tests/src/tests/owned_owner/dao_crosswiring.rs) and [three-way](scripts/tests/src/tests/owned_owner/dao_crosswiring.rs) weak-lock crosswire tests). Under the current strong-lock deployment assumption, this isn't a present finding.
- **Lock-only look-alikes:** a cell that uses `Owned Owner` only as its lock doesn't run it at creation. So unless another cell of the transaction runs `Owned Owner`, creation accepts it. It then fails when spent ([lock-only non-DAO](scripts/tests/src/tests/owned_owner/script_misuse.rs) and [lock-only DAO-deposit](scripts/tests/src/tests/owned_owner/script_misuse.rs) look-alike tests). The same goes for lock-only orphan requests ([orphan withdrawal-request dead-state test](scripts/tests/src/tests/owned_owner/pair_formation.rs)). Each strands only what its creator built that way.

## From One Transaction to the Whole Chain

The invariants are per transaction. They also bound the whole chain: `supply + receipts <= deposits`, all in iCKB value, holds after any number of transactions ([chain proof](proofs/chain/README.md#what-is-proven)).

- **iCKB Logic runs:** Invariants 1 and 2 together keep the surplus of the deposits the same.
- **iCKB Logic doesn't run:** no pool deposit is spent, no receipt is created or spent, no iCKB is minted. So the surplus can only grow, by a deposit without a receipt or by burned iCKB.

A chain reorganization can't break this either (scenario 6E, [whitepaper#15](https://github.com/ickb/whitepaper/issues/15)): the chain it leaves is one more chain. The reorged-out deposit isn't in it, nor is any transaction that names its block, since each block in `header_deps` [has to be there](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0022-transaction-structure/0022-transaction-structure.md#header-deps).

The live figures match. At mainnet block 21,345,698, live pool deposits are worth exactly the live iCKB supply plus the value of the unredeemed receipts, to the last of the 8 iCKB decimals:

- iCKB supply: 2,399,999.91465481 iCKB over 41 xUDT cells
- unredeemed receipts: 199,999.99299601 iCKB over 2 cells
- pool deposits: 2,599,999.90765082 iCKB over 26 cells

On testnet at block 23,496,887 the deposit side is higher by exactly 10 iCKB, which [one transfer](https://testnet.explorer.nervos.org/transaction/0x1d5d269ceff04790f8c97d738826c77b08f4e754888525fa52705bc7dc5ae5c0) burned. Receiptless deposits and burned iCKB can only push the deposit side higher. So `supply + receipts <= deposits` is the identity worth monitoring.

## Liveness

The invariants say what an accepted transaction can't do. [The liveness tests](scripts/tests/src/tests/fuzz/liveness.rs) check the converse: from each extreme state a user can reach, the next normal transaction of the owner still verifies within one mainnet block (3.5 billion cycles, 597,000 bytes) and keeps the invariants.

- **Largest withdrawal and claim:** 32 deposits of 1,000,000 CKB withdrawn in one transaction, which fills the 64 outputs a transaction with a DAO output may have. Then one transaction claims all 32 of its requests. The withdrawal takes 1,743,499 cycles and the claim 1,691,191, about 0.05% of a block each. The same withdrawal also verifies with its deposits at input positions 32 to 63, in blocks past 10,000,000.
- **Long header dep lists:** more than 300 header deps don't block a withdrawal, nor a claim whose deposit headers come [first in the list](#what-users-and-integrators-must-know). The iCKB scripts find the header of each input through the input itself, never through a header dep index.
- **Receipts and deposits at the edges:** a receipt for 63 deposits of 1,000,000 CKB (the most one deposit transaction can create), plus deposits at both bounds and one shannon around the soft cap. They redeem and withdraw at accumulated rates of genesis, one above it, double it and `u64::MAX`. At `u64::MAX` the soft cap lies above the maximum deposit, so only the two bounds apply.
- **Orders at their end:** fulfilled orders in either direction and empty dust orders melt with their master. A remainder below the minimum match can still be filled in full in either direction, because the minimum binds only partial matches.
- **Wide transactions:** [the reach tests](scripts/tests/src/tests/fuzz/reach.rs) run 150 orders minted, filled and melted at once, 100 withdrawal requests claimed at once and 31 deposits of 31 different amounts. Each also refuses one wrong entry among the many, in the mint, the fill and the melt alike.

In their lock role, `iCKB Logic` and `Owned Owner` always run beside NervosDAO, whose 64-output limit caps the outputs. `Limit Order` doesn't, nor does a phase-2 conversion: one with 512 unrelated outputs stays within 10,000,000 cycles.

Each script has 516 KB of heap and stops when it runs out. [The reach tests](scripts/tests/src/tests/fuzz/reach.rs) pin where that happens. Each limit bounds one transaction, never a cell: the same cells still move in smaller transactions.

- **Orders per transaction:** how many orders `Limit Order` handles at once depends on the order in which it meets their masters. In the worst order found, 329 orders fit, filled or melted. One more stops the script. Sorted masters fit 382, whether minted, filled or melted. Scattered ones fit more. At 382 the transaction stays under 36 million cycles and 165,000 bytes.
- **Claims per transaction:** 500 claims from one deposit block take 39 million cycles in one transaction, 1,000 take 86 million. A node accepts up to the 3.5 billion of a block from whoever sends it a transaction. After a reorganization it [puts back by itself](https://github.com/nervosnetwork/ckb/blob/2592ddf0502cd4adfe886db893cccc866db3c60f/tx-pool/src/process.rs#L891) only those up to 70 million, by default. `Owned Owner` itself holds 2,627 pairs before its heap runs out in the worst order found, 3,063 in ascending order.
- **Deposits and receipts:** `iCKB Logic` keeps a small map entry per distinct amount. About a block full of receipts, 3,870 of distinct amounts, still fits its heap.
- **Long output locks:** every script reads each output lock into one heap block. A lock script of up to 256 KiB is read. A longer one stops whichever iCKB script runs.

Three documented limits delay transactions without costing funds:

- **(5A) Witness malleability:** see [whitepaper#22](https://github.com/ickb/whitepaper/issues/22) (credit: @XuJiandong). None of the three scripts reads a witness, and a cell under their lock carries no signature. So anyone can change the witnesses of its lock group before the transaction commits. This matters when a withdrawal request under `Owned Owner` is claimed: `NervosDAO` reads the index of the deposit header from its `input_type` ([`dao.c:63-98`](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c#L63-L98)). A tampered index then [fails the block-number comparison](https://github.com/nervosnetwork/ckb-system-scripts/blob/814eb82c44f560dbdad2be97eb85464062920237/c/dao.c#L190-L191), as the [malformed witness tests](scripts/tests/src/tests/owned_owner/melt_pairing_and_witness.rs) show. The same holds when an order is the first iCKB input of a transaction: `xUDT` decodes its witness, so a changed one fails the fill or the melt. That can fail a transaction, not move funds. The [whitepaper](https://github.com/ickb/whitepaper/blob/master/README.md#unsigned-lock-witnesses-malleability) states the consequence: a transaction that needs a script to store data in a witness, where tampering would go unnoticed, must not employ these scripts.
- **(6F) Busywork:** see [whitepaper#8](https://github.com/ickb/whitepaper/issues/8). Cycling standard deposits through the pool leaves the remaining ones with later claim dates. With deposits spread evenly over time, holding back the first available epoch takes about 0.6% of pool capital and the first 3 days about 10%. A user who waits one epoch more forgoes about 0.001% of interest. Whoever does it earns nothing. Each round costs fees, and the capital stays out without compensation until the withdrawn deposits end their cycle. As the pool grows, the capital needed rises while the impact per unit falls. In a small pool an ordinary withdrawal does the same: at block 21,345,747 one of the 26 deposits had the nearest claim, 5.4 days before the next.
- **Exit alone:** deposits leave the pool whole. A holder with less iCKB than any deposit is worth, when nobody takes their order, first has to [add a deposit](https://github.com/ickb/whitepaper/blob/master/README.md#exit-under-low-liquidity) that fills the gap. A gap below the minimum deposit can't be filled that way, so up to about 1,000 CKB worth of iCKB waits for a buyer ([remainder test](scripts/tests/src/tests/owned_owner/withdrawal_amount_and_headers.rs)).

## Non-Upgradable Deployment

Transactions use the deployed scripts with `hash_type = data1`: under [RFC 0022](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0022-transaction-structure/0022-transaction-structure.md#code-locating) and [RFC 0032](https://github.com/nervosnetwork/rfcs/blob/4b502ffcb02fc7019e0dd4b5f866b5f09819cfbe/rfcs/0032-ckb-vm-version-selection/0032-ckb-vm-version-selection.md#specification), that locates code in `cell_deps` by cell data hash and runs it on CKB VM v1. So validation is pinned to the exact deployed bytes.

By contrast, `hash_type = type` locates code by type-script hash, so a replacement code cell under the same type script could change the code, as the lock of that code cell allows. The binary cells are locked with a `secp256k1_blake160` zero lock, an unspendable lock, so no trusted operator key remains as an owner of the binaries. Fixing a bug after deployment would need a migration to new script deployments and a new dep group.

One dependency does use `type`: iCKB [names NervosDAO by type hash](https://github.com/ickb/contracts/blob/454cfa966052a621c4e8b67001718c29ee8191a2/scripts/contracts/utils/src/constants.rs#L5-L13). Its genesis code cell sits under a lock with an all-zero code hash, which nobody can satisfy. So only a hard fork can change its code, or the CKB VM version it runs on.

## Conclusion

The four invariants hold on the deployed bytes whenever their owning scripts run. Only the known `Limit Order` confusion attack remains live. Everything else is blocked, costs only the party that causes it, or is a limit [users and integrators must know](#what-users-and-integrators-must-know).

## Appendix: Scenario Analysis

Each scenario ID stands beside its trace, linked to its main test if it has one. The others, such as 6E, rest on the argument given there or on the suite as a whole.

- [Invariant 1](#invariant-1-no-ickb-from-nothing): 1A, 1C, 2A to 2C, 3A to 3C, 4C, 4D, 5C, 6B to 6D, 6G
- [Invariant 2](#invariant-2-receipts-match-deposits): 1B, 1D, 4A, 4B, 4E, 4F, 6A, 6H
- [Invariant 3](#invariant-3-limit-orders-keep-their-value): 5E, 5F
- [Invariant 4](#invariant-4-withdrawal-claims-stay-one-to-one): 5D
- [Script Grouping](#script-grouping): 5B
- [Whole chain](#from-one-transaction-to-the-whole-chain): 6E
- [Liveness](#liveness): 5A, 6F
