import Ickb.Step
/-
The comparison with the deployed bytes: reads transactions and the exit code of each script
group as the release binaries gave it (written by the `lean_model` test of `scripts/tests`),
recomputes every modelled group with the functions the proofs are about, and prints each
disagreement.
-/
open Ickb

def hexVal (c : Char) : Nat :=
  if '0' ≤ c ∧ c ≤ '9' then c.toNat - '0'.toNat
  else if 'a' ≤ c ∧ c ≤ 'f' then c.toNat - 'a'.toNat + 10
  else 0

def hexBytes : List Char → Bytes
  | a :: b :: rest => UInt8.ofNat (hexVal a * 16 + hexVal b) :: hexBytes rest
  | _ => []

def parseBytes (s : String) : Bytes := if s == "-" then [] else hexBytes s.toList

def parseScript (s : String) : Script :=
  match s.splitOn ":" with
  | [c, h, a] => ⟨c.toNat!, h.toNat!, parseBytes a⟩
  | _ => ⟨0, 0, []⟩

def parseType (s : String) : Option Script := if s == "-" then none else some (parseScript s)

structure Case where
  seed : String := ""
  ins : List Entry := []
  outs : List Cell := []
  deps : List Nat := []
  groups : List (String × Script × String) := []

def Case.ctx (c : Case) : Ctx := ⟨c.ins.reverse, mkOuts [] ⟨0, 0⟩ c.outs.reverse, c.deps⟩

def showRes (r : Res Unit) : String :=
  match r with
  | .ok _ => "0"
  | .error e => toString e

/-- The model's exit code for one group, or `none` when the model leaves the script open. -/
def modelVerdict (role : String) (sc : Script) (ctx : Ctx) : Option String :=
  if sc.hashType = HT_DATA1 ∧ sc.code = CODE_LOGIC then some (showRes (Logic.main sc ctx))
  else if sc.hashType = HT_DATA1 ∧ sc.code = CODE_ORDER then some (showRes (Order.main sc ctx))
  else if sc.hashType = HT_DATA1 ∧ sc.code = CODE_OWNED then some (showRes (Owned.main sc ctx))
  else if role == "T" ∧ sc = xudtScript then some (if Xudt.ok ctx then "0" else "fail")
  else none

def agrees (model actual : String) : Bool :=
  if model == "fail" then actual != "0" else model == actual

/-- Groups the model says run: input locks, and types of inputs and outputs. -/
def modelRuns (role : String) (sc : Script) (ctx : Ctx) : Bool :=
  if role == "L" then ctx.ins.any (fun e => e.cell.lock == sc)
  else ctx.ins.any (fun e => e.cell.type == some sc) || ctx.outs.any (fun e => e.cell.type == some sc)

structure Stats where
  cases : Nat := 0
  compared : Nat := 0
  open_ : Nat := 0
  mismatches : Nat := 0
  grouping : Nat := 0
  accepted : Nat := 0
  rejected : Nat := 0

def checkCase (c : Case) (st : Stats) : IO Stats := do
  let ctx := c.ctx
  let mut st := { st with cases := st.cases + 1 }
  for (role, sc, actual) in c.groups.reverse do
    if !modelRuns role sc ctx then
      st := { st with grouping := st.grouping + 1 }
      IO.println s!"GROUPING {c.seed}: the binaries ran {role} {repr sc}, the model has no such group"
    match modelVerdict role sc ctx with
    | none => st := { st with open_ := st.open_ + 1 }
    | some m =>
      st := { st with compared := st.compared + 1 }
      if actual == "0" then st := { st with accepted := st.accepted + 1 }
      else st := { st with rejected := st.rejected + 1 }
      if !agrees m actual then
        st := { st with mismatches := st.mismatches + 1 }
        IO.println s!"MISMATCH {c.seed}: {role} code {sc.code} args {sc.args.length} bytes: model {m}, binaries {actual}"
  -- The converse: every group of a deployed script the model expects was run by the verifier.
  for (role, sc) in [("L", logicScript), ("T", logicScript), ("L", orderScript), ("T", orderScript),
      ("L", ownedScript), ("T", ownedScript), ("T", xudtScript)] do
    if modelRuns role sc ctx && !c.groups.any (fun g => g.1 == role && g.2.1 == sc) then
      st := { st with grouping := st.grouping + 1 }
      IO.println s!"GROUPING {c.seed}: the model expects group {role} code {sc.code}, the binaries ran none"
  pure st

def main (args : List String) : IO UInt32 := do
  let path := args.head!
  let lines ← IO.FS.lines path
  let mut st : Stats := {}
  let mut cur : Case := {}
  for line in lines do
    match line.splitOn " " with
    | ["T", seed, xargs] =>
      if parseBytes xargs != xudtScript.args then
        IO.println s!"XUDT ARGS {seed}: the suite uses other iCKB xUDT args than the model"
        st := { st with grouping := st.grouping + 1 }
      cur := { seed := seed }
    | ["I", h, idx, hid, ar, cap, lock, ty, data] =>
      let e : Entry := ⟨⟨parseBytes h, idx.toNat!⟩, ⟨cap.toNat!, parseScript lock, parseType ty, parseBytes data⟩,
        ⟨hid.toNat!, ar.toNat!⟩⟩
      cur := { cur with ins := e :: cur.ins }
    | ["O", cap, lock, ty, data] =>
      cur := { cur with outs := ⟨cap.toNat!, parseScript lock, parseType ty, parseBytes data⟩ :: cur.outs }
    | ["D", hid] => cur := { cur with deps := hid.toNat! :: cur.deps }
    | ["G", role, sc, code] => cur := { cur with groups := (role, parseScript sc, code) :: cur.groups }
    | ["E"] => st ← checkCase cur st
    | _ => pure ()
  IO.println s!"transactions {st.cases}, script groups compared {st.compared} (the binaries accepted {st.accepted}, rejected {st.rejected}), groups of other scripts {st.open_}, disagreements on which groups run {st.grouping}, on exit codes {st.mismatches}"
  pure (if st.mismatches == 0 && st.grouping == 0 then 0 else 1)
