import Ickb.Chain
/-
`scripts/contracts/limit_order/src/entry.rs`, transcribed. Line references are to it.
-/
namespace Ickb.Order

def LENGTH_NOT_ENOUGH : Int := 3
def ENCODING : Int := 4
def NOT_EMPTY_ARGS : Int := 5
def DUPLICATED_MASTER : Int := 6
def INVALID_ACTION : Int := 7
def NON_ZERO_PADDING : Int := 8
def INVALID_RATIO : Int := 9
def INVALID_CKB_MIN_MATCH_LOG : Int := 10
def CONCAVE_RATIO : Int := 11
def BOTH_RATIO_NULL : Int := 12
def MISSING_UDT_TYPE : Int := 13
def SAME_MASTER : Int := 14
def SCRIPT_MISUSE : Int := 15
def DIFFERENT_INFO : Int := 16
def INVALID_MATCH : Int := 17
def DECREASING_VALUE : Int := 18
def ATTEMPT_TO_CHANGE_FULFILLED : Int := 19
def INSUFFICIENT_MATCH : Int := 20
def INVALID_CONFIGURATION : Int := 21

structure Ratio where
  ckbMul : Nat
  udtMul : Nat
deriving DecidableEq, Repr

structure Info where
  udtHash : Script
  ckbToUdt : Option Ratio
  udtToCkb : Option Ratio
  ckbMinMatch : Nat
deriving DecidableEq, Repr

structure Data where
  ckb : Nat
  udt : Nat
  ckbUnoccupied : Nat
  info : Info
deriving DecidableEq, Repr

def ZERO32 : Bytes := List.replicate 32 0

/-- `load_ratio` (entry.rs:211-219). -/
def loadRatio (ckbMul udtMul : Nat) : Res (Option Ratio) :=
  if ckbMul ≠ 0 ∧ udtMul ≠ 0 then .ok (some ⟨ckbMul, udtMul⟩)
  else if ckbMul = 0 ∧ udtMul = 0 then .ok none
  else .error INVALID_RATIO

/-- The master metapoint an order names (entry.rs:184-207): under `Mint` its own metapoint
moved by a signed distance, under `Match` an out point. `own` is the cell's own metapoint. -/
def keyOf (own : MetaPoint) (d : Bytes) : MetaPoint :=
  if leNat ((d.drop 16).take 4) = 0 then (own.1, own.2 + leI32 ((d.drop 52).take 4))
  else (some ((d.drop 20).take 32), (leNat ((d.drop 52).take 4) : Int))

/-- `c2u.ckb_mul * u2c.udt_mul < c2u.udt_mul * u2c.ckb_mul` when both ratios are set. -/
def concaveBad : Option Ratio → Option Ratio → Bool
  | some c2u, some u2c => decide (c2u.ckbMul * u2c.udtMul < c2u.udtMul * u2c.ckbMul)
  | _, _ => false

/-- The checks of `extract_order` (entry.rs:162-262), in its order. The data must be exactly
89 bytes. None of them depends on where the cell sits, except the metapoint (`keyOf`).
`C256` never overflows on these operands (64 x 64 bits); `ckb - occupied` panics if negative. -/
def extractData (c : Cell) : Res Data :=
  let d := c.data
  if d.length > 89 then .error LENGTH_NOT_ENOUGH
  else if d.length ≠ 89 then .error ENCODING
  else if leNat ((d.drop 16).take 4) ≠ 0 ∧ leNat ((d.drop 16).take 4) ≠ 1 then .error INVALID_ACTION
  else if leNat ((d.drop 16).take 4) = 0 ∧ (d.drop 20).take 32 ≠ ZERO32 then .error NON_ZERO_PADDING
  else match loadRatio (leNat ((d.drop 56).take 8)) (leNat ((d.drop 64).take 8)) with
    | .error e => .error e
    | .ok c2u =>
      match loadRatio (leNat ((d.drop 72).take 8)) (leNat ((d.drop 80).take 8)) with
      | .error e => .error e
      | .ok u2c =>
        if leNat ((d.drop 88).take 1) > 64 then .error INVALID_CKB_MIN_MATCH_LOG
        else if concaveBad c2u u2c then .error CONCAVE_RATIO
        else if c2u = none ∧ u2c = none then .error BOTH_RATIO_NULL
        else if c.capacity < c.occupied then .error PANIC
        else match c.type with
          | none => .error MISSING_UDT_TYPE
          | some t => .ok ⟨c.capacity, leNat (d.take 16), c.capacity - c.occupied,
              ⟨t, c2u, u2c, 2 ^ leNat ((d.drop 88).take 1)⟩⟩

/-- `extract_order`: the master metapoint and the order data. -/
def extractOrder (own : MetaPoint) (c : Cell) : Res (MetaPoint × Data) :=
  match extractData c with
  | .error e => .error e
  | .ok d => .ok (keyOf own c.data, d)

/-- The direction of a match (entry.rs:92-101): which ratio applies. -/
def dir (i o : Data) : Option (Bool × Ratio) :=
  match i.info.ckbToUdt, decide (i.ckb > o.ckb), i.info.udtToCkb, decide (i.udt > o.udt) with
  | some r, true, _, false => some (true, r)
  | _, false, some r, true => some (false, r)
  | _, _, _, _ => none

/-- `validate` (entry.rs:87-133). -/
def validate (i o : Data) : Res Unit :=
  if i.info ≠ o.info then .error DIFFERENT_INFO
  else match dir i o with
    | none => .error INVALID_MATCH
    | some (isCkbToUdt, r) =>
      if i.ckb * r.ckbMul + i.udt * r.udtMul > o.ckb * r.ckbMul + o.udt * r.udtMul then
        .error DECREASING_VALUE
      else if isCkbToUdt then
        if i.ckbUnoccupied = 0 then .error ATTEMPT_TO_CHANGE_FULFILLED
        else if o.ckbUnoccupied ≠ 0 ∧ i.ckb < o.ckb + i.info.ckbMinMatch then .error INSUFFICIENT_MATCH
        else .ok ()
      else
        if i.udt = 0 then .error ATTEMPT_TO_CHANGE_FULFILLED
        else if o.udt ≠ 0 ∧ i.udt * r.udtMul < o.udt * r.udtMul + i.info.ckbMinMatch * r.ckbMul then
          .error INSUFFICIENT_MATCH
        else .ok ()

/-- `Order { data, has_master }`. -/
structure Slot where
  data : Option Data
  hasMaster : Bool
deriving DecidableEq

def Slot.empty : Slot := ⟨none, false⟩

/-- `BTreeMap<MetaPoint, [Order; 2]>` as a total map (absent keys hold the default) plus the
keys inserted. -/
structure Acc where
  inp : MetaPoint → Slot
  out : MetaPoint → Slot
  keys : List MetaPoint

def Acc.get (a : Acc) : Src → MetaPoint → Slot
  | .input => a.inp
  | .output => a.out

def Acc.set (a : Acc) (src : Src) (k : MetaPoint) (s : Slot) : Acc :=
  match src with
  | .input => { a with inp := fun k' => if k' = k then s else a.inp k', keys := k :: a.keys }
  | .output => { a with out := fun k' => if k' = k then s else a.out k', keys := k :: a.keys }

/-- One turn of the inner loop of `main` (entry.rs:35-60). -/
def step (self : Script) (src : Src) (a : Acc) (e : Entry) : Res Acc :=
  match decide (e.cell.lock = self), decide (e.cell.type = some self) with
  | false, false => pure a
  | false, true =>
    let k := mpOf src e
    if (a.get src k).hasMaster then throw DUPLICATED_MASTER
    else pure (a.set src k { a.get src k with hasMaster := true })
  | true, false => do
    let (k, d) ← extractOrder (mpOf src e) e.cell
    if (a.get src k).data.isSome then throw SAME_MASTER
    else pure (a.set src k { a.get src k with data := some d })
  | true, true => throw SCRIPT_MISUSE

/-- The match on each map value (entry.rs:63-81). -/
def checkSlot (i o : Slot) : Res Unit :=
  match i.data, i.hasMaster, o.data, o.hasMaster with
  | none, false, some _, true => pure ()
  | some _, true, none, false => pure ()
  | some di, false, some dota, false => validate di dota
  | _, _, _, _ => throw INVALID_CONFIGURATION

/-- `Ord` of `MetaPoint`: `None` before `Some`, hashes bytewise, then the index. -/
def bytesLt : Bytes → Bytes → Bool
  | [], [] => false
  | [], _ :: _ => true
  | _ :: _, [] => false
  | a :: as, b :: bs => a < b || (a == b && bytesLt as bs)

def mpLe (a b : MetaPoint) : Bool :=
  match a.1, b.1 with
  | none, none => a.2 ≤ b.2
  | none, some _ => true
  | some _, none => false
  | some x, some y => bytesLt x y || (x == y && a.2 ≤ b.2)

def insertKey (k : MetaPoint) : List MetaPoint → List MetaPoint
  | [] => [k]
  | x :: xs => if mpLe k x then k :: x :: xs else x :: insertKey k xs

/-- The keys in the order a `BTreeMap` yields them (a key inserted twice repeats: its second
check gives the result of the first). -/
def sortKeys : List MetaPoint → List MetaPoint
  | [] => []
  | k :: ks => insertKey k (sortKeys ks)

/-- `main` (entry.rs:15-85). -/
def main (self : Script) (ctx : Ctx) : Res Unit := do
  if !hasEmptyArgs self ctx then throw NOT_EMPTY_ARGS
  let a ← ctx.ins.foldlM (step self .input) ⟨fun _ => Slot.empty, fun _ => Slot.empty, []⟩
  let a ← ctx.outs.foldlM (step self .output) a
  (sortKeys a.keys).forM (fun k => checkSlot (a.inp k) (a.out k))

end Ickb.Order
