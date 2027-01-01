import Ickb.Chain
/-
`scripts/contracts/ickb_logic`, transcribed. Line references are to `src/entry.rs`,
`src/celltype.rs`, `src/utils.rs` and `utils/src/utils.rs`: the source is frozen.
-/
namespace Ickb.Logic

def ITEM_MISSING : Int := 2
def ENCODING : Int := 4
def NOT_EMPTY_ARGS : Int := 5
def SCRIPT_MISUSE : Int := 6
def DEPOSIT_TOO_SMALL : Int := 7
def DEPOSIT_TOO_BIG : Int := 8
def EMPTY_RECEIPT : Int := 9
def RECEIPT_MISMATCH : Int := 10
def AMOUNT_MISMATCH : Int := 11
def AMOUNT_UNREASONABLY_BIG : Int := 12

def GENESIS_AR : Nat := 10000000000000000
def MIN_DEPOSIT : Nat := 100000000000
def MAX_DEPOSIT : Nat := 100000000000000
def SOFT_CAP : Nat := 10000000000000

inductive ScriptType | none | unknown | daoDeposit | ickbLogic | ickbUdt
deriving DecidableEq

inductive CellType | unknown | deposit | receipt | udt
deriving DecidableEq

/-- `CellTypeIter::script_type` (celltype.rs:95-112). `self` is the running script; past
`has_empty_args` it is `logicScript`, so its xUDT is `xudtScript`. -/
def scriptType (self : Script) (data : Bytes) (h : Script) : ScriptType :=
  if h = daoScript then
    if isDepositData data then .daoDeposit else .unknown
  else if h = xudtScript then .ickbUdt
  else if h = self then .ickbLogic
  else .unknown

/-- The match of `CellTypeIter::next` (celltype.rs:60-82). -/
def classify (self : Script) (c : Cell) : Res CellType :=
  let l := scriptType self c.data c.lock
  let t := match c.type with
    | none => ScriptType.none
    | some h => scriptType self c.data h
  match l, t with
  | .daoDeposit, _ => .error SCRIPT_MISUSE
  | .ickbUdt, _ => .error SCRIPT_MISUSE
  | .none, _ => .error SCRIPT_MISUSE
  | .ickbLogic, .daoDeposit => .ok .deposit
  | .ickbLogic, _ => .error SCRIPT_MISUSE
  | _, .ickbLogic => .ok .receipt
  | _, .ickbUdt => .ok .udt
  | .unknown, _ => .ok .unknown

/-- `extract_receipt_data` (utils.rs:18-40): a 12-byte prefix, shorter data is `Encoding`. -/
def extractReceipt (d : Bytes) : Res (Nat × Nat) :=
  if d.length < 12 then .error ENCODING
  else .ok (leNat (d.take 4), leNat ((d.drop 4).take 8))

/-- `extract_udt_amount`: a 16-byte prefix, shorter data is `Encoding`. -/
def extractUdt (d : Bytes) : Res Nat :=
  if d.length < 16 then .error ENCODING else .ok (leNat (d.take 16))

/-- The arithmetic of `deposit_to_ickb` (entry.rs:71-84) once the rate is loaded. -/
def toIckb (amount ar : Nat) : Nat :=
  let x := amount * GENESIS_AR / ar
  if x > SOFT_CAP then x - (x - SOFT_CAP) / 10 else x

/-- `deposit_to_ickb`: the header must be a header dep (`ItemMissing`), the product is
checked, a zero rate panics. -/
def depositToIckb (ctx : Ctx) (e : Entry) (amount : Nat) : Res Nat :=
  if e.hdr.number ∉ ctx.deps then .error ITEM_MISSING
  else if ¬ amount * GENESIS_AR < U128 then .error PANIC
  else if e.hdr.ar = 0 then .error PANIC
  else .ok (toIckb amount e.hdr.ar)

structure InAcc where
  udt : Nat
  receipts : Nat
  deposits : Nat

/-- One turn of the loop of `check_input` (entry.rs:44-66). -/
def inStep (self : Script) (ctx : Ctx) (acc : InAcc) (e : Entry) : Res InAcc := do
  match ← classify self e.cell with
  | .deposit =>
    let amount ← unusedCapacity e.cell
    let v ← depositToIckb ctx e amount
    let d ← add128 acc.deposits v
    pure { acc with deposits := d }
  | .receipt =>
    let (q, amount) ← extractReceipt e.cell.data
    let v ← depositToIckb ctx e amount
    let m ← mul128 q v
    let r ← add128 acc.receipts m
    pure { acc with receipts := r }
  | .udt =>
    let a ← extractUdt e.cell.data
    let u ← add128 acc.udt a
    pure { acc with udt := u }
  | .unknown => pure acc

def checkInput (self : Script) (ctx : Ctx) : Res InAcc :=
  ctx.ins.foldlM (inStep self ctx) ⟨0, 0, 0⟩

/-- `BTreeMap<u64, Accounting>` as a total map (absent keys hold the default) plus the keys
inserted, and the running xUDT total. -/
structure OutAcc where
  deposited : Nat → Nat
  receipted : Nat → Nat
  keys : List Nat
  udt : Nat

/-- One turn of the loop of `check_output` (entry.rs:95-129). The two counters are `u128`
and would need 2^96 cells to overflow, so they are not checked here. -/
def outStep (self : Script) (acc : OutAcc) (e : Entry) : Res OutAcc := do
  match ← classify self e.cell with
  | .deposit =>
    let amount ← unusedCapacity e.cell
    if amount < MIN_DEPOSIT then throw DEPOSIT_TOO_SMALL
    if amount > MAX_DEPOSIT then throw DEPOSIT_TOO_BIG
    pure { acc with
      deposited := fun k => if k = amount then acc.deposited k + 1 else acc.deposited k
      keys := amount :: acc.keys }
  | .receipt =>
    let (q, amount) ← extractReceipt e.cell.data
    if q = 0 then throw EMPTY_RECEIPT
    pure { acc with
      receipted := fun k => if k = amount then acc.receipted k + q else acc.receipted k
      keys := amount :: acc.keys }
  | .udt =>
    let a ← extractUdt e.cell.data
    if a ≥ U64 then throw AMOUNT_UNREASONABLY_BIG
    let u ← add128 acc.udt a
    pure { acc with udt := u }
  | .unknown => pure acc

def checkOutput (self : Script) (ctx : Ctx) : Res Nat := do
  let acc ← ctx.outs.foldlM (outStep self) ⟨fun _ => 0, fun _ => 0, [], 0⟩
  if acc.keys.any (fun k => acc.deposited k != acc.receipted k) then throw RECEIPT_MISMATCH
  pure acc.udt

/-- `main` (entry.rs:21-37). -/
def main (self : Script) (ctx : Ctx) : Res Unit := do
  if !hasEmptyArgs self ctx then throw NOT_EMPTY_ARGS
  let outUdt ← checkOutput self ctx
  let acc ← checkInput self ctx
  let l ← add128 acc.udt acc.receipts
  let r ← add128 outUdt acc.deposits
  if l ≠ r then throw AMOUNT_MISMATCH
  pure ()

end Ickb.Logic
