import Ickb.Logic
import Ickb.Order
import Ickb.Owned
import Ickb.Xudt
/-
Transactions, the consensus rules used, and chains reachable from an empty one.
-/
namespace Ickb

/-- A transaction with its inputs resolved. `deps` are the header deps, by block number. -/
structure Tx where
  hash : Bytes
  inputs : List Entry
  outputs : List Cell
  deps : List Nat
deriving DecidableEq

/-- A committed transaction and the header of its block. -/
structure Committed where
  tx : Tx
  hdr : Header
deriving DecidableEq

def Committed.outs (c : Committed) : List Entry := mkOuts c.tx.hash c.hdr c.tx.outputs

/-- Chain state: live cells, the header of the block being filled, and every transaction
committed so far (newest first). -/
structure State where
  live : List Entry
  cur : Header
  hist : List Committed

def Tx.ctx (t : Tx) (hdr : Header) : Ctx := ⟨t.inputs, mkOuts t.hash hdr t.outputs, t.deps⟩

/-- Script grouping: input locks run, output locks never do. -/
def lockRuns (sc : Script) (t : Tx) : Prop := ∃ e ∈ t.inputs, e.cell.lock = sc

/-- Script grouping: every type runs, of inputs and of outputs. -/
def typeRuns (sc : Script) (t : Tx) : Prop :=
  (∃ e ∈ t.inputs, e.cell.type = some sc) ∨ (∃ c ∈ t.outputs, c.type = some sc)

def runs (sc : Script) (t : Tx) : Prop := lockRuns sc t ∨ typeRuns sc t

inductive Role | lock | type
deriving DecidableEq

/-- The deployed code of one of the three iCKB scripts, under any args. -/
def isIckbCode (sc : Script) : Prop :=
  sc.hashType = HT_DATA1 ∧ (sc.code = CODE_LOGIC ∨ sc.code = CODE_ORDER ∨ sc.code = CODE_OWNED)

/-- The script groups the model decides. Every other group is `ext`. -/
def Modeled (r : Role) (sc : Script) : Prop := isIckbCode sc ∨ (r = .type ∧ sc = xudtScript)

/-- Every other script: an arbitrary predicate, chosen by whoever builds the cells. -/
abbrev Ext := Role → Script → Tx → Prop

/-- Every other script accepts: the most an adversary can have. -/
def allExt : Ext := fun _ _ _ => True

/-- A transaction the chain accepts in state `s`. -/
structure Valid (ext : Ext) (s : State) (t : Tx) : Prop where
  /-- No two committed transactions share a hash. -/
  fresh : t.hash ∉ s.hist.map (·.tx.hash)
  /-- Header deps are blocks already in the chain, so never the block being filled. -/
  deps : ∀ n ∈ t.deps, n < s.cur.number
  /-- An output index fits `u32`. -/
  nOut : t.outputs.length < 4294967296
  /-- Each output holds its occupied capacity, in a `u64`. -/
  caps : ∀ c ∈ t.outputs, c.occupied ≤ c.capacity ∧ c.capacity < U64
  logic : ∀ sc, sc.code = CODE_LOGIC → sc.hashType = HT_DATA1 → runs sc t →
    Logic.main sc (t.ctx s.cur) = .ok ()
  order : ∀ sc, sc.code = CODE_ORDER → sc.hashType = HT_DATA1 → runs sc t →
    Order.main sc (t.ctx s.cur) = .ok ()
  owned : ∀ sc, sc.code = CODE_OWNED → sc.hashType = HT_DATA1 → runs sc t →
    Owned.main sc (t.ctx s.cur) = .ok ()
  xudt : typeRuns xudtScript t → Xudt.ok (t.ctx s.cur) = true
  extLock : ∀ e ∈ t.inputs, ¬ Modeled .lock e.cell.lock → ext .lock e.cell.lock t
  extType : ∀ sc, typeRuns sc t → ¬ Modeled .type sc → ext .type sc t

/-- The state after `t`, where `rest` are the live cells it leaves. -/
def State.apply (s : State) (t : Tx) (rest : List Entry) : State :=
  ⟨rest ++ mkOuts t.hash s.cur t.outputs, s.cur, ⟨t, s.cur⟩ :: s.hist⟩

inductive Step (ext : Ext) : State → State → Prop
  /-- A new block starts. Its accumulated rate never falls and fits `u64`. -/
  | block (s : State) (ar : Nat) : s.cur.ar ≤ ar → ar < U64 →
      Step ext s ⟨s.live, ⟨s.cur.number + 1, ar⟩, s.hist⟩
  /-- A transaction commits: its inputs are distinct live cells and leave the live set, its
  outputs join it. -/
  | tx (s : State) (t : Tx) (rest : List Entry) : Valid ext s t →
      s.live.Perm (t.inputs ++ rest) → Step ext s (s.apply t rest)

/-- The empty chain: no cells, block 0 at the genesis accumulated rate. -/
def State.init : State := ⟨[], ⟨0, Logic.GENESIS_AR⟩, []⟩

inductive Reachable (ext : Ext) : State → Prop
  | init : Reachable ext State.init
  | step {s s' : State} : Reachable ext s → Step ext s s' → Reachable ext s'

end Ickb
