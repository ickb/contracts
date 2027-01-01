//! The deployed scripts, and where their functions lie. Stripped binaries carry no names: scripts/tests/coverage links
//! the same bytes again with their symbols, and the `symbols` command shows the name behind each address.
use std::fmt;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash, serde::Serialize, serde::Deserialize)]
pub enum Script {
    IckbLogic,
    LimitOrder,
    OwnedOwner,
    /// The token contract iCKB uses. Only the fusion check looks at its code.
    Xudt,
}
use Script::*;

/// The three scripts of iCKB.
pub const SCRIPTS: [Script; 3] = [IckbLogic, LimitOrder, OwnedOwner];

impl fmt::Display for Script {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.pad(["ickb_logic", "limit_order", "owned_owner", "xudt"][*self as usize])
    }
}

/// The files the proofs look at. A control changes a byte or two in its copy.
#[derive(Clone)]
pub struct Files([Arc<[u8]>; 4]);

impl Files {
    pub fn deployed() -> Files {
        Files([
            Arc::from(&include_bytes!("../../../../scripts/build/release/ickb_logic")[..]),
            Arc::from(&include_bytes!("../../../../scripts/build/release/limit_order")[..]),
            Arc::from(&include_bytes!("../../../../scripts/build/release/owned_owner")[..]),
            Arc::from(&include_bytes!("../../../../scripts/build/release/xudt")[..]),
        ])
    }

    pub fn get(&self, script: Script) -> &[u8] {
        &self.0[script as usize]
    }

    pub fn with(&self, script: Script, file: Vec<u8>) -> Files {
        let mut files = self.clone();
        files.0[script as usize] = file.into();
        files
    }
}

macro_rules! functions {
    ($($name:ident: $ickb:literal $limit:literal $owned:literal,)*) => {
        /// The first instruction of each function. 0: the script doesn't have it.
        #[derive(Clone, Copy)]
        pub struct At { $(pub $name: u64,)* }

        impl Script {
            pub fn functions(self) -> At {
                At { $($name: [$ickb, $limit, $owned, 0][self as usize],)* }
            }

            pub fn named_functions(self) -> Vec<(&'static str, u64)> {
                [$((stringify!($name), [$ickb, $limit, $owned, 0][self as usize]),)*].into_iter().filter(|(_, at)| *at != 0).collect()
            }
        }
    };
}
functions! {
    main: 0x15524 0x13828 0x133c2,
    has_empty_args: 0x15db8 0x1566a 0x13ee2,
    load_script_hash: 0x16124 0x15a46 0x142be,
    array_eq: 0x16108 0x15a2a 0x142a2,
    map_entry: 0x14114 0x1293e 0x1289e,
    map_or_insert: 0x1434c 0x12c70 0x12b7e,
    map_dying_next: 0x1419a 0x12a72 0x129cc,
    map_drop: 0x140a6 0x1291e 0x1287e,
    rust_alloc: 0x15c0a 0x1516c 0x13c0c,
    rust_dealloc: 0x15c20 0x15182 0x13c22,
    alloc: 0x17a10 0x17330 0x15af0,
    dealloc: 0x17af8 0x17418 0x15bd8,
    buddy_malloc: 0x17458 0x16d78 0x15538,
    buddy_free: 0x17610 0x16f30 0x156f0,
    fast_new: 0x178a6 0x171c6 0x15986,
    memset: 0x1699e 0x162be 0x14a7e,
    memcpy: 0x16a5e 0x1637e 0x14b3e,
    memcmp: 0x16de0 0x16700 0x14ec0,
    memmove: 0x16e06 0x16726 0x14ee6,
    after_memmove: 0x16efc 0x1681c 0x14fdc,
    panic: 0x1bc1c 0x18670 0x16de6,
    panic_fmt: 0x1bbbe 0x18612 0x16d88,
    expect_failed: 0x1bb84 0x185d8 0x16d4e,
    already_borrowed: 0x1b84a 0x185a0 0x16d16,
    slice_end_fail: 0x1cc1c 0x18bbc 0x17332,
    out_of_memory: 0x1b6d6 0x18496 0x16c0c,
    cell_type_iter: 0x14ec4 0 0,
    cell_type_next: 0x14a20 0 0,
    deposit_to_ickb: 0x1535e 0 0,
    extract_receipt_data: 0x154b8 0 0,
    is_deposit_data: 0x15d80 0 0,
    extract_udt_amount: 0x15f86 0 0,
    extract_unused_capacity: 0x15fe0 0 0,
    extract_accumulated_rate: 0x1606a 0 0,
    u128_div_rem: 0x1d99e 0 0,
    udivti3: 0x1df12 0 0,
    blake2b_256: 0x1802e 0 0,
    is_zero: 0 0x152e2 0,
    add: 0 0x1530a 0,
    sub: 0 0x153b4 0,
    mul: 0 0x1546e 0,
    from_u64: 0 0x15646 0,
    from_u128: 0 0x15658 0,
    partial_cmp: 0 0x18436 0,
    bounds_check: 0 0x1869c 0,
}
