use super::*;

// Signature helpers for whole-transaction binding tests.
pub(super) fn blake160(data: &[u8]) -> Bytes {
    ckb_testtool::ckb_hash::blake2b_256(data)[..20].to_vec().into()
}

pub(super) fn sign_tx(tx: TransactionView, key: &Privkey) -> TransactionView {
    let inputs_len = tx.inputs().len();
    sign_tx_by_input_group(tx, key, 0, inputs_len)
}

pub(super) fn sign_tx_by_input_group(
    tx: TransactionView,
    key: &Privkey,
    begin_index: usize,
    group_len: usize,
) -> TransactionView {
    let group_indices = (begin_index..(begin_index + group_len)).collect::<Vec<_>>();
    sign_tx_by_input_indices(tx, key, &group_indices)
}

pub(super) fn sign_tx_by_input_indices(
    tx: TransactionView,
    key: &Privkey,
    group_indices: &[usize],
) -> TransactionView {
    let tx_hash = tx.hash();
    let inputs_len = tx.inputs().len();
    let (&begin_index, rest_group_indices) = group_indices.split_first().expect("non-empty input group");
    assert!(
        group_indices.windows(2).all(|indices| indices[0] < indices[1]),
        "input group indices must be strictly increasing"
    );
    assert!(group_indices.last().expect("input group") < &inputs_len, "input group index out of bounds");
    let mut signed_witnesses: Vec<ckb_testtool::ckb_types::packed::Bytes> = tx
        .inputs()
        .into_iter()
        .enumerate()
        .map(|(i, _)| {
            if i == begin_index {
                let mut blake2b = ckb_testtool::ckb_hash::new_blake2b();
                let mut message = [0u8; 32];
                blake2b.update(&tx_hash.raw_data());

                let witness = WitnessArgs::new_unchecked(tx.witnesses().get(i).unwrap().unpack());
                let zero_lock: Bytes = vec![0u8; SIGNATURE_SIZE].into();
                let witness_for_digest = witness.clone().as_builder().lock(Some(zero_lock).pack()).build();
                let witness_len = witness_for_digest.as_bytes().len() as u64;
                blake2b.update(&witness_len.to_le_bytes());
                blake2b.update(&witness_for_digest.as_bytes());
                // CKB sighash signs the rest of the current input group, then any trailing extra
                // witnesses after all inputs. It does not cover other input groups.
                rest_group_indices.iter().for_each(|&n| {
                    let witness = tx.witnesses().get(n).unwrap();
                    let witness_len = witness.raw_data().len() as u64;
                    blake2b.update(&witness_len.to_le_bytes());
                    blake2b.update(&witness.raw_data());
                });
                (inputs_len..tx.witnesses().len()).for_each(|n| {
                    let witness = tx.witnesses().get(n).unwrap();
                    let witness_len = witness.raw_data().len() as u64;
                    blake2b.update(&witness_len.to_le_bytes());
                    blake2b.update(&witness.raw_data());
                });
                blake2b.finalize(&mut message);
                let message = ckb_testtool::ckb_types::H256::from(message);
                let sig = key.sign_recoverable(&message).expect("sign");
                witness
                    .as_builder()
                    .lock(Some(Bytes::from(sig.serialize().to_vec())).pack())
                    .build()
                    .as_bytes()
                    .pack()
            } else {
                tx.witnesses().get(i).unwrap_or_default()
            }
        })
        .collect();
    for i in signed_witnesses.len()..tx.witnesses().len() {
        signed_witnesses.push(tx.witnesses().get(i).unwrap());
    }
    tx.as_advanced_builder().set_witnesses(signed_witnesses).build()
}

pub(super) fn secp_lock(context: &mut Context) -> (Privkey, Script, CellDep) {
    let sighash_out_point = bundled_cell(context, "specs/cells/secp256k1_blake160_sighash_all");
    let secp_data_out_point = bundled_cell(context, "specs/cells/secp256k1_data");
    let privkey = Generator::random_privkey();
    let pubkey = privkey.pubkey().expect("pubkey");
    let args = blake160(&pubkey.serialize());
    let lock = context
        .build_script_with_hash_type(&sighash_out_point, ScriptHashType::Data, args)
        .expect("secp lock");
    let secp_data_dep = CellDep::new_builder()
        .out_point(secp_data_out_point)
        .dep_type(ckb_testtool::ckb_types::core::DepType::Code)
        .build();
    (privkey, lock, secp_data_dep)
}

#[test]
fn sign_tx_by_input_group_covers_trailing_extra_witnesses_for_later_groups() {
    let mut context = Context::default();
    let passthrough_lock = always_success_lock(&mut context);
    let (privkey, protected_lock, secp_data_dep) = secp_lock(&mut context);

    let passthrough_input = context.create_cell(
        cell(1_000 * CKB, &passthrough_lock, None),
        Bytes::new(),
    );
    let protected_input = context.create_cell(
        cell(1_000 * CKB, &protected_lock, None),
        Bytes::new(),
    );

    let trailing_extra = Bytes::from_static(b"trailing-extra");
    let tx = TransactionBuilder::default()
        .input(input(passthrough_input))
        .input(input(protected_input))
        .output(cell(1_800 * CKB, &passthrough_lock, None))
        .output_data(Bytes::new().pack())
        .witness(Bytes::new().pack())
        .witness(empty_witness().pack())
        .witness(trailing_extra.pack())
        .cell_dep(secp_data_dep)
        .build();

    let tx = sign_tx_by_input_group(context.complete_tx(tx), &privkey, 1, 1);
    context
        .verify(&tx, MAX_CYCLES)
        .expect("later secp input group should verify when the trailing extra witness stays unchanged");

    let replaced = |index: usize| {
        let mut witnesses: Vec<_> = tx.witnesses().into_iter().collect();
        witnesses[index] = Bytes::from_static(b"updated").pack();
        tx.as_advanced_builder().set_witnesses(witnesses).build()
    };
    context
        .verify(&replaced(0), MAX_CYCLES)
        .expect("the signature leaves out the witness of another input group");
    fail(&context, &replaced(2), ERROR_SECP256K1_BLAKE160_SIGHASH_ALL);
}

#[test]
fn sign_tx_by_input_indices_signs_a_noncontiguous_secp_group() {
    let mut context = Context::default();
    let passthrough_lock = always_success_lock(&mut context);
    let (privkey, protected_lock, secp_data_dep) = secp_lock(&mut context);

    let protected_input_0 = context.create_cell(
        cell(1_000 * CKB, &protected_lock, None),
        Bytes::new(),
    );
    let passthrough_input = context.create_cell(
        cell(1_000 * CKB, &passthrough_lock, None),
        Bytes::new(),
    );
    let protected_input_2 = context.create_cell(
        cell(1_000 * CKB, &protected_lock, None),
        Bytes::new(),
    );

    let tx = TransactionBuilder::default()
        .input(input(protected_input_0))
        .input(input(passthrough_input))
        .input(input(protected_input_2))
        .output(cell(2_800 * CKB, &passthrough_lock, None))
        .output_data(Bytes::new().pack())
        .witness(empty_witness().pack())
        .witness(Bytes::new().pack())
        .witness(Bytes::from_static(b"noncontiguous-group-witness").pack())
        .cell_dep(secp_data_dep)
        .build();

    let tx = sign_tx_by_input_indices(context.complete_tx(tx), &privkey, &[0, 2]);
    context
        .verify(&tx, MAX_CYCLES)
        .expect("noncontiguous secp input group should verify");

    let tampered_tx = tx
        .as_advanced_builder()
        .set_witnesses(vec![
            tx.witnesses().get(0).expect("signed witness"),
            tx.witnesses().get(1).expect("passthrough witness"),
            Bytes::from_static(b"tampered-group-witness").pack(),
        ])
        .build();
    fail(&context, &tampered_tx, ERROR_SECP256K1_BLAKE160_SIGHASH_ALL);
}
