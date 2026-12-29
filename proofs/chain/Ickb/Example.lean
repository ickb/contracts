import Ickb.Funded
/-
Concrete chains, checked by evaluation in the kernel (`decide`): the model accepts the normal
flows (deposit, redeem, order mint and fill, Owned Owner pair and claim, withdrawal), so the
theorems are not vacuous, and it accepts the three known look-alike creations, which are the
counterexamples to the stronger statements.
-/
namespace Ickb.Example

open Ickb

def okB (r : Res Unit) : Bool :=
  match r with
  | .ok _ => true
  | .error _ => false

theorem okB_iff {r : Res Unit} : okB r = true ↔ r = .ok () := by
  cases r <;> simp [okB]

/-- Every script with a group in `t`. -/
def running (t : Tx) : List Script :=
  t.inputs.map (·.cell.lock) ++ (t.inputs.filterMap (·.cell.type) ++ t.outputs.filterMap (·.type))

/-- `Valid` under `allExt`, in a form the kernel can evaluate. -/
def ValidD (s : State) (t : Tx) : Prop :=
  t.hash ∉ s.hist.map (·.tx.hash)
    ∧ (∀ n ∈ t.deps, n < s.cur.number)
    ∧ t.outputs.length < 4294967296
    ∧ (∀ c ∈ t.outputs, c.occupied ≤ c.capacity ∧ c.capacity < U64)
    ∧ (∀ sc ∈ running t,
        (sc.code = CODE_LOGIC → sc.hashType = HT_DATA1 → okB (Logic.main sc (t.ctx s.cur)) = true)
        ∧ (sc.code = CODE_ORDER → sc.hashType = HT_DATA1 → okB (Order.main sc (t.ctx s.cur)) = true)
        ∧ (sc.code = CODE_OWNED → sc.hashType = HT_DATA1 → okB (Owned.main sc (t.ctx s.cur)) = true))
    ∧ (xudtScript ∈ t.inputs.filterMap (·.cell.type) ++ t.outputs.filterMap (·.type) →
        Xudt.ok (t.ctx s.cur) = true)

instance (s : State) (t : Tx) : Decidable (ValidD s t) := by unfold ValidD; infer_instance

theorem mem_running {sc : Script} {t : Tx} (h : runs sc t) : sc ∈ running t := by
  unfold running
  rcases h with ⟨e, he, hl⟩ | ⟨e, he, ht⟩ | ⟨c, hc, ht⟩
  · exact List.mem_append_left _ (List.mem_map.mpr ⟨e, he, hl⟩)
  · exact List.mem_append_right _ (List.mem_append_left _ (List.mem_filterMap.mpr ⟨e, he, ht⟩))
  · exact List.mem_append_right _ (List.mem_append_right _ (List.mem_filterMap.mpr ⟨c, hc, ht⟩))

theorem ValidD.valid {s : State} {t : Tx} (h : ValidD s t) : Valid allExt s t := by
  obtain ⟨a, b, c, d, e, f⟩ := h
  refine ⟨a, b, c, d, ?_, ?_, ?_, ?_, fun _ _ _ => trivial, fun _ _ _ => trivial⟩
  · intro sc h1 h2 hr; exact okB_iff.mp ((e sc (mem_running hr)).1 h1 h2)
  · intro sc h1 h2 hr; exact okB_iff.mp ((e sc (mem_running hr)).2.1 h1 h2)
  · intro sc h1 h2 hr; exact okB_iff.mp ((e sc (mem_running hr)).2.2 h1 h2)
  · intro hx
    apply f
    rcases hx with ⟨x, hx, ht⟩ | ⟨x, hx, ht⟩
    · exact List.mem_append_left _ (List.mem_filterMap.mpr ⟨x, hx, ht⟩)
    · exact List.mem_append_right _ (List.mem_filterMap.mpr ⟨x, hx, ht⟩)

/-- One more transaction on a reachable chain. -/
theorem extend {s : State} (h : Reachable allExt s) (t : Tx) (rest : List Entry)
    (v : ValidD s t) (p : s.live.Perm (t.inputs ++ rest)) : Reachable allExt (s.apply t rest) :=
  .step h (.tx s t rest v.valid p)

def CKB : Nat := 100000000

/-- An ordinary lock: none of the modelled code. -/
def user : Script := ⟨1000, 1, [1]⟩

def hashOf (n : UInt8) : Bytes := List.replicate 32 n

def le (k n : Nat) : Bytes := toLE k n

/-! ### iCKB: deposit, redeem, and a deposit without a receipt -/

def deposit (unused : Nat) : Cell := ⟨82 * CKB + unused, logicScript, some daoScript, ZERO8⟩
def receipt (q amount : Nat) : Cell := ⟨87 * CKB, user, some logicScript, le 4 q ++ le 8 amount⟩
def udt (amount : Nat) : Cell := ⟨127 * CKB, user, some xudtScript, le 16 amount⟩

/-- Deposit phase 1: one deposit of 1,000 CKB and its receipt. -/
def tx1 : Tx := ⟨hashOf 1, [], [deposit (1000 * CKB), receipt 1 (1000 * CKB)], []⟩
def s1 : State := State.init.apply tx1 []
/-- The next block starts. -/
def s2 : State := ⟨s1.live, ⟨1, Logic.GENESIS_AR⟩, s1.hist⟩
def receiptEntry : Entry := ⟨⟨hashOf 1, 1⟩, receipt 1 (1000 * CKB), ⟨0, Logic.GENESIS_AR⟩⟩
def depositEntry : Entry := ⟨⟨hashOf 1, 0⟩, deposit (1000 * CKB), ⟨0, Logic.GENESIS_AR⟩⟩
/-- Deposit phase 2: the receipt becomes 1,000 iCKB. -/
def tx2 : Tx := ⟨hashOf 2, [receiptEntry], [udt (1000 * CKB)], [0]⟩
def s3 : State := s2.apply tx2 [depositEntry]
/-- A deposit under the iCKB Logic lock with no receipt: iCKB Logic does not run. -/
def tx3 : Tx := ⟨hashOf 3, [], [deposit (5 * CKB)], []⟩
def s4 : State := s3.apply tx3 s3.live

theorem r1 : Reachable allExt s1 := extend .init tx1 [] (by decide) (by decide)
theorem r2 : Reachable allExt s2 := .step r1 (.block s1 Logic.GENESIS_AR (by decide) (by decide))
theorem r3 : Reachable allExt s3 := extend r2 tx2 [depositEntry] (by decide) (by decide)
theorem r4 : Reachable allExt s4 := extend r3 tx3 s3.live (by decide) (by decide)

/-- After redemption the pool is exactly backed: 1,000 iCKB against a deposit worth 1,000. -/
theorem s3_exact : supply s3 = 1000 * CKB ∧ receiptsValue s3 = 0 ∧ depositsValue s3 = 1000 * CKB := by
  decide

/-- The receiptless deposit makes the inequality strict: equality is not an invariant. -/
theorem s4_surplus : supply s4 + receiptsValue s4 < depositsValue s4 := by decide

/-! ### Limit Order: a mint, a cell that only looks like its order, and the stranding (LO-01) -/

/-- Order data: UDT amount, action, master hash or padding, index or distance, a 1:1
CKB to UDT ratio, no UDT to CKB ratio, minimum match 2^0. -/
def orderData (udtAmount action : Nat) (txHash idx : Bytes) : Bytes :=
  le 16 udtAmount ++ le 4 action ++ txHash ++ idx ++ le 8 1 ++ le 8 1 ++ le 8 0 ++ le 8 0 ++ [0]

def hdr1 : Header := ⟨1, Logic.GENESIS_AR⟩
/-- The order as minted: action `Mint`, its master one output further. -/
def mintOrder : Cell := ⟨299 * CKB, orderScript, some xudtScript, orderData 0 0 (hashOf 0) (le 4 1)⟩
def master : Cell := ⟨75 * CKB, user, some orderScript, []⟩
/-- A cell with the order's lock and data naming the same master, as a `Match` continuation. -/
def phantom : Cell := ⟨299 * CKB, orderScript, some xudtScript, orderData 0 1 (hashOf 4) (le 4 1)⟩

def tx4 : Tx := ⟨hashOf 4, [], [mintOrder, master], []⟩
def s5 : State := s4.apply tx4 s4.live
def orderEntry : Entry := ⟨⟨hashOf 4, 0⟩, mintOrder, hdr1⟩
def masterEntry : Entry := ⟨⟨hashOf 4, 1⟩, master, hdr1⟩
/-- Created with no input: Limit Order is only its output lock, so it does not run. -/
def tx5 : Tx := ⟨hashOf 5, [], [phantom], []⟩
def s6 : State := s5.apply tx5 s5.live
def phantomEntry : Entry := ⟨⟨hashOf 5, 0⟩, phantom, hdr1⟩
def rest6 : List Entry := s6.live.filter (fun e => decide (e ≠ phantomEntry ∧ e ≠ masterEntry))
/-- The master's holder melts the look-alike with the real master. Limit Order accepts. -/
def tx6 : Tx := ⟨hashOf 6, [phantomEntry, masterEntry], [⟨100 * CKB, user, none, []⟩], []⟩
def s7 : State := s6.apply tx6 rest6

theorem r5 : Reachable allExt s5 := extend r4 tx4 s4.live (by decide) (by decide)
theorem r6 : Reachable allExt s6 := extend r5 tx5 s5.live (by decide) (by decide)
theorem r7 : Reachable allExt s7 := extend r6 tx6 rest6 (by decide) (by decide)

theorem exists_of_check {own : MetaPoint} {c : Cell} {k : MetaPoint}
    (h : (match Order.extractOrder own c with
      | .ok (k', _) => decide (k' = k)
      | .error _ => false) = true) : ∃ d, Order.extractOrder own c = .ok (k, d) := by
  split at h
  · rename_i k' d hx
    simp at h
    exact ⟨d, by rw [hx, h]⟩
  · cases h

/-- `orderEntry` is the order minted beside `masterEntry`. -/
theorem mint7 : MintOf s7.hist masterEntry orderEntry :=
  ⟨⟨tx4, hdr1⟩, by decide, by decide, by decide, by decide, by decide, by decide,
    exists_of_check (by decide)⟩

/-- **LO-01 on a concrete chain.** The melt consumed the look-alike: the master is spent and
the genuine order is still live. -/
theorem s7_stranded : Genuine s7.hist masterEntry orderEntry ∧ orderEntry ∈ s7.live
    ∧ masterEntry ∉ s7.live ∧ phantomEntry ∉ s7.live :=
  ⟨.mint mint7, by decide, by decide, by decide⟩

/-- From there, whatever anyone does next, a genuine order stays live and its master dead:
the minted value is out of its owner's reach. -/
theorem s7_stranded_next {s' : State} (st : Step allExt s7 s') :
    masterEntry ∉ s'.live ∧ ∃ e' ∈ s'.live, Genuine s'.hist masterEntry e' :=
  stranded_for_good r7 st s7_stranded.1 s7_stranded.2.1 s7_stranded.2.2.1

/-- The statement LO-01 falsifies: "the order cell a master melts descends from its mint". -/
theorem melted_order_not_genuine :
    ∃ s, Reachable allExt s ∧ ∃ c ∈ s.hist, ∃ m e, m ∈ c.tx.inputs ∧ e ∈ c.tx.inputs
      ∧ m.cell.type = some orderScript ∧ e.cell.lock = orderScript
      ∧ (∃ d, Order.extractOrder (mpOf .input e) e.cell = .ok (mpOf .input m, d))
      ∧ ¬ Genuine s.hist m e := by
  refine ⟨s7, r7, ⟨tx6, hdr1⟩, by decide, masterEntry, phantomEntry, by decide, by decide,
    by decide, by decide, exists_of_check (by decide), ?_⟩
  intro hg
  obtain ⟨e, he, _, _, huniq⟩ := order_inv r6 (m := masterEntry) (e0 := orderEntry)
    ⟨⟨tx4, hdr1⟩, by decide, by decide, by decide, by decide, by decide, by decide,
      exists_of_check (by decide)⟩ (by decide)
  have g6 : Genuine s6.hist masterEntry phantomEntry :=
    hg.old r7.inv.hist ⟨⟨tx5, hdr1⟩, by decide, by decide⟩
  have g6' : Genuine s6.hist masterEntry orderEntry :=
    .mint ⟨⟨tx4, hdr1⟩, by decide, by decide, by decide, by decide, by decide, by decide,
      exists_of_check (by decide)⟩
  have h1 := huniq phantomEntry (by decide) g6
  have h2 := huniq orderEntry (by decide) g6'
  exact absurd (h1.trans h2.symm) (by decide)

/-! ### Owned Owner: a cell under its lock, created without it running -/

def lookalike : Cell := ⟨100 * CKB, ownedScript, none, []⟩
def tx7 : Tx := ⟨hashOf 7, [], [lookalike], []⟩
def s8 : State := s7.apply tx7 s7.live
def lookalikeEntry : Entry := ⟨⟨hashOf 7, 0⟩, lookalike, hdr1⟩

theorem r8 : Reachable allExt s8 := extend r7 tx7 s7.live (by decide) (by decide)

/-- The statement the look-alike falsifies: "every live cell locked by Owned Owner has an
owner cell". This one has none, and by `orphan_stuck` it can never be spent. -/
theorem s8_orphan : lookalikeEntry ∈ s8.live ∧ lookalikeEntry.cell.lock = ownedScript
    ∧ Orphan s8.hist lookalikeEntry := by
  refine ⟨by decide, rfl, ?_⟩
  rcases owned_paired_or_orphan r8 (e := lookalikeEntry) (by decide) with ⟨o, ho, p⟩ | h
  · obtain ⟨_, _, _, _, ht, _⟩ := p
    have : ∀ x ∈ s8.live, x.cell.type ≠ some ownedScript := by decide
    exact absurd ht (this o ho)
  · exact h

/-! ### Owned Owner: a real pair and its claim -/

/-- A withdrawal request under the Owned Owner lock. The model leaves the DAO open, so the
request needs no deposit here. -/
def ownedCell : Cell := ⟨200 * CKB, ownedScript, some daoScript, [1, 0, 0, 0, 0, 0, 0, 0]⟩
/-- Its owner cell, one output later: distance -1. -/
def ownerCell : Cell := ⟨100 * CKB, user, some ownedScript, [255, 255, 255, 255]⟩
def tx8 : Tx := ⟨hashOf 8, [], [ownedCell, ownerCell], []⟩
def s9 : State := s8.apply tx8 s8.live
def ownedEntry : Entry := ⟨⟨hashOf 8, 0⟩, ownedCell, hdr1⟩
def ownerEntry : Entry := ⟨⟨hashOf 8, 1⟩, ownerCell, hdr1⟩

theorem r9 : Reachable allExt s9 := extend r8 tx8 s8.live (by decide) (by decide)

theorem pair9 : Pair s9.hist ownerEntry ownedEntry :=
  ⟨⟨tx8, hdr1⟩, by decide, by decide, by decide, rfl, rfl, by decide⟩

theorem pair9_live : ownerEntry ∈ s9.live ∧ ownedEntry ∈ s9.live := by decide

/-- The claim: both cells in, one plain cell out. -/
def tx9 : Tx := claimTx (hashOf 9) ownedEntry ownerEntry ⟨250 * CKB, user, none, []⟩ []
def rest9 : List Entry := s9.live.filter (fun e => decide (e ≠ ownedEntry ∧ e ≠ ownerEntry))
def s10 : State := s9.apply tx9 rest9

theorem r10 : Reachable allExt s10 := extend r9 tx9 rest9 (by decide) (by decide)

theorem pair10_spent : ownerEntry ∉ s10.live ∧ ownedEntry ∉ s10.live := by decide

def udtEntry : Entry := ⟨⟨hashOf 2, 0⟩, udt (1000 * CKB), hdr1⟩

/-! ### A fill: 10 CKB out of the genuine order, 10 iCKB into it -/

def filled : Cell := ⟨289 * CKB, orderScript, some xudtScript, orderData (10 * CKB) 1 (hashOf 4) (le 4 1)⟩
def txA : Tx := ⟨hashOf 10, [orderEntry, udtEntry], [filled, udt (990 * CKB)], []⟩
def restA : List Entry := s10.live.filter (fun e => decide (e ≠ orderEntry ∧ e ≠ udtEntry))
def sA : State := s10.apply txA restA
def filledEntry : Entry := ⟨⟨hashOf 10, 0⟩, filled, hdr1⟩

theorem rA : Reachable allExt sA := extend r10 txA restA (by decide) (by decide)

/-- The continuation is genuine by the `fill` rule, and it is the live one. -/
theorem fillA : Genuine sA.hist masterEntry filledEntry ∧ filledEntry ∈ sA.live
    ∧ orderEntry ∉ sA.live :=
  ⟨.fill (c := ⟨txA, hdr1⟩) (e := orderEntry)
      (.mint ⟨⟨tx4, hdr1⟩, by decide, by decide, by decide, by decide, by decide, by decide,
        exists_of_check (by decide)⟩)
      (by decide) (by decide) (by decide) (by decide) rfl (exists_of_check (by decide)),
    by decide, by decide⟩

/-! ### A withdrawal: the 1,000 CKB deposit out of the pool for 1,000 iCKB -/

def request : Cell := ⟨1082 * CKB, ownedScript, some daoScript, [1, 0, 0, 0, 0, 0, 0, 0]⟩
def txB : Tx := ⟨hashOf 11, [depositEntry, udtEntry], [request, ownerCell], [0]⟩
def restB : List Entry := s10.live.filter (fun e => decide (e ≠ depositEntry ∧ e ≠ udtEntry))
def sB : State := s10.apply txB restB

theorem rB : Reachable allExt sB := extend r10 txB restB (by decide) (by decide)

/-- Before: 1,000 iCKB against deposits worth 1,005. After: none against the 5 of the
receiptless deposit. The surplus is unchanged, as `step_pool_exact` says. -/
theorem withdrawB : supply s10 = 1000 * CKB ∧ depositsValue s10 = 1005 * CKB
    ∧ supply sB = 0 ∧ receiptsValue sB = 0 ∧ depositsValue sB = 5 * CKB := by decide

/-- The same withdrawal without burning the iCKB is refused: iCKB Logic answers 11. -/
theorem withdraw_without_burn_refused :
    (match Logic.main logicScript
        ((⟨hashOf 11, [depositEntry], [request, ownerCell], [0]⟩ : Tx).ctx s10.cur) with
      | .ok _ => (0 : Int)
      | .error code => code) = Logic.AMOUNT_MISMATCH := by decide

/-! ### What the model leaves out of a redemption: capacity -/

/-- The redemption of this chain creates 127 CKB of cells from an 87 CKB receipt: the model
has no capacity rule, and the real chain refuses this transaction as it stands. -/
theorem redeem_unfunded :
    sumBy (fun e : Entry => e.cell.capacity) tx2.inputs < sumBy (fun c : Cell => c.capacity) tx2.outputs := by
  decide

/-- An iCKB cell under a lock with empty args occupies 126 CKB, more than the 86 CKB a receipt
with such a lock occupies: no smallest receipt pays for its own redemption. -/
theorem udt_cell_needs_126 (cap : Nat) (lk : Script) (v : Nat)
    (h : (udtCell cap lk v).occupied ≤ cap) : 126 * CKB ≤ cap := by
  have : (toLE 16 v).length = 16 := toLE_length 16 v
  simp [Cell.occupied, udtCell, Script.size, xudtScript, LOGIC_HASH, XUDT_ARGS_FLAGS, this] at h
  simp [CKB]
  omega

end Ickb.Example
