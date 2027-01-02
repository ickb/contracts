//! The proofs, a file for each part of the scripts.
pub mod allocator;
pub mod any_length;
pub mod c_routines;
pub mod division;
pub mod ickb_cells;
pub mod ickb_totals;
pub mod identity;
pub mod map_insert;
pub mod map_iterate;
pub mod map_search;
pub mod math256;
pub mod orders;
pub mod owners;
pub mod stops;
pub mod token_hash;

use crate::engine::{Files, Script, Statement, SCRIPTS};

type Run = Box<dyn Fn(&Files, usize) -> Vec<Statement> + Send + Sync>;

/// A proof runs in one or more parts, each on a thread of its own. Its statements hold once all parts have passed.
pub struct Proof {
    pub name: String,
    /// The statements in the order it proves them.
    pub proves: Vec<String>,
    pub parts: usize,
    pub run: Run,
}

/// All proofs, the longest first.
pub fn proofs() -> Vec<Proof> {
    use Script::*;
    let mut proofs = vec![];
    let mut add = |name: &str, proves: &[&str], parts: usize, run: Run| {
        proofs.push(Proof { name: name.into(), proves: proves.iter().map(|s| s.to_string()).collect(), parts, run });
    };
    add("math256 product", &["c256_mul"], math256::PRODUCT_PARTS, Box::new(math256::prove_product));
    add("orders pairs", &["order_pairs"], 1, Box::new(|files, _| orders::prove_pairs(files)));
    add("division", &["udivti3"], 1, Box::new(|files, _| division::prove(files)));
    for script in SCRIPTS {
        let mut proves = vec![format!("script_hash_{script}"), format!("empty_args_{script}")];
        proves.extend((script == IckbLogic).then(|| "cell_type_iter".into()));
        let proves: Vec<&str> = proves.iter().map(String::as_str).collect();
        add(&format!("identity {script}"), &proves, 1, Box::new(move |files, _| identity::prove(files, script)));
    }
    for script in SCRIPTS {
        let run = move |files: &Files, part| allocator::prove(files, script, part, allocator::PARTS, 1);
        add(&format!("allocator {script}"), &[&format!("allocator_{script}")], allocator::PARTS, Box::new(run));
    }
    for (side, name) in [(1, "inputs"), (2, "outputs")] {
        let run = move |files: &Files, _| orders::prove_side(files, side);
        add(&format!("orders {name}"), &[&format!("order_{name}")], 1, Box::new(run));
    }
    for part in 0..division::ESTIMATE_PARTS {
        let name = format!("estimate {part}/{}", division::ESTIMATE_PARTS);
        add(&format!("division {name}"), &[&name], 1, Box::new(move |_, _| division::prove_estimate(part)));
    }
    let routines = ["memcpy", "memset", "memcmp", "memmove"];
    add(
        "c_routines",
        &routines,
        c_routines::PARTS,
        Box::new(|files, part| c_routines::prove(files, part, c_routines::PARTS)),
    );
    add("c_routines moves", &["moves"], 1, Box::new(|files, _| c_routines::prove_moves(files)));
    let any = ["memcpy_any", "memset_any"];
    add("c_routines any length", &any, 1, Box::new(|files, _| any_length::prove(files)));
    let searches = ["u64_search", "metapoint_search_limit_order", "metapoint_search_owned_owner"];
    add("map_search", &searches, 1, Box::new(|files, _| map_search::prove(files)));
    add("ickb_totals", &["ickb_main"], 1, Box::new(|files, _| ickb_totals::prove(files)));
    let cells = ["spec_eq", "receipt", "udt", "rate", "unused", "is_deposit_data", "deposit_to_ickb", "next"];
    add("ickb_cells", &cells, 1, Box::new(|files, _| ickb_cells::prove(files)));
    for script in SCRIPTS {
        let run = move |files: &Files, _| map_insert::prove(files, script);
        add(&format!("map_insert {script}"), &[&format!("map_insert_{script}")], 1, Box::new(run));
    }
    add("owners", &["owned_owner_main"], 1, Box::new(|files, _| owners::prove(files)));
    for script in SCRIPTS {
        let run = move |files: &Files, _| map_iterate::prove(files, script);
        add(&format!("map_iterate {script}"), &[&format!("map_iterate_{script}")], 1, Box::new(run));
    }
    add("math256", &["c256"], 1, Box::new(|files, _| math256::prove(files)));
    add("token_hash", &["hash"], 1, Box::new(|files, _| token_hash::prove(files)));
    let panics = ["panic_ickb_logic", "panic_limit_order", "panic_owned_owner"];
    add("stops", &panics, 1, Box::new(|files, _| stops::prove(files)));
    proofs
}
