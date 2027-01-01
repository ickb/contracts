use super::*;
use ckb_testtool::ckb_script::{TransactionScriptsVerifier, TxVerifyEnv};
use ckb_testtool::ckb_types::core::{cell::resolve_transaction, EpochNumberWithFraction, HeaderView};
use std::collections::HashSet;

// Replays committed mainnet transactions that touch the iCKB scripts through the fuzz oracle.
// Testnet runs the same deployment (same script hashes), so a testnet RPC URL works too.
// Each was accepted on chain, so a violation means the oracle mis-models a legitimate shape or
// the deployed scripts accepted a break. Each is also executed here twice, every script group
// against the cell deps the chain used. First under the chain's own consensus in the block that
// committed it, since the epoch selects the VM version of scripts referenced by `type`: it must take
// exactly the cycles the node recorded, or this harness runs scripts differently from the node. Then
// as every other test runs them, all hard forks active as on the chains today: a rejection
// there is a transaction shape that no longer works. Fixtures are fetched separately and read from
// `ICKB_MAINNET_FIXTURES`, so the test needs no network and stays out of the default suite:
//   cargo run --locked --release --manifest-path mainnet/Cargo.toml -- fetch ../build/release <out_dir> [rpc_url]
//   ICKB_MAINNET_FIXTURES=<out_dir>/fixtures.txt cargo test --locked -- --ignored mainnet
// both from scripts/tests.
//
// Fixture format, one record per line, hex without 0x:
//   scripts <ickb_logic> <ickb_xudt> <owned_owner> <limit_order> <dao>   (mainnet script hashes)
//   chain <genesis block hash>                                           (selects the bundled chain spec)
//   dep <molecule OutPoint> <molecule CellOutput> <data>                 (every cell dep and dep group member)
//   header <molecule Header>
//   tx <tx hash> <block hash> <cycles> <roles...> <molecule Transaction>
//   cell <molecule OutPoint> <block hash> <molecule CellOutput> <data>   (one per input, in order)
//   end

fn hex32(s: &str) -> Byte32 {
    Byte32::from_slice(&hex::decode(s.trim_start_matches("0x")).expect("hex")).expect("32 bytes")
}

/// The cycles `tx` takes in the block of `header`, through the node's own resolver and script verifier.
fn cycles_in_block(context: &Context, tx: &TransactionView, consensus: &Arc<Consensus>, header: &HeaderView) -> Result<u64, Error> {
    let loaded = Loaded(context);
    let resolved = resolve_transaction(tx.clone(), &mut HashSet::new(), &loaded, &loaded)?;
    let env = TxVerifyEnv::new_commit(header);
    TransactionScriptsVerifier::new(Arc::new(resolved), context.clone(), Arc::clone(consensus), Arc::new(env)).verify(consensus.max_block_cycles())
}

#[test]
#[ignore = "needs fetched mainnet fixtures in ICKB_MAINNET_FIXTURES"]
fn mainnet_transactions_keep_protocol_invariants() {
    let path = std::env::var("ICKB_MAINNET_FIXTURES").expect("ICKB_MAINNET_FIXTURES names the fixture file");
    let text = std::fs::read_to_string(&path).expect("read fixtures");
    let mut context = Context::default();
    let mut consensus = None;
    let (mut replayed, mut failures) = (0usize, Vec::new());
    let mut tx: Option<(TransactionView, HeaderView, u64, String)> = None;
    for line in text.lines() {
        let f: Vec<&str> = line.split(' ').collect();
        match f[0] {
            "scripts" => {
                // The oracle names scripts by the hashes every test context deploys; they must be the chain's.
                let expected: Vec<Byte32> = f[1..].iter().map(|s| hex32(s)).collect();
                let h = deployed();
                let actual = [&h.ickb, &h.xudt, &h.owned_owner, &h.limit_order, &h.dao];
                assert_eq!(actual.map(|h| h.clone()).to_vec(), expected, "deployed script hashes differ from the chain's");
            }
            "chain" => {
                let known = [mainnet(), bundled_consensus("specs/testnet.toml")];
                consensus = Some(known.into_iter().find(|c| c.genesis_hash() == hex32(f[1])).expect("mainnet or testnet genesis"));
            }
            "dep" => {
                let out_point = OutPoint::from_slice(&hex::decode(f[1]).expect("hex")).expect("out point");
                let output = CellOutput::from_slice(&hex::decode(f[2]).expect("hex")).expect("cell output");
                context.create_cell_with_out_point(out_point, output, Bytes::from(hex::decode(f[3]).expect("hex")));
            }
            "header" => {
                let header = Header::from_slice(&hex::decode(f[1]).expect("hex")).expect("header").into_view();
                context.insert_header(header);
            }
            "tx" => {
                let view = Transaction::from_slice(&hex::decode(f[f.len() - 1]).expect("hex")).expect("tx").into_view();
                assert_eq!(view.hash(), hex32(f[1]), "fixture transaction hash");
                let block = context.headers.get(&hex32(f[2])).expect("the transaction's own block header").clone();
                tx = Some((view, block, f[3].parse().expect("cycles"), f[4..f.len() - 1].join(" ")));
            }
            "cell" => {
                let out_point = OutPoint::from_slice(&hex::decode(f[1]).expect("hex")).expect("out point");
                let output = CellOutput::from_slice(&hex::decode(f[3]).expect("hex")).expect("cell output");
                let data = Bytes::from(hex::decode(f[4]).expect("hex"));
                context.create_cell_with_out_point(out_point.clone(), output, data);
                context.link_cell_with_block(out_point, hex32(f[2]), 0);
            }
            "end" => {
                let (view, block, recorded, roles) = tx.take().expect("end without tx");
                let consensus = consensus.as_ref().expect("a chain record before the transactions");
                let mut violations = check_invariants(&context, &view);
                // A committed transaction passed the node, so a rejection here is a harness bug.
                violations.extend(context.node_rejection(&view).map(|r| format!("the node check rejects it: {r}")));
                match cycles_in_block(&context, &view, consensus, &block) {
                    Err(e) => violations.push(format!("the scripts reject it in its own block: {e}")),
                    Ok(cycles) if cycles != recorded => violations.push(format!("it takes {cycles} cycles, the chain recorded {recorded}")),
                    Ok(_) => (),
                }
                violations.extend(context.verify_tx(&view, consensus.max_block_cycles()).err().map(|e| format!("the scripts reject it today: {e}")));
                if !violations.is_empty() {
                    failures.push(format!("{:#x} ({roles}):\n    {}", view.hash(), violations.join("\n    ")));
                }
                replayed += 1;
            }
            other => panic!("unknown fixture record {other}"),
        }
    }
    println!("replayed {replayed} transactions, {} with violations", failures.len());
    assert!(replayed > 0, "no transactions in {path}");
    assert!(failures.is_empty(), "{} transactions fail the oracle, the node check or the scripts:\n{}", failures.len(), failures.join("\n"));
}

/// The control of the cycle comparison: one transaction whose lock is referenced by `type` takes
/// other cycles in the last epoch before VM version 2 than in the first epoch with it, on each chain.
#[test]
fn a_block_selects_the_vm_of_type_referenced_scripts() {
    let mut context = Context::default();
    let (privkey, data_lock, secp_data_dep) = secp_lock(&mut context);
    let code = context.get_cell_by_data_hash(&data_lock.code_hash()).expect("secp code cell");
    let lock = context.build_script_with_hash_type(&code, ScriptHashType::Type, data_lock.args().raw_data()).expect("secp lock by type");
    let funding = context.create_cell(cell(1_000 * CKB, &lock, None), Bytes::new());
    let tx = TransactionBuilder::default()
        .input(input(funding))
        .output(cell(1_000 * CKB, &lock, None))
        .output_data(Bytes::new().pack())
        .witness(empty_witness().pack())
        .cell_dep(secp_data_dep)
        .build();
    let tx = sign_tx(context.complete_tx(tx), &privkey);
    let today = context.verify(&tx, MAX_CYCLES).expect("signed");
    for consensus in [mainnet(), bundled_consensus("specs/testnet.toml")] {
        let fork = consensus.hardfork_switch().ckb2023.vm_version_2_and_syscalls_3();
        let cycles = |epoch| {
            let header = HeaderBuilder::default().epoch(EpochNumberWithFraction::new(epoch, 0, 1800)).build();
            cycles_in_block(&context, &tx, &consensus, &header).expect("signed")
        };
        assert_eq!(cycles(fork), today, "every hard fork is active from epoch {fork}");
        assert_ne!(cycles(fork - 1), today, "epoch {} still runs VM version 1", fork - 1);
    }
}
