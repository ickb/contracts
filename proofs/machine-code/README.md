# Proofs on the Deployed Machine Code

A test runs a script on some inputs. A proof here covers all of them: it takes the RISC-V instructions of a deployed iCKB script and shows that they do what the source says for every amount, every hash and every answer of the node. It works on the bytes in [`scripts/build/release`](../../scripts/build/release), so nobody has to trust the compiler.

## How It Works

- **Unknown values:** an [executor](src/engine/exec.rs) runs the machine code with symbols instead of numbers. An addition of two unknowns gives the term `a + b`. At a branch that depends on an unknown it follows both sides and remembers the condition of each.
- **The solver:** at the end of each path stands a claim, such as one register holding the number in bytes 0 to 4 of the data. [z3](https://github.com/Z3Prover/z3) shows that no values on this path break the claim. If some do, it names them.
- **Any number of cells:** a loop runs for one turn, from a state where everything is unknown but what the loop relies on. The turn has to end in such a state again, so it stands for all turns. Trees of any height work the same way, one level at a time, and so do copies of any length.
- **Function by function:** where a function calls another one with a proof of its own, the call stands for what that proof says.

## What Is Proven

| What | Function | Proof | Conditions |
|---|---|---|---|
| iCKB Logic: deposit limits, receipts, each total, tokens in + receipts in = tokens out + deposits in | `main` | [`ickb_totals.rs`](src/claims/ickb_totals.rs) | any number of cells |
| what kind of cell it is, its receipt, tokens, capacity and rate, the conversion of CKB to iCKB | `CellTypeIter::next`, `extract_*`, `is_deposit_data`, `deposit_to_ickb` | [`ickb_cells.rs`](src/claims/ickb_cells.rs) | a rate of 0 panics |
| the 128-bit division | `__udivti3` | [`division.rs`](src/claims/division.rs) | divisors of 64 bits, not 0 |
| the script hash of the iCKB token | `cell_type_iter`, `inner_blake2b_256` | [`identity.rs`](src/claims/identity.rs), [`token_hash.rs`](src/claims/token_hash.rs) | the 89 bytes of that script |
| Limit Order: order data, its checks, mint, match and melt | `main` | [`orders.rs`](src/claims/orders.rs) | any number of cells |
| 256-bit add, subtract, multiply, compare | `C256` | [`math256.rs`](src/claims/math256.rs) | an overflow panics |
| Owned Owner: one owner for each withdrawal request | `main` | [`owners.rs`](src/claims/owners.rs) | any number of cells |
| All three: the hash of the running script, no args on it nor on an output lock with its code | `load_script_hash`, `has_empty_args` | [`identity.rs`](src/claims/identity.rs) | args of any length, a panic if the memory runs out |
| maps: search, insert, take all out in order | `BTreeMap::entry`, `or_insert`, `IntoIter` | [`map_search.rs`](src/claims/map_search.rs), [`map_insert.rs`](src/claims/map_insert.rs), [`map_iterate.rs`](src/claims/map_iterate.rs) | trees of any height |
| memory: blocks in use never overlap | `buddy_alloc` | [`allocator.rs`](src/claims/allocator.rs) | all 16,288 blocks per script |
| copy, fill | `memcpy`, `memset` | [`any_length.rs`](src/claims/any_length.rs), [`c_routines.rs`](src/claims/c_routines.rs) | any length, source and destination apart |
| compare, move | `memcmp`, `memmove` | [`c_routines.rs`](src/claims/c_routines.rs) | the lengths the scripts use |
| a panic ends with exit code -1 | `panic`, `panic_fmt`, `handle_alloc_error` | [`stops.rs`](src/claims/stops.rs) | |

The stack stays clear of the heap: from the bytes, it takes at most 3,296 bytes in iCKB Logic, 6,656 in Limit Order, 2,080 in Owned Owner. There is room for 3.5 million ([`stack.rs`](src/engine/stack.rs)). The deepest runs of the test suite come within 512, 144 and 400 bytes of that: `cargo run --release -- trace <directory>` records them again.

The proofs run every instruction of the three `main` functions but 30. Those belong to overflow and bounds checks that no path reaches. Exit codes come in the order of the source. Each syscall asks for the cell, field and offset the source asks for.

Three details differ from what a reader of the source may expect:

- Order data longer than 89 bytes exits with 3, shorter data with 4.
- Limit Order and Owned Owner panic when a lock or type hash fails to load, unless it is the end of the cells.
- All three panic on args too long for the heap: above 131,068 bytes on this script or on an output lock with its code, above 262,091 bytes on any other output lock. That only refuses the transaction. The proof allows a panic wherever the memory runs out. The two numbers come from runs in ckb-vm at every length where the code needs a larger block, a byte below and a byte above ([`functions.rs`](src/checks/functions.rs)).

## What Isn't Proven

**Assumed:**

- The solver, the executor and the statements themselves are right. The checks below test the executor. The statements are there to read.
- The VM runs RISC-V instructions as specified. The checks run version 1 of ckb-vm 0.24.15, the one these scripts run on. Those of the stack and of fused instructions cover version 2 as well.
- The node answers a hash with 32 bytes and a capacity with 8. Its scripts are valid molecule. A script longer than 256 bytes takes a second call, which gives the rest of the same script. All else it says may be anything.
- A script starts with its `.bss` zeroed. Nothing changes its code or constants. No store to an address computed while running hits a return address on the stack.

**Argued by hand**, each step being proven but not the sentence that joins them:

- One loop turn stands for all, one tree level for all, one call of the iteration or the allocator for any sequence of calls. For the allocator, a check visits every state of a few small heaps.
- In `memcpy` and `memset`, the bytes written before the loop, by its turns and after it lie end to end.
- The steps of the division add up to `quotient * divisor + rest = dividend`.

**Left out:** the text a panic prints, other uses of `memmove` and cycle limits.

**Not true:** blocks of up to 64 bytes aren't aligned as asked. The small heap starts 2 bytes past a multiple of 8, so a list of 24 or 48 bytes that asks for 8 lies at such an address. Rust forbids that. ckb-vm loads and stores at any address. The proofs run the code that uses these lists at every address, so it changes nothing in these binaries.

Larger blocks, map nodes included, are aligned to 64.

## Running

It needs Linux on x86-64, `rustup`, plus what z3 needs to build: `cmake`, `make`, Python 3 and a C++ compiler. ARM64 should work too, but is untested. From this directory:

```bash
cargo run --release
```

The first build compiles z3 from its source, which takes about six minutes on 24 cores. That way `Cargo.lock` pins the solver by checksum like any other crate, so nobody has to trust a binary. The proofs then take about an hour of computing, split over all cores: about four minutes on the same machine. `JOBS=4` in front runs four at a time. The end of the output has to say:

```text
memcpy, memset, memcmp and memmove stand in for their code only at lengths that are proven
the 64 bytes of hash constants in writable memory: no proven code writes there
49 of 49 statements proven, in 104010 steps
19 of 19 controls caught by the proofs and confirmed in ckb-vm
109 of 109 jobs passed
```

Above that stands a table of the instructions that ran in the proof of each statement. `cargo run --release -- list` names the jobs. A part of a name runs only the jobs it matches and shows what they found, so this proves the balance equation in under a minute:

```bash
cargo run --release -- ickb_totals
```

## Seeing It Fail

A proof that can't fail shows nothing. Each of the 19 [controls](src/checks/controls.rs) changes one instruction in a copy of a script, such as a carry or a comparison. The proof has to fail on the copy, at the statement about that instruction. Then ckb-vm has to give a wrong result on it, while the deployed bytes give the right one for the same input:

```bash
cargo run --release -- "control 0"
```

This one makes the fee above the soft cap an eleventh instead of a tenth.

The tools have checks of their own against ckb-vm, with its assembly engine and, but for the maps and the allocator, its interpreter too: each distinct instruction of the scripts ([`executor.rs`](src/checks/executor.rs)), whole functions on random inputs ([`functions.rs`](src/checks/functions.rs), [`maps.rs`](src/checks/maps.rs), [`allocator.rs`](src/checks/allocator.rs)), plus each group of instructions ckb-vm runs as one ([`fusion.rs`](src/checks/fusion.rs)). The last one is a proof too: some such groups give another result than their instructions, but these scripts hold none of those.

The [stack check](src/checks/stack.rs) has nine controls: copies of Limit Order with a frame too large, one that just fits, a function that calls itself and others that leave the bound unknown. `cargo run --release -- "check stack"` shows each with what ckb-vm makes of it.

## Where the Functions Are

The deployed scripts have no names in them. The [coverage tooling](../../scripts/tests/coverage) links the same bytes with names, so the addresses in [`scripts.rs`](src/engine/scripts.rs) can be looked up again:

```bash
(cd ../../scripts/tests && coverage/run.sh /tmp/ickb-coverage)
cargo run --release -- symbols /tmp/ickb-coverage/symbols
```

It prints the name found at each address, as the compiler encodes it. The addresses inside a function, such as where a loop starts, stand in its proof. They come from the listing `llvm-objdump -d` gives.
