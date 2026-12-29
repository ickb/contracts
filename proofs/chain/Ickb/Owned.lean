import Ickb.Chain
/-
`scripts/contracts/owned_owner/src/entry.rs`, transcribed. Line references are to it.
-/
namespace Ickb.Owned

def ENCODING : Int := 4
def NOT_EMPTY_ARGS : Int := 5
def NOT_WITHDRAWAL_REQUEST : Int := 6
def SCRIPT_MISUSE : Int := 7
def MISMATCH : Int := 8

/-- `BTreeMap<MetaPoint, Accounting>` as a total map plus the keys inserted. The counters
are `u64` and cannot overflow on a transaction that fits a block. -/
structure Acc where
  owned : MetaPoint → Nat
  owner : MetaPoint → Nat
  keys : List MetaPoint

def Acc.empty : Acc := ⟨fun _ => 0, fun _ => 0, []⟩

/-- `extract_owned_metapoint` (entry.rs:76-90): the owner's own metapoint moved by the
signed distance in its first 4 data bytes; shorter data is `Encoding`. -/
def ownedMetapoint (src : Src) (e : Entry) : Res MetaPoint :=
  if e.cell.data.length < 4 then .error ENCODING
  else .ok ((mpOf src e).1, (mpOf src e).2 + leI32 (e.cell.data.take 4))

/-- One turn of the inner loop of `main` (entry.rs:32-55). -/
def step (self : Script) (src : Src) (a : Acc) (e : Entry) : Res Acc :=
  match decide (e.cell.lock = self), decide (e.cell.type = some self) with
  | false, false => pure a
  | false, true => do
    let k ← ownedMetapoint src e
    pure { a with owner := fun k' => if k' = k then a.owner k' + 1 else a.owner k'
                  keys := k :: a.keys }
  | true, false =>
    if !(decide (e.cell.type = some daoScript)) || !(isWithdrawalRequestData e.cell.data) then
      throw NOT_WITHDRAWAL_REQUEST
    else
      let k := mpOf src e
      pure { a with owned := fun k' => if k' = k then a.owned k' + 1 else a.owned k'
                    keys := k :: a.keys }
  | true, true => throw SCRIPT_MISUSE

/-- The body of `for source in [Input, Output]` (entry.rs:29-62). -/
def checkSource (self : Script) (src : Src) (cells : List Entry) : Res Unit := do
  let a ← cells.foldlM (step self src) Acc.empty
  if a.keys.any (fun k => a.owned k != 1 || a.owner k != 1) then throw MISMATCH

/-- `main` (entry.rs:15-65). -/
def main (self : Script) (ctx : Ctx) : Res Unit := do
  if !hasEmptyArgs self ctx then throw NOT_EMPTY_ARGS
  checkSource self .input ctx.ins
  checkSource self .output ctx.outs

end Ickb.Owned
