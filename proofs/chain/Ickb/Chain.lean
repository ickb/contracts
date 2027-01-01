import Ickb.Basic
/-
Cells, scripts, transactions as the scripts see them.
A script hash is modelled by the script itself: no two scripts share a hash (README, Hashes).
-/
namespace Ickb

structure Script where
  code : Nat
  hashType : Nat
  args : Bytes
deriving DecidableEq, Repr

def CODE_DAO : Nat := 1
def CODE_LOGIC : Nat := 2
def CODE_XUDT : Nat := 3
def CODE_OWNED : Nat := 4
def CODE_ORDER : Nat := 5

def HT_TYPE : Nat := 1
def HT_DATA1 : Nat := 2

/-- `{DAO_CODE_HASH, Type, []}`, whose hash is `DAO_HASH`. -/
def daoScript : Script := ⟨CODE_DAO, HT_TYPE, []⟩
/-- iCKB Logic as deployed: `{data hash of ickb_logic, Data1, []}`. -/
def logicScript : Script := ⟨CODE_LOGIC, HT_DATA1, []⟩
def ownedScript : Script := ⟨CODE_OWNED, HT_DATA1, []⟩
def orderScript : Script := ⟨CODE_ORDER, HT_DATA1, []⟩

/-- Script hash of `logicScript` on chain:
0xb73b6ab39d79390c6de90a09c96b290c331baf1798ed6f97aed02590929734e8. -/
def LOGIC_HASH : Bytes :=
  [183, 59, 106, 179, 157, 121, 57, 12, 109, 233, 10, 9, 201, 107, 41, 12,
   51, 27, 175, 23, 152, 237, 111, 151, 174, 208, 37, 144, 146, 151, 52, 232]

/-- `XUDT_ARGS_FLAGS`: 0x80000000 little-endian. -/
def XUDT_ARGS_FLAGS : Bytes := [0, 0, 0, 128]

/-- The iCKB xUDT: `{XUDT_CODE_HASH, Data1, logic_hash ++ flags}`. -/
def xudtScript : Script := ⟨CODE_XUDT, HT_DATA1, LOGIC_HASH ++ XUDT_ARGS_FLAGS⟩

structure Cell where
  capacity : Nat
  lock : Script
  type : Option Script
  data : Bytes
deriving DecidableEq, Repr

/-- Serialized script size counted by occupied capacity: code hash, hash type, args. -/
def Script.size (s : Script) : Nat := 33 + s.args.length

/-- Occupied capacity in shannons: 8 bytes of capacity, lock, type, data. -/
def Cell.occupied (c : Cell) : Nat :=
  (8 + c.lock.size + (match c.type with | none => 0 | some t => t.size) + c.data.length)
    * 100000000

structure OutPoint where
  tx : Bytes
  index : Nat
deriving DecidableEq, Repr

/-- What a script can read of a block header: its number (standing for its hash) and the
accumulated rate of its DAO field. -/
structure Header where
  number : Nat
  ar : Nat
deriving DecidableEq, Repr

/-- A cell on chain: where it is, what it is, and the header of the block that created it. -/
structure Entry where
  op : OutPoint
  cell : Cell
  hdr : Header
deriving DecidableEq, Repr

/-- `MetaPoint { tx_hash: Option<[u8; 32]>, index: i64 }`. -/
abbrev MetaPoint := Option Bytes × Int

inductive Src | input | output
deriving DecidableEq, Repr

/-- `extract_metapoint`: inputs give their out point, outputs `None` and `index as u32`. -/
def mpOf : Src → Entry → MetaPoint
  | .input, e => (some e.op.tx, (e.op.index : Int))
  | .output, e => (none, ((e.op.index % 4294967296 : Nat) : Int))

/-- The outputs of a transaction as chain entries. -/
def mkOuts (h : Bytes) (hdr : Header) (outs : List Cell) : List Entry :=
  outs.zipIdx.map fun p => ⟨⟨h, p.2⟩, p.1, hdr⟩

/-- What a script group reads: resolved inputs, outputs, header deps (by block number). -/
structure Ctx where
  ins : List Entry
  outs : List Entry
  deps : List Nat

/-- `has_empty_args` of `utils`. -/
def hasEmptyArgs (self : Script) (ctx : Ctx) : Bool :=
  if !self.args.isEmpty then false
  else if ctx.outs.any (fun e => e.cell.lock.code == self.code
      && e.cell.lock.hashType == self.hashType && e.cell.lock.args != self.args) then false
  else true

def ZERO8 : Bytes := [0, 0, 0, 0, 0, 0, 0, 0]

/-- `is_deposit_data`: exactly 8 zero bytes. -/
def isDepositData (d : Bytes) : Bool := d == ZERO8

/-- `is_withdrawal_request_data`: exactly 8 bytes, not all zero. -/
def isWithdrawalRequestData (d : Bytes) : Bool := d.length == 8 && d != ZERO8

/-- `extract_unused_capacity`: `capacity - occupied` on `u64`, which panics when negative. -/
def unusedCapacity (c : Cell) : Res Nat :=
  if c.capacity < c.occupied then .error PANIC else .ok (c.capacity - c.occupied)

end Ickb
