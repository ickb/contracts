import Ickb.Chain
/-
The deployed xUDT as a type script under the iCKB args `logic_hash ++ 0x80000000`: plain flags,
so no extension scripts. Source: `c/xudt_rce.c` of ckb-production-scripts at
abdcb117b512e35910fa8e30241a7a354e5cacf0, the commit that rebuilds to the deployed bytes.
-/
namespace Ickb.Xudt

/-- `parse_args` under the iCKB args: owner mode by an input lock (on by default) or, with
flag 0x80000000, by an input type. The output-type flag 0x40000000 is not set. The witness
`owner_script` route (`check_enhanced_owner_mode`) is assumed never to succeed (README,
Witness route). -/
def ownerMode (ctx : Ctx) : Bool :=
  ctx.ins.any (fun e => e.cell.lock == logicScript)
    || ctx.ins.any (fun e => e.cell.type == some logicScript)

/-- The loops of `simple_udt` over one group: every cell holds at least 16 data bytes
(`ERROR_ENCODING`), and the `u128` sum does not wrap (`ERROR_OVERFLOWING`). -/
def sumGroup : List Entry → Option Nat
  | [] => some 0
  | e :: es =>
    if e.cell.data.length < 16 then none
    else match sumGroup es with
      | none => none
      | some s => if leNat (e.cell.data.take 16) + s < U128 then some (leNat (e.cell.data.take 16) + s) else none

def group (cells : List Entry) : List Entry :=
  cells.filter (fun e => e.cell.type == some xudtScript)

/-- `main` then `simple_udt`: owner mode returns success, otherwise inputs cover outputs. -/
def ok (ctx : Ctx) : Bool :=
  if ownerMode ctx then true
  else match sumGroup (group ctx.ins), sumGroup (group ctx.outs) with
    | some i, some o => decide (o ≤ i)
    | _, _ => false

end Ickb.Xudt
