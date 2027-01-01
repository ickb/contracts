use super::*;

/// `before` of `token` turned into `after`, with `payload` at each place xUDT reads its owner script
/// from: `input_type` of its first input's witness or, when that input or its witness is missing,
/// `output_type` of the witness at its first output's index. Each lists `code` as a cell dep.
fn witness_routes(context: &mut Context, token: &Script, code: &OutPoint, payload: Bytes, before: u128, after: u128) -> [TransactionView; 3] {
    let env = Env::new(context);
    let udt = |amount| Cell { type_: Some(token.clone()), ..env.udt(amount) };
    let in_input_type = In { witness: witness_with_input_type(payload.clone()), ..In::new(udt(before)) };
    let in_output_type = In { witness: witness_with_output_type(payload), ..env.funding_input() };
    [
        vec![in_input_type, env.funding_input()],
        vec![in_output_type.clone()],
        vec![in_output_type, In::new(udt(before))],
    ]
    .map(|inputs| {
        let tx = TxSpec { inputs, outputs: vec![udt(after).into()], ..Default::default() }.build(context);
        // Only the first witness stays, so in the last route the xUDT input has none.
        let first = tx.witnesses().get(0).expect("first witness");
        tx.as_advanced_builder().set_witnesses(vec![first]).cell_dep(CellDep::new_builder().out_point(code.clone()).build()).build()
    })
}

/// The smallest shared library xUDT can load: its `validate` returns `code`.
fn validate_library(code: u8) -> Bytes {
    let mut elf = vec![0; 400];
    let mut put = |at: usize, width: usize, values: &[u64]| {
        for (field, value) in elf[at..].chunks_mut(width).zip(values) {
            field.copy_from_slice(&value.to_le_bytes()[..width]);
        }
    };
    // ELF header: a 64-bit RISC-V shared object, one segment header at 64, three section headers at 208.
    put(0, 8, &[0x0001_0102_464c_457f]);
    put(16, 2, &[3, 243]);
    put(20, 4, &[1]);
    put(24, 8, &[0, 64, 208]);
    put(52, 2, &[64, 56, 1, 64, 3, 2]);
    // One executable segment: everything up to the section headers, at address 0.
    put(64, 4, &[1, 5]);
    put(72, 8, &[0, 0, 0, 208, 208, 4096]);
    // li a0, code; ret
    put(120, 4, &[0x513 | u64::from(code) << 20, 0x8067]);
    // Symbol 1: the global function `validate` at 120. Symbol 0 is null.
    put(152, 4, &[1]);
    put(156, 2, &[0x12, 1]);
    put(160, 8, &[120, 8]);
    // Section 1 holds the dynamic symbols, section 2 the strings, whose size leaves the room the loader wants.
    put(272, 4, &[0, 11]);
    put(280, 8, &[2, 128, 128, 48, 0, 8, 24]);
    put(336, 4, &[10, 3]);
    put(344, 8, &[2, 176, 176, 24, 0, 8, 0]);
    elf[176..194].copy_from_slice(b"\0validate\0.dynstr\0");
    elf.into()
}

// Name the genuine ickb_logic as owner in a witness, with its deployed binary as a cell dep: xUDT finds
// the hash it wants and loads that binary as a library. The binary has no dynamic symbols, so the load
// fails and the amount check refuses the growth. The same witness lets a transaction that adds nothing pass.
#[test]
fn a_witness_that_names_ickb_logic_does_not_let_supply_grow() {
    let mut context = Context::default();
    let (ickb_logic, xudt) = ickb_logic_and_xudt_scripts(&mut context);
    let code = context.get_cell_by_data_hash(&ickb_logic.code_hash()).expect("ickb_logic cell");
    let payload = xudt_owner_script_witness(ickb_logic);
    for tx in witness_routes(&mut context, &xudt, &code, payload.clone(), 1, 2) {
        fail(&context, &tx, ERROR_XUDT_AMOUNT);
    }
    for tx in witness_routes(&mut context, &xudt, &code, payload, 0, 0) {
        context.verify(&tx, MAX_CYCLES).expect("an even transaction");
    }
}

// The control for the test above: an owner that xUDT can load does let its own token grow through each of
// the three witnesses, unless its `validate` refuses. So they reach the loader, and only the ickb_logic
// bytes shut this route for iCKB.
#[test]
fn a_witness_owner_counts_when_its_code_loads_and_accepts() {
    for code in [0, 1] {
        let mut context = Context::default();
        let library = deployed_cell(&mut context, validate_library(code));
        let owner = context.build_script_with_hash_type(&library, ScriptHashType::Data1, Bytes::new()).expect("library script");
        let token = xudt_script(&mut context, &owner);
        for tx in witness_routes(&mut context, &token, &library, xudt_owner_script_witness(owner), 1, 2) {
            if code == 0 {
                context.verify(&tx, MAX_CYCLES).expect("the library accepts");
            } else {
                fail(&context, &tx, ERROR_XUDT_AMOUNT);
            }
        }
    }
}
