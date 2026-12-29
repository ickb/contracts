import Ickb.Lineage
/-
Liveness: from any reachable state the holder of an owner cell, of a master, or
of a receipt has a transaction that is a step of the chain. What stays open is what the model
leaves open: the holder's own lock, the DAO, and a UDT type outside the modelled scripts.
The model has no capacity rule, no fee and no `since`: see `Funded.lean` for the holder's
own cells in the transaction.
-/
namespace Ickb

set_option linter.unusedSimpArgs false
set_option linter.unusedVariables false

theorem mkOuts_single (h : Bytes) (hdr : Header) (c : Cell) :
    mkOuts h hdr [c] = [⟨⟨h, 0⟩, c, hdr⟩] := rfl

theorem runs_two_one {sc : Script} {h : Bytes} {a b : Entry} {c : Cell} {deps : List Nat} :
    runs sc ⟨h, [a, b], [c], deps⟩ ↔
      a.cell.lock = sc ∨ b.cell.lock = sc ∨ a.cell.type = some sc ∨ b.cell.type = some sc
        ∨ c.type = some sc := by
  simp [runs, lockRuns, typeRuns]
  constructor
  · rintro ((h | h) | (h | h) | h) <;> simp [h]
  · rintro (h | h | h | h | h) <;> simp [h]

/-- Two distinct live cells can be the inputs of a transaction. -/
theorem perm_two {l : List Entry} {a b : Entry} (ha : a ∈ l) (hb : b ∈ l) (hab : a ≠ b) :
    ∃ rest, l.Perm ([a, b] ++ rest) := by
  have h1 := List.perm_cons_erase ha
  have hb' : b ∈ l.erase a := (List.mem_erase_of_ne (Ne.symm hab)).mpr hb
  have h2 := List.perm_cons_erase hb'
  exact ⟨(l.erase a).erase b, h1.trans (List.Perm.cons a h2)⟩

theorem owned_isIckb : isIckbCode ownedScript := by simp [isIckbCode, ownedScript, HT_DATA1]
theorem order_isIckb : isIckbCode orderScript := by simp [isIckbCode, orderScript, HT_DATA1]
theorem logic_isIckb : isIckbCode logicScript := by simp [isIckbCode, logicScript, HT_DATA1]
theorem xudt_not_ickb : ¬ isIckbCode xudtScript := by
  simp [isIckbCode, xudtScript, CODE_XUDT, CODE_LOGIC, CODE_ORDER, CODE_OWNED]

/-- The claim: the owned cell and its owner cell in, one cell of the holder's choice out. -/
def claimTx (hash : Bytes) (e o : Entry) (out : Cell) (deps : List Nat) : Tx :=
  ⟨hash, [e, o], [out], deps⟩

theorem owned_accepts_claim {hash : Bytes} {e o : Entry} {out : Cell} {deps : List Nat}
    {cur : Header} (hl : e.cell.lock = ownedScript) (hty : e.cell.type = some daoScript)
    (hd : isWithdrawalRequestData e.cell.data = true) (ht : o.cell.type = some ownedScript)
    (hol : o.cell.lock ≠ ownedScript) (hlen : 4 ≤ o.cell.data.length)
    (hk : ownerKey .input o = mpOf .input e) (hout : ¬ isIckbCode out.lock)
    (houtT : out.type ≠ some ownedScript) :
    Owned.main ownedScript ((claimTx hash e o out deps).ctx cur) = .ok () := by
  have hne : daoScript ≠ ownedScript := dao_ne_owned
  have hlock : out.lock ≠ ownedScript := fun h => hout (h ▸ owned_isIckb)
  have hargs : ¬ (out.lock.code = ownedScript.code ∧ out.lock.hashType = ownedScript.hashType) := by
    intro h
    exact hout ⟨h.2, Or.inr (Or.inr h.1)⟩
  have hlen' : ¬ o.cell.data.length < 4 := by omega
  have hk' : ((mpOf .input o).1, (mpOf .input o).2 + leI32 (o.cell.data.take 4)) = mpOf .input e := hk
  unfold Owned.main
  have h0 : hasEmptyArgs ownedScript ((claimTx hash e o out deps).ctx cur) = true := by
    simp only [hasEmptyArgs, claimTx, Tx.ctx, mkOuts_single]
    by_cases hc : out.lock.code = ownedScript.code
    · have : out.lock.hashType ≠ ownedScript.hashType := fun h => hargs ⟨hc, h⟩
      simp [ownedScript, hc, this] at *
      simp [*]
    · simp [ownedScript] at *
      simp [*]
  simp only [h0, Bool.not_true, Bool.false_eq_true, ite_false]
  have h1 : Owned.checkSource ownedScript .input [e, o] = .ok () := by
    simp [Owned.checkSource, Owned.step, hl, hty, hne, hd, ht, hol, Owned.ownedMetapoint, hlen',
      hk', Owned.Acc.empty, bind, Except.bind, pure, Except.pure]
  have h2 : Owned.checkSource ownedScript .output [⟨⟨hash, 0⟩, out, cur⟩] = .ok () := by
    simp [Owned.checkSource, Owned.step, hlock, houtT, Owned.Acc.empty, bind, Except.bind, pure,
      Except.pure]
  simp [claimTx, Tx.ctx, mkOuts_single, h1, h2, bind, Except.bind, pure, Except.pure]

/-- **Liveness, owner cell.** From any reachable state, the holder of a live owner cell has
a claim transaction: it spends the owner cell and its owned withdrawal request, and it is a
step of the chain as soon as the two scripts the model leaves open accept it:
the holder's own lock on the owner cell, and the DAO (maturity, header and amount rules of
its second withdrawal phase). No transaction of anyone else changes this: see
`pair_persists`. -/
theorem owner_claim_steps {ext : Ext} {s : State} (h : Reachable ext s) {o : Entry}
    (ho : o ∈ s.live) (ht : o.cell.type = some ownedScript) (hlock : ¬ isIckbCode o.cell.lock)
    (out : Cell) (hout : ¬ isIckbCode out.lock) (houtT : out.type = none)
    (hcap : out.occupied ≤ out.capacity ∧ out.capacity < U64)
    (hash : Bytes) (hfresh : hash ∉ s.hist.map (·.tx.hash))
    (deps : List Nat) (hdeps : ∀ n ∈ deps, n < s.cur.number) :
    ∃ e, Pair s.hist o e ∧ e ∈ s.live
      ∧ (ext .lock o.cell.lock (claimTx hash e o out deps) →
          ext .type daoScript (claimTx hash e o out deps) →
          ∃ rest, Step ext s (s.apply (claimTx hash e o out deps) rest)) := by
  obtain ⟨e, p, el, ety, ed, ol, olen, _⟩ := owner_has_pair h ho ht
  have hl : e.cell.lock = ownedScript := by
    obtain ⟨_, _, _, _, _, hl, _⟩ := p
    exact hl
  have hk : ownerKey .input o = mpOf .input e := by
    obtain ⟨_, _, _, _, _, _, hk⟩ := p
    exact hk
  have hmain := owned_accepts_claim (hash := hash) (deps := deps) (cur := s.cur) hl ety ed ht ol
    olen hk hout (by rw [houtT]; simp)
  refine ⟨e, p, el, ?_⟩
  intro xl xd
  have hne : e ≠ o := fun heq => ol (heq ▸ hl)
  have hrun : ∀ sc, runs sc (claimTx hash e o out deps) →
      sc = ownedScript ∨ sc = o.cell.lock ∨ sc = daoScript := by
    intro sc hr
    rcases runs_two_one.mp hr with a | a | a | a | a
    · exact Or.inl (by rw [← a, hl])
    · exact Or.inr (Or.inl a.symm)
    · rw [ety] at a; simp at a; exact Or.inr (Or.inr a.symm)
    · rw [ht] at a; simp at a; exact Or.inl a.symm
    · rw [houtT] at a; simp at a
  have v : Valid ext s (claimTx hash e o out deps) := by
    refine ⟨hfresh, hdeps, by simp [claimTx], ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
    · intro c hc; simp [claimTx] at hc; subst hc; exact hcap
    · intro sc hcode hht hr
      rcases hrun sc hr with a | a | a
      · subst a; simp [ownedScript, CODE_OWNED, CODE_LOGIC] at hcode
      · subst a; exact absurd ⟨hht, Or.inl hcode⟩ hlock
      · subst a; simp [daoScript, CODE_DAO, CODE_LOGIC] at hcode
    · intro sc hcode hht hr
      rcases hrun sc hr with a | a | a
      · subst a; simp [ownedScript, CODE_OWNED, CODE_ORDER] at hcode
      · subst a; exact absurd ⟨hht, Or.inr (Or.inl hcode)⟩ hlock
      · subst a; simp [daoScript, CODE_DAO, CODE_ORDER] at hcode
    · intro sc hcode hht hr
      rcases hrun sc hr with a | a | a
      · subst a; exact hmain
      · subst a; exact absurd ⟨hht, Or.inr (Or.inr hcode)⟩ hlock
      · subst a; simp [daoScript, CODE_DAO, CODE_OWNED] at hcode
    · intro hx
      rcases hx with ⟨x, hx, hxt⟩ | ⟨c, hc, hct⟩
      · simp [claimTx] at hx
        rcases hx with rfl | rfl
        · rw [ety] at hxt; simp at hxt; exact absurd hxt dao_ne_xudt
        · rw [ht] at hxt; simp [ownedScript, xudtScript, CODE_OWNED, CODE_XUDT] at hxt
      · simp [claimTx] at hc; subst hc; rw [houtT] at hct; simp at hct
    · intro x hx hnm
      simp [claimTx] at hx
      rcases hx with rfl | rfl
      · exact absurd (Or.inl (hl ▸ owned_isIckb)) hnm
      · exact xl
    · intro sc hr hnm
      rcases hr with ⟨x, hx, hxt⟩ | ⟨c, hc, hct⟩
      · simp [claimTx] at hx
        rcases hx with rfl | rfl
        · rw [ety] at hxt; simp at hxt; subst hxt; exact xd
        · rw [ht] at hxt; simp at hxt; subst hxt; exact absurd (Or.inl owned_isIckb) hnm
      · simp [claimTx] at hc; subst hc; rw [houtT] at hct; simp at hct
  obtain ⟨rest, perm⟩ := perm_two el ho hne
  exact ⟨rest, Step.tx s _ rest v perm⟩

open Order in
theorem order_accepts_melt {hash : Bytes} {e m : Entry} {out : Cell} {deps : List Nat}
    {cur : Header} {d : Data} (hl : e.cell.lock = orderScript)
    (hty : e.cell.type ≠ some orderScript)
    (hx : extractOrder (mpOf .input e) e.cell = .ok (mpOf .input m, d))
    (mt : m.cell.type = some orderScript) (ml : m.cell.lock ≠ orderScript)
    (hout : ¬ isIckbCode out.lock) (houtT : out.type ≠ some orderScript) :
    Order.main orderScript ((⟨hash, [e, m], [out], deps⟩ : Tx).ctx cur) = .ok () := by
  have hlock : out.lock ≠ orderScript := fun h => hout (h ▸ order_isIckb)
  have hargs : ¬ (out.lock.code = orderScript.code ∧ out.lock.hashType = orderScript.hashType) := by
    intro h
    exact hout ⟨h.2, Or.inr (Or.inl h.1)⟩
  unfold Order.main
  have h0 : hasEmptyArgs orderScript ((⟨hash, [e, m], [out], deps⟩ : Tx).ctx cur) = true := by
    simp only [hasEmptyArgs, Tx.ctx, mkOuts_single]
    by_cases hc : out.lock.code = orderScript.code
    · have : out.lock.hashType ≠ orderScript.hashType := fun h => hargs ⟨hc, h⟩
      simp [orderScript, hc, this] at *
      simp [*]
    · simp [orderScript] at *
      simp [*]
  simp only [h0, Bool.not_true, Bool.false_eq_true, ite_false]
  simp [Tx.ctx, mkOuts_single, Order.step, hl, hty, hx, mt, ml, hlock, houtT, Acc.get, Acc.set,
    Slot.empty, sortKeys, insertKey, checkSlot, bind, Except.bind, pure, Except.pure]

theorem xudt_accepts_melt {hash : Bytes} {e m : Entry} {out : Cell} {deps : List Nat}
    {cur : Header} (hl : e.cell.lock = orderScript) (hlen : e.cell.data.length = 89)
    (mt : m.cell.type = some orderScript) (ml : ¬ isIckbCode m.cell.lock)
    (ety : e.cell.type = some xudtScript) (houtT : out.type = none) :
    Xudt.ok ((⟨hash, [e, m], [out], deps⟩ : Tx).ctx cur) = true := by
  have h1 : m.cell.lock ≠ logicScript := fun h => ml (h ▸ logic_isIckb)
  have h2 : orderScript ≠ logicScript := by decide
  have h3 : orderScript ≠ xudtScript := by decide
  have h4 := xudt_ne_logic
  have hlt : leNat (e.cell.data.take 16) < U128 := by
    have := leNat_lt (e.cell.data.take 16)
    have hl16 : (e.cell.data.take 16).length = 16 := by simp [hlen]
    rw [hl16] at this
    exact this
  have hlen' : ¬ e.cell.data.length < 16 := by omega
  have h3' : (orderScript == xudtScript) = false := by decide
  simp [Xudt.ok, Xudt.ownerMode, Xudt.group, Xudt.sumGroup, Tx.ctx, mkOuts_single, hl, mt, ety,
    houtT, h1, h2, h3, h3', h4, hlt, hlen', List.filter]

/-- **Liveness, master.** From any reachable state, the holder of a live master of a minted
order has a melt transaction: it spends the master and the genuine order into one untyped
cell, and it is a step of the chain as soon as the scripts the model leaves open accept it:
the holder's own lock on the master and, for a token outside the modelled scripts, its type
script. For an iCKB order this transaction burns the iCKB of the order: the melt that pays it
out is `master_melt_keeps_ickb`. -/
theorem master_melt_steps {ext : Ext} {s : State} (h : Reachable ext s) {m e0 : Entry}
    (hm : MintOf s.hist m e0) (hlive : m ∈ s.live) (hlock : ¬ isIckbCode m.cell.lock)
    (out : Cell) (hout : ¬ isIckbCode out.lock) (houtT : out.type = none)
    (hcap : out.occupied ≤ out.capacity ∧ out.capacity < U64)
    (hash : Bytes) (hfresh : hash ∉ s.hist.map (·.tx.hash))
    (deps : List Nat) (hdeps : ∀ n ∈ deps, n < s.cur.number) :
    ∃ e ∈ s.live, Genuine s.hist m e ∧ Kept e0 e
      ∧ (ext .lock m.cell.lock ⟨hash, [e, m], [out], deps⟩ →
          (e.cell.type = some xudtScript ∨ ∀ u, e.cell.type = some u →
            ¬ Modeled .type u ∧ ext .type u ⟨hash, [e, m], [out], deps⟩) →
          ∃ rest, Step ext s (s.apply ⟨hash, [e, m], [out], deps⟩ rest)) := by
  have inv := h.inv
  obtain ⟨e, el, eg, ek, _⟩ := order_inv h hm hlive
  obtain ⟨elock, d, hxe⟩ := eg.key inv
  have ety := eg.type_ne inv
  obtain ⟨_, _, _, _, mt, ml, _⟩ := hm
  have hmain := order_accepts_melt (hash := hash) (deps := deps) (cur := s.cur) (out := out)
    elock ety hxe mt ml hout (by rw [houtT]; simp)
  refine ⟨e, el, eg, ek, ?_⟩
  intro xl xu
  obtain ⟨hde, _⟩ := extractOrder_ok hxe
  obtain ⟨hlen, htyp, _⟩ := extractData_ok hde
  have hne : e ≠ m := fun heq => ml (heq ▸ elock)
  -- The type of the order: the iCKB xUDT, or a script the model leaves open.
  have hu : ∀ sc, e.cell.type = some sc → sc = xudtScript ∨ ¬ isIckbCode sc := by
    intro sc hsc
    rcases xu with a | a
    · rw [a] at hsc; simp at hsc; exact Or.inl hsc.symm
    · exact Or.inr (fun hi => (a sc hsc).1 (Or.inl hi))
  have hrun : ∀ sc, runs sc (⟨hash, [e, m], [out], deps⟩ : Tx) →
      sc = orderScript ∨ sc = m.cell.lock ∨ e.cell.type = some sc := by
    intro sc hr
    rcases runs_two_one.mp hr with a | a | a | a | a
    · exact Or.inl (by rw [← a, elock])
    · exact Or.inr (Or.inl a.symm)
    · exact Or.inr (Or.inr a)
    · rw [mt] at a; simp at a; exact Or.inl a.symm
    · rw [houtT] at a; simp at a
  have notIckb : ∀ sc, runs sc (⟨hash, [e, m], [out], deps⟩ : Tx) → isIckbCode sc → sc = orderScript := by
    intro sc hr hi
    rcases hrun sc hr with a | a | a
    · exact a
    · subst a; exact absurd hi hlock
    · rcases hu sc a with b | b
      · subst b; exact absurd hi xudt_not_ickb
      · exact absurd hi b
  have v : Valid ext s ⟨hash, [e, m], [out], deps⟩ := by
    refine ⟨hfresh, hdeps, by simp, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
    · intro c hc; simp at hc; subst hc; exact hcap
    · intro sc hcode hht hr
      have := notIckb sc hr ⟨hht, Or.inl hcode⟩
      subst this; simp [orderScript, CODE_ORDER, CODE_LOGIC] at hcode
    · intro sc hcode hht hr
      have := notIckb sc hr ⟨hht, Or.inr (Or.inl hcode)⟩
      subst this; exact hmain
    · intro sc hcode hht hr
      have := notIckb sc hr ⟨hht, Or.inr (Or.inr hcode)⟩
      subst this; simp [orderScript, CODE_ORDER, CODE_OWNED] at hcode
    · intro hx
      have ex : e.cell.type = some xudtScript := by
        rcases hx with ⟨x, hx, hxt⟩ | ⟨c, hc, hct⟩
        · simp at hx
          rcases hx with rfl | rfl
          · exact hxt
          · rw [mt] at hxt; simp [orderScript, xudtScript, CODE_ORDER, CODE_XUDT] at hxt
        · simp at hc; subst hc; rw [houtT] at hct; simp at hct
      exact xudt_accepts_melt elock hlen mt hlock ex houtT
    · intro x hx hnm
      simp at hx
      rcases hx with rfl | rfl
      · exact absurd (Or.inl (elock ▸ order_isIckb)) hnm
      · exact xl
    · intro sc hr hnm
      rcases hr with ⟨x, hx, hxt⟩ | ⟨c, hc, hct⟩
      · simp at hx
        rcases hx with rfl | rfl
        · rcases xu with a | a
          · rw [a] at hxt; simp at hxt; subst hxt; exact absurd (Or.inr ⟨rfl, rfl⟩) hnm
          · exact (a sc hxt).2
        · rw [mt] at hxt; simp at hxt; subst hxt; exact absurd (Or.inl order_isIckb) hnm
      · simp at hc; subst hc; rw [houtT] at hct; simp at hct
  obtain ⟨rest, perm⟩ := perm_two el hlive hne
  exact ⟨rest, Step.tx s _ rest v perm⟩

/-- `n.to_le_bytes()` on `k` bytes. -/
def toLE : Nat → Nat → Bytes
  | 0, _ => []
  | k + 1, n => UInt8.ofNat (n % 256) :: toLE k (n / 256)

theorem toLE_length : ∀ (k n : Nat), (toLE k n).length = k
  | 0, _ => rfl
  | k + 1, n => by simp [toLE, toLE_length k]

theorem leNat_toLE : ∀ (k n : Nat), n < 256 ^ k → leNat (toLE k n) = n
  | 0, n, h => by simp at h; simp [toLE, leNat, h]
  | k + 1, n, h => by
    have h' : n / 256 < 256 ^ k := by
      rw [Nat.pow_succ] at h
      exact Nat.div_lt_of_lt_mul (by rw [Nat.mul_comm]; exact h)
    simp only [toLE, leNat, leNat_toLE k (n / 256) h', UInt8.toNat_ofNat']
    omega

open Logic

/-- An iCKB xUDT cell holding `v`. -/
def udtCell (cap : Nat) (lk : Script) (v : Nat) : Cell := ⟨cap, lk, some xudtScript, toLE 16 v⟩

theorem udtCell_classify {cap : Nat} {lk : Script} {v : Nat} (hlk : ¬ isIckbCode lk)
    (hx : lk ≠ xudtScript) : classify logicScript (udtCell cap lk v) = .ok .udt := by
  have h1 : lk ≠ logicScript := fun h => hlk (h ▸ logic_isIckb)
  have h2 : isDepositData (toLE 16 v) = false := by
    simp only [isDepositData, beq_eq_false_iff_ne, ne_eq]
    intro h
    have := congrArg List.length h
    simp [toLE_length, ZERO8] at this
  have h3 := dao_ne_xudt
  have h4 := xudt_ne_logic
  unfold classify scriptType udtCell
  by_cases hd : lk = daoScript <;> simp [hd, h1, h2, h3, h4, hx, Ne.symm h3]

theorem udtCell_amount {cap : Nat} {lk : Script} {v : Nat} (hv : v < U64) :
    extractUdt (udtCell cap lk v).data = .ok v := by
  have hlen : (toLE 16 v).length = 16 := toLE_length 16 v
  have ht : (toLE 16 v).take 16 = toLE 16 v := List.take_of_length_le (by omega)
  have : v < 256 ^ 16 := Nat.lt_trans hv (by decide)
  simp [extractUdt, udtCell, hlen, ht, leNat_toLE 16 v this]

theorem redeem_out_fold {cap : Nat} {lk : Script} {v : Nat} (hlk : ¬ isIckbCode lk)
    (hx : lk ≠ xudtScript) (hv : v < U64) : ∀ (l : List Entry) (acc : OutAcc),
    (∀ e ∈ l, e.cell = udtCell cap lk v) → acc.udt + l.length * v < U128 →
    l.foldlM (outStep logicScript) acc = .ok { acc with udt := acc.udt + l.length * v }
  | [], acc, _, _ => by simp [pure, Except.pure]
  | e :: l, acc, hc, hb => by
    have he : e.cell = udtCell cap lk v := hc e List.mem_cons_self
    have hlt : acc.udt + v < U128 := by
      simp only [List.length_cons, Nat.succ_mul] at hb; omega
    have hnot : ¬ v ≥ U64 := by omega
    have hstep : outStep logicScript acc e = .ok { acc with udt := acc.udt + v } := by
      simp [outStep, he, udtCell_classify hlk hx, udtCell_amount hv, hnot, add128, hlt, bind,
        Except.bind, pure, Except.pure]
    rw [List.foldlM_cons, hstep]
    simp only [bind, Except.bind]
    rw [redeem_out_fold hlk hx hv l _ (fun x hx' => hc x (List.mem_cons_of_mem _ hx'))]
    · simp only [List.length_cons, Nat.succ_mul]
      congr 2
      omega
    · simp only [List.length_cons, Nat.succ_mul] at hb
      simp only
      omega

theorem toIckb_le {a ar : Nat} (har : GENESIS_AR ≤ ar) : toIckb a ar ≤ a := by
  unfold toIckb
  have : a * GENESIS_AR / ar ≤ a :=
    Nat.div_le_of_le_mul (by rw [Nat.mul_comm ar a]; exact Nat.mul_le_mul_left a har)
  simp only
  split <;> omega

/-- The redemption: the receipt in, `q` iCKB cells of one deposit's value each out. -/
def redeemTx (hash : Bytes) (r : Entry) (q : Nat) (c : Cell) : Tx :=
  ⟨hash, [r], List.replicate q c, [r.hdr.number]⟩

theorem mkOuts_replicate_cell {h : Bytes} {hdr : Header} {q : Nat} {c : Cell} :
    ∀ e ∈ mkOuts h hdr (List.replicate q c), e.cell = c := by
  intro e he
  have := mkOuts_cell he
  exact (List.mem_replicate.mp this).2

theorem mkOuts_length (h : Bytes) (hdr : Header) (outs : List Cell) :
    (mkOuts h hdr outs).length = outs.length := by simp [mkOuts]

theorem add128_of {a b : Nat} (h : a + b < U128) : add128 a b = .ok (a + b) := by
  simp only [add128, h, ite_true]

theorem mul128_of {a b : Nat} (h : a * b < U128) : mul128 a b = .ok (a * b) := by
  simp only [mul128, h, ite_true]

theorem depositToIckb_of {ctx : Ctx} {e : Entry} {amount : Nat} (h1 : e.hdr.number ∈ ctx.deps)
    (h2 : amount * GENESIS_AR < U128) (h3 : e.hdr.ar ≠ 0) :
    depositToIckb ctx e amount = .ok (toIckb amount e.hdr.ar) := by
  simp only [depositToIckb, h1, not_true_eq_false, h2, h3, ite_false]

theorem inStep_receipt {ctx : Ctx} {acc : InAcc} {e : Entry} {q a v m r : Nat}
    (hcls : classify logicScript e.cell = .ok .receipt)
    (h1 : extractReceipt e.cell.data = .ok (q, a)) (h2 : depositToIckb ctx e a = .ok v)
    (h3 : mul128 q v = .ok m) (h4 : add128 acc.receipts m = .ok r) :
    inStep logicScript ctx acc e = .ok { acc with receipts := r } := by
  unfold inStep
  rw [hcls]
  show (do
    let (q, amount) ← extractReceipt e.cell.data
    let v ← depositToIckb ctx e amount
    let m ← mul128 q v
    let r ← add128 acc.receipts m
    pure { acc with receipts := r }) = _
  rw [h1]
  show (do
    let v ← depositToIckb ctx e a
    let m ← mul128 q v
    let r ← add128 acc.receipts m
    pure { acc with receipts := r }) = _
  rw [h2]
  show (do
    let m ← mul128 q v
    let r ← add128 acc.receipts m
    pure { acc with receipts := r }) = _
  rw [h3]
  show (do
    let r ← add128 acc.receipts m
    pure { acc with receipts := r }) = _
  rw [h4]
  rfl

theorem checkInput_single {ctx : Ctx} {e : Entry} {acc : InAcc} (h : ctx.ins = [e])
    (hs : inStep logicScript ctx ⟨0, 0, 0⟩ e = .ok acc) : checkInput logicScript ctx = .ok acc := by
  unfold checkInput
  rw [h, List.foldlM_cons, hs]
  rfl

theorem main_of {ctx : Ctx} {u : Nat} {acc : InAcc} {l : Nat}
    (h0 : hasEmptyArgs logicScript ctx = true) (ho : checkOutput logicScript ctx = .ok u)
    (hi : checkInput logicScript ctx = .ok acc) (hl : add128 acc.udt acc.receipts = .ok l)
    (hr : add128 u acc.deposits = .ok l) : Logic.main logicScript ctx = .ok () := by
  unfold Logic.main
  rw [h0]
  simp only [Bool.not_true, Bool.false_eq_true, ite_false]
  refine bind_ok.mpr ⟨u, ho, ?_⟩
  refine bind_ok.mpr ⟨acc, hi, ?_⟩
  refine bind_ok.mpr ⟨l, hl, ?_⟩
  refine bind_ok.mpr ⟨l, hr, ?_⟩
  simp [pure, Except.pure]

theorem logic_accepts_redeem {hash : Bytes} {r : Entry} {cap : Nat} {lk : Script} {cur : Header}
    (hcls : classify logicScript r.cell = .ok .receipt) (hlen : 12 ≤ r.cell.data.length)
    (har : GENESIS_AR ≤ r.hdr.ar) (hlk : ¬ isIckbCode lk) (hx : lk ≠ xudtScript) :
    Logic.main logicScript ((redeemTx hash r (leNat (r.cell.data.take 4))
      (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar))).ctx cur) = .ok () := by
  have hq : leNat (r.cell.data.take 4) < 4294967296 := by
    have := leNat_lt (r.cell.data.take 4)
    have h4 : (r.cell.data.take 4).length = 4 := by simp; omega
    rw [h4] at this
    exact this
  have ha : leNat ((r.cell.data.drop 4).take 8) < U64 := by
    have := leNat_lt ((r.cell.data.drop 4).take 8)
    have h8 : ((r.cell.data.drop 4).take 8).length = 8 := by simp; omega
    rw [h8] at this
    exact this
  have hv : toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar < U64 :=
    Nat.lt_of_le_of_lt (toIckb_le har) ha
  have hqv : leNat (r.cell.data.take 4) * toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar < U128 :=
    Nat.lt_trans (Nat.mul_lt_mul'' hq hv) (by decide)
  have hne : ¬ (isIckbCode lk) := hlk
  have hargs : ¬ (lk.code = logicScript.code ∧ lk.hashType = logicScript.hashType) :=
    fun h => hlk ⟨h.2, Or.inl h.1⟩
  have h0 : hasEmptyArgs logicScript ((redeemTx hash r (leNat (r.cell.data.take 4))
      (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar))).ctx cur) = true := by
    have : ∀ e ∈ mkOuts hash cur (List.replicate (leNat (r.cell.data.take 4))
        (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar))),
        ¬ (e.cell.lock.code = logicScript.code ∧ e.cell.lock.hashType = logicScript.hashType) := by
      intro e he
      rw [mkOuts_replicate_cell e he]
      exact hargs
    simp only [hasEmptyArgs, redeemTx, Tx.ctx]
    have hany : (mkOuts hash cur (List.replicate (leNat (r.cell.data.take 4))
        (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar)))).any
        (fun e => e.cell.lock.code == logicScript.code && e.cell.lock.hashType == logicScript.hashType
          && e.cell.lock.args != logicScript.args) = false := by
      rw [List.any_eq_false]
      intro e he hb
      simp only [Bool.and_eq_true, beq_iff_eq] at hb
      exact this e he ⟨hb.1.1, hb.1.2⟩
    simp only [hany]
    rfl
  have hout : checkOutput logicScript ((redeemTx hash r (leNat (r.cell.data.take 4))
      (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar))).ctx cur)
      = .ok (leNat (r.cell.data.take 4) * toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar) := by
    unfold checkOutput
    simp only [redeemTx, Tx.ctx]
    rw [redeem_out_fold hlk hx hv _ _ mkOuts_replicate_cell
      (by simp only [mkOuts_length, List.length_replicate, Nat.zero_add]; exact hqv)]
    simp [mkOuts_length, bind, Except.bind, pure, Except.pure]
  have hin : checkInput logicScript ((redeemTx hash r (leNat (r.cell.data.take 4))
      (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar))).ctx cur)
      = .ok ⟨0, leNat (r.cell.data.take 4) * toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar, 0⟩ := by
    have hl12 : ¬ r.cell.data.length < 12 := by omega
    have ha' : leNat ((r.cell.data.drop 4).take 8) * GENESIS_AR < U128 :=
      Nat.lt_trans (Nat.mul_lt_mul_of_lt_of_le ha (Nat.le_refl _) (by decide)) (by decide)
    have har0 : r.hdr.ar ≠ 0 := by
      have : 0 < GENESIS_AR := by decide
      omega
    have e1 : extractReceipt r.cell.data
        = .ok (leNat (r.cell.data.take 4), leNat ((r.cell.data.drop 4).take 8)) := by
      simp only [extractReceipt, hl12, ite_false]
    have hdep : r.hdr.number ∈ ((redeemTx hash r (leNat (r.cell.data.take 4))
        (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar))).ctx cur).deps :=
      List.mem_singleton.mpr rfl
    have e2 := depositToIckb_of hdep ha' har0
    have e3 := mul128_of hqv
    have e4 : add128 0 (leNat (r.cell.data.take 4) * toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar)
        = .ok (leNat (r.cell.data.take 4) * toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar) := by
      have := add128_of (a := 0) (by rw [Nat.zero_add]; exact hqv)
      rw [Nat.zero_add] at this
      exact this
    exact checkInput_single rfl (inStep_receipt hcls e1 e2 e3 e4)
  have e4 : add128 0 (leNat (r.cell.data.take 4) * toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar)
      = .ok (leNat (r.cell.data.take 4) * toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar) := by
    have := add128_of (a := 0) (by rw [Nat.zero_add]; exact hqv)
    rw [Nat.zero_add] at this
    exact this
  have e5 : add128 (leNat (r.cell.data.take 4) * toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar) 0
      = .ok (leNat (r.cell.data.take 4) * toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar) := by
    have := add128_of (b := 0) (by rw [Nat.add_zero]; exact hqv)
    rw [Nat.add_zero] at this
    exact this
  exact main_of h0 hout hin e4 e5

/-- The redemption of a live receipt whose block is no longer the block being filled (its
header must be a header dep): the receipt in, its full iCKB value out, split in one cell per
deposit so each stays below `u64::MAX`. It is valid as soon as the holder's own lock accepts.
`receipt_redeem_funded` is its step of the chain, with the holder's own cells added. -/
theorem redeem_valid {ext : Ext} {s : State} (h : Reachable ext s) {r : Entry}
    (hr : r ∈ s.live) (ht : r.cell.type = some logicScript) (hlock : ¬ isIckbCode r.cell.lock)
    (hsealed : r.hdr.number < s.cur.number)
    (cap : Nat) (lk : Script) (hlk : ¬ isIckbCode lk) (hx : lk ≠ xudtScript)
    (hcap : (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar)).occupied ≤ cap
      ∧ cap < U64)
    (hash : Bytes) (hfresh : hash ∉ s.hist.map (·.tx.hash))
    (xl : ext .lock r.cell.lock (redeemTx hash r (leNat (r.cell.data.take 4))
      (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar)))) :
    Valid ext s (redeemTx hash r (leNat (r.cell.data.take 4))
      (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar))) := by
  have inv := h.inv
  obtain ⟨c, hc, mc⟩ := inv.prov r hr
  have hruns : runs logicScript c.tx := Or.inr (Or.inr ⟨r.cell, mkOuts_cell mc, ht⟩)
  obtain ⟨s0, v0, hcur⟩ := inv.valid c hc
  have hmain0 := v0.logic logicScript rfl rfl hruns
  obtain ⟨k, hk⟩ := logic_classify hmain0 r (by simpa [Tx.ctx, hcur, Committed.outs] using mc)
  have hcls : classify logicScript r.cell = .ok .receipt := by
    have := (classify_spec hk).2.1.mpr ht
    rw [this] at hk; exact hk
  obtain ⟨_, ok⟩ := committed_receipt_rule inv hc mc ht
  obtain ⟨hlen, _, _⟩ := (ok r mc).2.1 ht
  have har : GENESIS_AR ≤ r.hdr.ar := by
    rw [(mem_mkOuts.mp mc).2.2]; exact (inv.arHist c hc).1
  have hmain := logic_accepts_redeem (hash := hash) (cap := cap) (cur := s.cur) hcls hlen har hlk hx
  have hxu : Xudt.ok ((redeemTx hash r (leNat (r.cell.data.take 4))
      (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar))).ctx s.cur) = true := by
    simp [Xudt.ok, Xudt.ownerMode, redeemTx, Tx.ctx, ht]
  have hq : leNat (r.cell.data.take 4) < 4294967296 := by
    have := leNat_lt (r.cell.data.take 4)
    have h4 : (r.cell.data.take 4).length = 4 := by simp; omega
    rw [h4] at this
    exact this
  have hrun : ∀ sc, runs sc (redeemTx hash r (leNat (r.cell.data.take 4))
      (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar))) →
      sc = r.cell.lock ∨ sc = logicScript ∨ sc = xudtScript := by
    intro sc hrs
    rcases hrs with ⟨x, hx', hxl⟩ | ⟨x, hx', hxt⟩ | ⟨x, hx', hxt⟩
    · simp [redeemTx] at hx'; subst hx'; exact Or.inl hxl.symm
    · simp [redeemTx] at hx'; subst hx'; rw [ht] at hxt; simp at hxt; exact Or.inr (Or.inl hxt.symm)
    · simp only [redeemTx] at hx'
      rw [(List.mem_replicate.mp hx').2] at hxt
      simp [udtCell] at hxt
      exact Or.inr (Or.inr hxt.symm)
  refine ⟨hfresh, ?_, ?_, ?_, ?_, ?_, ?_, fun _ => hxu, ?_, ?_⟩
  · intro n hn; simp [redeemTx] at hn; subst hn; exact hsealed
  · simp [redeemTx]; exact hq
  · intro c' hc'
    simp only [redeemTx] at hc'
    rw [(List.mem_replicate.mp hc').2]
    exact hcap
  · intro sc hcode hht hrs
    rcases hrun sc hrs with a | a | a
    · subst a; exact absurd ⟨hht, Or.inl hcode⟩ hlock
    · subst a; exact hmain
    · subst a; simp [xudtScript, CODE_XUDT, CODE_LOGIC] at hcode
  · intro sc hcode hht hrs
    rcases hrun sc hrs with a | a | a
    · subst a; exact absurd ⟨hht, Or.inr (Or.inl hcode)⟩ hlock
    · subst a; simp [logicScript, CODE_ORDER, CODE_LOGIC] at hcode
    · subst a; simp [xudtScript, CODE_XUDT, CODE_ORDER] at hcode
  · intro sc hcode hht hrs
    rcases hrun sc hrs with a | a | a
    · subst a; exact absurd ⟨hht, Or.inr (Or.inr hcode)⟩ hlock
    · subst a; simp [logicScript, CODE_OWNED, CODE_LOGIC] at hcode
    · subst a; simp [xudtScript, CODE_XUDT, CODE_OWNED] at hcode
  · intro x hx' hnm
    simp [redeemTx] at hx'; subst hx'; exact xl
  · intro sc hrs hnm
    rcases hrs with ⟨x, hx', hxt⟩ | ⟨x, hx', hxt⟩
    · simp [redeemTx] at hx'; subst hx'; rw [ht] at hxt; simp at hxt; subst hxt
      exact absurd (Or.inl logic_isIckb) hnm
    · simp only [redeemTx] at hx'
      rw [(List.mem_replicate.mp hx').2] at hxt
      simp [udtCell] at hxt
      subst hxt
      exact absurd (Or.inr ⟨rfl, rfl⟩) hnm

end Ickb
