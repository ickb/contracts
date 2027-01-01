# Working in This Repository

The general practices of the [iCKB stack](https://github.com/ickb/stack/blob/master/AGENTS.md) hold here too. This file adds what is specific to CKB scripts, then the rules of this deployment.

## Script practices

For any CKB script repository. This deployment predates some of them: its scripts never spawn, each is lock and type on purpose, and nothing here runs a dev chain or SDK-built transactions.

- **Upgradability from the references:** state whether a script can change from how live transactions reference its code (`hash_type`) and the lock of its code cells, never from intent, since those decide which code runs.
- **Reproducible builds:** pin the compiler version and the build image by digest, keep a recipe that rebuilds each binary byte for byte, plus, once deployed, a test that pins their data hashes. A transaction runs the deployed bytes, not the source, so only a rebuild ties the two ([build](scripts/README.md)).
- **Test the deployed bytes:** the tests load the release binaries unless asked otherwise, since a build made for testing is different code.
- **Two toolchains:** once deployed, the contracts keep the compiler their deployed bytes need. The tests pin their own, so they can move on without touching those bytes.
- **Ask the node too:** every transaction a test expects accepted also passes an invariant oracle and the node's own verifier code, since hand-copied consensus rules miss some. Every rejection goes through the node verifiers too, unless the test names the node rule it overlaps, so no test passes on a transaction the chain would refuse for another reason. What neither checks, such as `since` maturity and pool rules, runs on a dev chain of the node release.
- **Look-alike scripts:** the fuzzer also builds the same code under another `hash_type` or args, and a cell that is one script's lock and another's type, since each runs as an independent copy with its own view of the cell data.
- **Dependencies by data hash:** call other on-chain code by the data hash of its live cell, keep those exact bytes with their out point, plus a test that pins the hash. A type reference runs whatever its holder deploys next, so use one only under a Type ID whose holder you trust.
- **Role check:** a script meant only as a lock fails when its group has an output, since the same code under a cell type runs as a type group and would judge the wrong cells.
- **Spawn exit codes:** a parent sees only the low byte of a spawned exit code, so exit 256 reads as success. Check every exit path of the spawned bytes before trusting its verdict, and keep your own failure codes within one byte.
- **Liveness and limits:** from each extreme state a user can reach, the owner's next transaction still fits one block's limits, and the cycle and heap limits per transaction are measured on both sides, since frozen code can neither free stuck funds nor raise a limit.
- **Every cited attack runs:** each attack and boundary case the [security review](ICKB-Audit-Report.md) cites has a test against the release binaries, or the review says what it rests on instead.
- **Compiled-in code:** check the exact compiler and every crate inside the deployed bytes from their code, never from changelogs or regression labels alone, since the bytes keep their defects for as long as the scripts live.
- **Replay the chain:** run every committed iCKB transaction again on the code cells the chain used, under the rules of its own block. The chain accepted them all, so a harness that rejects one, or takes other cycles than the node recorded, doesn't run the scripts as the chain does.
- **Untrusted fetches:** a tool that fetches chain data recomputes each transaction and header hash and refuses a malformed answer, so a mis-encoded or substituted answer never becomes a fixture.
- **Coverage from the trace:** measure coverage by tracing the instructions the deployed binaries execute, and claim only what that trace shows, since source coverage measures a different build ([coverage](scripts/tests/coverage/README.md)).
- **SDK transactions run too:** transactions the off-chain code builds and signs go through the harness on the release binaries, since hand-written test transactions can pass while the ones of the SDK get refused.
- **Proofs past the tests:** prove what tests only sample, such as arithmetic over every input and invariants over any number of transactions ([proofs](proofs)). Compare a model with the deployed bytes, say what is assumed, and show that the proof fails once a rule is weakened, since a proof about something else also passes.
- **Golden vectors:** the values the scripts' own logic gives go to off-chain code as fixtures ([vector-gen](scripts/vector-gen/README.md)), and the tests replay them against the release binaries, so the SDK checks its arithmetic against what the chain runs.

## This deployment

- **Frozen:** the scripts are live on mainnet and can't change. Keep `scripts/contracts`, `scripts/build`, `scripts/deployment`, `scripts/Cargo.toml`, `scripts/rust-toolchain`, `scripts/Cross.toml`, `scripts/capsule.toml` byte-identical, plus the version and checksum of every `scripts/Cargo.lock` package the contracts resolve.
- **Lock format:** contracts (Rust 1.74) and tests (Rust 1.95) share `scripts/Cargo.lock`, which must stay `version = 3`. Newer cargo rewrites it to 4 on any dependency change: set it back.
- **Dependencies:** a tool whose crates would change `scripts/Cargo.lock` gets its own crate and lock (an empty `[workspace]` table), like `scripts/tests/mainnet`. Tooling stays Rust, while a proof uses the language of its prover.
- **Vulnerabilities:** a suspected one goes through [`SECURITY.md`](SECURITY.md), never into a commit, issue or pull request.
- **Writing:** docs, commits and pull requests describe the work, never the tools or models behind it.
