import Ickb.Step
/-
What an accepted run of iCKB Logic says about the cells of its transaction.
-/
namespace Ickb

set_option linter.unusedSimpArgs false

theorem bind_ok {ε α β : Type} {x : Except ε α} {f : α → Except ε β} {b : β} :
    (x >>= f) = .ok b ↔ ∃ a, x = .ok a ∧ f a = .ok b := by
  cases x <;> simp [bind, Except.bind]

open Logic

/-- A pool deposit: locked by iCKB Logic, typed by the DAO, with deposit data. -/
def isDeposit (c : Cell) : Prop := c.lock = logicScript ∧ c.type = some daoScript ∧ c.data = ZERO8

instance (c : Cell) : Decidable (isDeposit c) := by unfold isDeposit; infer_instance

/-- iCKB held by a cell: the 16-byte prefix of a cell typed by the iCKB xUDT. -/
def udtOf (e : Entry) : Nat :=
  if e.cell.type = some xudtScript ∧ 16 ≤ e.cell.data.length then leNat (e.cell.data.take 16) else 0

/-- iCKB value of a pool deposit: its unused capacity at the rate of its block. -/
def depOf (e : Entry) : Nat :=
  if isDeposit e.cell then toIckb (e.cell.capacity - e.cell.occupied) e.hdr.ar else 0

/-- iCKB value of a receipt: quantity times one deposit of its amount, at the rate of its block. -/
def recOf (e : Entry) : Nat :=
  if e.cell.type = some logicScript ∧ 12 ≤ e.cell.data.length then
    leNat (e.cell.data.take 4) * toIckb (leNat ((e.cell.data.drop 4).take 8)) e.hdr.ar
  else 0

theorem dao_ne_logic : daoScript ≠ logicScript := by decide
theorem dao_ne_xudt : daoScript ≠ xudtScript := by decide
theorem xudt_ne_logic : xudtScript ≠ logicScript := by decide

theorem isDepositData_iff (d : Bytes) : isDepositData d = true ↔ d = ZERO8 := by
  simp [isDepositData]

/-- What each class of `classify` means for the cell. -/
theorem classify_spec {c : Cell} {k : CellType} (h : classify logicScript c = .ok k) :
    (k = .deposit ↔ isDeposit c) ∧ (k = .receipt ↔ c.type = some logicScript)
      ∧ (k = .udt ↔ c.type = some xudtScript) := by
  obtain ⟨cap, lock, ty, data⟩ := c
  have h1 := dao_ne_logic; have h2 := dao_ne_xudt; have h3 := xudt_ne_logic
  simp only [classify, scriptType] at h
  simp only [isDeposit]
  cases ty with
  | none =>
    by_cases a : lock = daoScript <;> by_cases b : lock = xudtScript <;> by_cases c : lock = logicScript
      <;> by_cases d : isDepositData data = true <;> simp_all <;> (subst h; simp)
  | some ty =>
    by_cases a : lock = daoScript <;> by_cases b : lock = xudtScript <;> by_cases c : lock = logicScript
      <;> by_cases d : isDepositData data = true
      <;> by_cases a' : ty = daoScript <;> by_cases b' : ty = xudtScript <;> by_cases c' : ty = logicScript
      <;> simp_all [isDepositData_iff] <;> (try subst h) <;> simp_all

theorem unusedCapacity_ok {c : Cell} {a : Nat} (h : unusedCapacity c = .ok a) :
    a = c.capacity - c.occupied ∧ c.occupied ≤ c.capacity := by
  unfold unusedCapacity at h
  split at h
  · simp at h
  · simp at h; omega

theorem depositToIckb_ok {ctx : Ctx} {e : Entry} {amount v : Nat}
    (h : depositToIckb ctx e amount = .ok v) :
    v = toIckb amount e.hdr.ar ∧ e.hdr.number ∈ ctx.deps ∧ e.hdr.ar ≠ 0 := by
  unfold depositToIckb at h
  split at h
  · simp at h
  · split at h
    · simp at h
    · split at h
      · simp at h
      · simp at h; simp_all

theorem extractReceipt_ok {d : Bytes} {q a : Nat} (h : extractReceipt d = .ok (q, a)) :
    12 ≤ d.length ∧ q = leNat (d.take 4) ∧ a = leNat ((d.drop 4).take 8) := by
  unfold extractReceipt at h
  split at h
  · simp at h
  · simp at h; omega

theorem extractUdt_ok {d : Bytes} {a : Nat} (h : extractUdt d = .ok a) :
    16 ≤ d.length ∧ a = leNat (d.take 16) := by
  unfold extractUdt at h
  split at h
  · simp at h
  · simp at h; omega

theorem inStep_ok {ctx : Ctx} {acc acc' : InAcc} {e : Entry}
    (h : inStep logicScript ctx acc e = .ok acc') :
    acc'.udt = acc.udt + udtOf e ∧ acc'.receipts = acc.receipts + recOf e
      ∧ acc'.deposits = acc.deposits + depOf e := by
  unfold inStep at h
  rw [bind_ok] at h
  obtain ⟨k, hk, h⟩ := h
  obtain ⟨sd, sr, su⟩ := classify_spec hk
  have h1 := dao_ne_logic; have h2 := dao_ne_xudt; have h3 := xudt_ne_logic
  cases k with
  | deposit =>
    have hd : isDeposit e.cell := sd.mp rfl
    simp only [bind_ok] at h
    obtain ⟨a, ha, v, hv, d, hd', h⟩ := h
    obtain ⟨ha, _⟩ := unusedCapacity_ok ha
    obtain ⟨hv, _, _⟩ := depositToIckb_ok hv
    have := add128_ok hd'
    simp [pure, Except.pure] at h
    subst h
    have ht : e.cell.type = some daoScript := hd.2.1
    simp [udtOf, recOf, depOf, hd, ht, h1, h2, ha, hv, this]
  | receipt =>
    have ht : e.cell.type = some logicScript := sr.mp rfl
    simp only [bind_ok] at h
    obtain ⟨⟨q, a⟩, hqa, h⟩ := h
    simp only at h
    obtain ⟨v, hv, m, hm, r, hr, h⟩ := h
    obtain ⟨hl, hq, ha⟩ := extractReceipt_ok hqa
    obtain ⟨hv, _, _⟩ := depositToIckb_ok hv
    have := mul128_ok hm
    have := add128_ok hr
    simp [pure, Except.pure] at h
    subst h
    have nd : ¬ isDeposit e.cell := fun hd => by
      have := hd.2.1; rw [ht] at this; simp at this; exact h1 this.symm
    simp_all [udtOf, recOf, depOf, Ne.symm h3]
  | udt =>
    have ht : e.cell.type = some xudtScript := su.mp rfl
    simp only [bind_ok] at h
    obtain ⟨a, ha, u, hu, h⟩ := h
    obtain ⟨hl, ha⟩ := extractUdt_ok ha
    have := add128_ok hu
    simp [pure, Except.pure] at h
    subst h
    have nd : ¬ isDeposit e.cell := fun hd => by
      have := hd.2.1; rw [ht] at this; simp at this; exact h2 this.symm
    simp_all [udtOf, recOf, depOf]
  | unknown =>
    simp [pure, Except.pure] at h
    subst h
    have nd : ¬ isDeposit e.cell := fun hd => by simpa using sd.mpr hd
    have nr : e.cell.type ≠ some logicScript := fun hd => by simpa using sr.mpr hd
    have nu : e.cell.type ≠ some xudtScript := fun hd => by simpa using su.mpr hd
    simp [udtOf, recOf, depOf, nd, nr, nu]

theorem checkInput_fold {ctx : Ctx} : ∀ (l : List Entry) (acc acc' : InAcc),
    l.foldlM (inStep logicScript ctx) acc = .ok acc' →
    acc'.udt = acc.udt + sumBy udtOf l ∧ acc'.receipts = acc.receipts + sumBy recOf l
      ∧ acc'.deposits = acc.deposits + sumBy depOf l
  | [], acc, acc', h => by simp [pure, Except.pure] at h; subst h; simp
  | e :: l, acc, acc', h => by
    rw [List.foldlM_cons, bind_ok] at h
    obtain ⟨a1, h1, h⟩ := h
    obtain ⟨u, r, d⟩ := inStep_ok h1
    obtain ⟨u', r', d'⟩ := checkInput_fold l a1 acc' h
    simp only [sumBy_cons]; omega

theorem checkInput_ok {ctx : Ctx} {acc : InAcc} (h : checkInput logicScript ctx = .ok acc) :
    acc.udt = sumBy udtOf ctx.ins ∧ acc.receipts = sumBy recOf ctx.ins
      ∧ acc.deposits = sumBy depOf ctx.ins := by
  have := checkInput_fold ctx.ins ⟨0, 0, 0⟩ acc h
  simpa using this

/-- Deposits among `l` whose unused capacity is `k`. -/
def cntDep (k : Nat) (l : List Entry) : Nat :=
  sumBy (fun e => if isDeposit e.cell ∧ e.cell.capacity - e.cell.occupied = k then 1 else 0) l

/-- Deposits of amount `k` that the receipts among `l` count. -/
def cntRec (k : Nat) (l : List Entry) : Nat :=
  sumBy (fun e => if e.cell.type = some logicScript ∧ 12 ≤ e.cell.data.length
    ∧ leNat ((e.cell.data.drop 4).take 8) = k then leNat (e.cell.data.take 4) else 0) l

/-- Per-cell conditions `check_output` enforces. -/
def OutCellOk (e : Entry) : Prop :=
  (isDeposit e.cell → e.cell.occupied ≤ e.cell.capacity
      ∧ MIN_DEPOSIT ≤ e.cell.capacity - e.cell.occupied
      ∧ e.cell.capacity - e.cell.occupied ≤ MAX_DEPOSIT)
    ∧ (e.cell.type = some logicScript → 12 ≤ e.cell.data.length ∧ leNat (e.cell.data.take 4) ≠ 0
        ∧ e.cell.lock ≠ logicScript)
    ∧ (e.cell.type = some xudtScript → 16 ≤ e.cell.data.length ∧ leNat (e.cell.data.take 16) < U64)

theorem classify_receipt_lock {c : Cell} (h : classify logicScript c = .ok .receipt) :
    c.lock ≠ logicScript := by
  obtain ⟨cap, lock, ty, data⟩ := c
  have h1 := dao_ne_logic; have h2 := dao_ne_xudt; have h3 := xudt_ne_logic
  simp only [classify, scriptType] at h
  intro hl
  simp only at hl
  subst hl
  cases ty with
  | none => simp_all [Ne.symm h1, Ne.symm h3]
  | some ty =>
    by_cases d : isDepositData data = true
      <;> by_cases a' : ty = daoScript <;> by_cases b' : ty = xudtScript <;> by_cases c' : ty = logicScript
      <;> simp_all [Ne.symm h1, Ne.symm h3]

theorem outStep_ok {acc acc' : OutAcc} {e : Entry} (h : outStep logicScript acc e = .ok acc') :
    (∀ k, acc'.deposited k = acc.deposited k + cntDep k [e])
      ∧ (∀ k, acc'.receipted k = acc.receipted k + cntRec k [e])
      ∧ acc'.udt = acc.udt + udtOf e
      ∧ (∀ k, k ∈ acc.keys → k ∈ acc'.keys)
      ∧ (∀ k, cntDep k [e] ≠ 0 ∨ cntRec k [e] ≠ 0 → k ∈ acc'.keys)
      ∧ OutCellOk e := by
  unfold outStep at h
  rw [bind_ok] at h
  obtain ⟨k, hk, h⟩ := h
  obtain ⟨sd, sr, su⟩ := classify_spec hk
  have h1 := dao_ne_logic; have h2 := dao_ne_xudt; have h3 := xudt_ne_logic
  cases k with
  | deposit =>
    have hd : isDeposit e.cell := sd.mp rfl
    have ht : e.cell.type = some daoScript := hd.2.1
    simp only [bind_ok] at h
    obtain ⟨a, ha, h⟩ := h
    obtain ⟨ha, hcap⟩ := unusedCapacity_ok ha
    split at h
    · simp [throw, throwThe, MonadExceptOf.throw, bind, Except.bind] at h
    · split at h
      · simp [throw, throwThe, MonadExceptOf.throw, bind, Except.bind] at h
      · simp [pure, Except.pure, bind, Except.bind] at h
        subst h
        refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
        · intro k; simp only [cntDep, sumBy_cons, sumBy_nil]
          by_cases hk' : k = a <;> simp [hd, hk', ← ha] <;> omega
        · intro k; simp [cntRec, ht, h1]
        · simp [udtOf, ht, h2]
        · intro k hk'; simp [hk']
        · intro k hk'
          simp only [cntDep, cntRec, sumBy_cons, sumBy_nil, ht] at hk'
          by_cases hka : e.cell.capacity - e.cell.occupied = k
          · simp [← hka, ha]
          · simp [hka, h1] at hk'
        · refine ⟨fun _ => ⟨hcap, by omega, by omega⟩, ?_, ?_⟩ <;> simp [ht, h1, h2]
  | receipt =>
    have ht : e.cell.type = some logicScript := sr.mp rfl
    have hlock := classify_receipt_lock hk
    have nd : ¬ isDeposit e.cell := fun hd => by
      have := hd.2.1; rw [ht] at this; simp at this; exact h1 this.symm
    simp only [bind_ok] at h
    obtain ⟨⟨q, a⟩, hqa, h⟩ := h
    obtain ⟨hl, hq, ha⟩ := extractReceipt_ok hqa
    simp only at h
    split at h
    · simp [throw, throwThe, MonadExceptOf.throw, bind, Except.bind] at h
    · simp [pure, Except.pure, bind, Except.bind] at h
      subst h
      refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
      · intro k; simp [cntDep, nd]
      · intro k; simp only [cntRec, sumBy_cons, sumBy_nil]
        by_cases hk' : k = a <;> simp [ht, hl, hk', ← ha, ← hq] <;> omega
      · simp [udtOf, ht, Ne.symm h3]
      · intro k hk'; simp [hk']
      · intro k hk'
        simp only [cntDep, cntRec, sumBy_cons, sumBy_nil, nd] at hk'
        by_cases hka : leNat ((e.cell.data.drop 4).take 8) = k
        · simp [← hka, ha]
        · simp [hka] at hk'
      · refine ⟨fun hd => absurd hd nd, fun _ => ⟨hl, by omega, hlock⟩, ?_⟩
        simp [ht, Ne.symm h3]
  | udt =>
    have ht : e.cell.type = some xudtScript := su.mp rfl
    have nd : ¬ isDeposit e.cell := fun hd => by
      have := hd.2.1; rw [ht] at this; simp at this; exact h2 this.symm
    simp only [bind_ok] at h
    obtain ⟨a, ha, h⟩ := h
    obtain ⟨hl, ha⟩ := extractUdt_ok ha
    split at h
    · simp [throw, throwThe, MonadExceptOf.throw, bind, Except.bind] at h
    · simp only [bind_ok] at h
      obtain ⟨u, hu, h⟩ := h
      have := add128_ok hu
      simp [pure, Except.pure] at h
      subst h
      refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
      · intro k; simp [cntDep, nd]
      · intro k; simp [cntRec, ht, h3]
      · simp [udtOf, ht, hl, this, ha]
      · intro k hk'; exact hk'
      · intro k hk'; simp [cntDep, cntRec, nd, ht, h3] at hk'
      · refine ⟨fun hd => absurd hd nd, ?_, fun _ => ⟨hl, by omega⟩⟩
        simp [ht, h3]
  | unknown =>
    simp [pure, Except.pure] at h
    subst h
    have nd : ¬ isDeposit e.cell := fun hd => by simpa using sd.mpr hd
    have nr : e.cell.type ≠ some logicScript := fun hd => by simpa using sr.mpr hd
    have nu : e.cell.type ≠ some xudtScript := fun hd => by simpa using su.mpr hd
    simp [cntDep, cntRec, udtOf, nd, nr, nu, OutCellOk]

theorem cntDep_cons (k : Nat) (e : Entry) (l : List Entry) :
    cntDep k (e :: l) = cntDep k [e] + cntDep k l := by simp [cntDep]

theorem cntRec_cons (k : Nat) (e : Entry) (l : List Entry) :
    cntRec k (e :: l) = cntRec k [e] + cntRec k l := by simp [cntRec]

theorem checkOutput_fold : ∀ (l : List Entry) (acc acc' : OutAcc),
    l.foldlM (outStep logicScript) acc = .ok acc' →
    (∀ k, acc'.deposited k = acc.deposited k + cntDep k l)
      ∧ (∀ k, acc'.receipted k = acc.receipted k + cntRec k l)
      ∧ acc'.udt = acc.udt + sumBy udtOf l
      ∧ (∀ k, k ∈ acc.keys → k ∈ acc'.keys)
      ∧ (∀ k, cntDep k l ≠ 0 ∨ cntRec k l ≠ 0 → k ∈ acc'.keys)
      ∧ (∀ e ∈ l, OutCellOk e)
  | [], acc, acc', h => by
    simp [pure, Except.pure] at h; subst h; simp [cntDep, cntRec]
  | e :: l, acc, acc', h => by
    rw [List.foldlM_cons, bind_ok] at h
    obtain ⟨a1, h1, h⟩ := h
    obtain ⟨d, r, u, ks, kn, ok⟩ := outStep_ok h1
    obtain ⟨d', r', u', ks', kn', ok'⟩ := checkOutput_fold l a1 acc' h
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_⟩
    · intro k; rw [cntDep_cons, d', d]; omega
    · intro k; rw [cntRec_cons, r', r]; omega
    · simp only [sumBy_cons]; omega
    · intro k hk; exact ks' k (ks k hk)
    · intro k hk
      rw [cntDep_cons, cntRec_cons] at hk
      by_cases h0 : cntDep k [e] ≠ 0 ∨ cntRec k [e] ≠ 0
      · exact ks' k (kn k h0)
      · exact kn' k (by omega)
    · intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact ok
      · exact ok' x hx

/-- `check_output` accepted: per amount, deposits created equal deposits receipted. -/
theorem checkOutput_ok {ctx : Ctx} {u : Nat} (h : checkOutput logicScript ctx = .ok u) :
    u = sumBy udtOf ctx.outs ∧ (∀ k, cntDep k ctx.outs = cntRec k ctx.outs)
      ∧ (∀ e ∈ ctx.outs, OutCellOk e) := by
  unfold checkOutput at h
  rw [bind_ok] at h
  obtain ⟨acc, hf, h⟩ := h
  obtain ⟨d, r, hu, _, kn, ok⟩ := checkOutput_fold ctx.outs _ acc hf
  simp only [Nat.zero_add] at d r hu
  split at h
  · simp [throw, throwThe, MonadExceptOf.throw, bind, Except.bind] at h
  · rename_i hany
    simp [pure, Except.pure, bind, Except.bind] at h
    refine ⟨by rw [← h, hu], ?_, ok⟩
    intro k
    by_cases h0 : cntDep k ctx.outs ≠ 0 ∨ cntRec k ctx.outs ≠ 0
    · have hk := kn k h0
      have := d k; have := r k
      simp only [List.any_eq_true, not_exists, not_and, bne_iff_ne, ne_eq, Decidable.not_not] at hany
      have := hany k hk
      omega
    · omega

/-- Linear sums over keyed, weighted cells. -/
def wsum {α : Type} (key : α → Option Nat) (w : α → Nat) (g : Nat → Nat) (l : List α) : Nat :=
  sumBy (fun e => match key e with | some k => w e * g k | none => 0) l

theorem wsum_add {α : Type} (key : α → Option Nat) (w : α → Nat) (g g1 g2 : Nat → Nat) (c : Nat)
    (hg : ∀ x, g x = g1 x + c * g2 x) (l : List α) :
    wsum key w g l = wsum key w g1 l + c * wsum key w g2 l := by
  induction l with
  | nil => simp [wsum]
  | cons e l ih =>
    simp only [wsum, sumBy_cons] at ih ⊢
    rw [ih]
    cases key e with
    | none => simp
    | some k =>
      simp only [hg k, Nat.mul_add]
      rw [Nat.mul_left_comm (w e) c (g2 k)]
      omega

/-- If two keyed, weighted families agree on the total weight of every key, they agree on
every sum of a function of the key. -/
theorem wsum_eq_of_keys {α : Type} (k1 k2 : α → Option Nat) (w1 w2 : α → Nat) (l : List α)
    (h : ∀ k, wsum k1 w1 (fun x => if x = k then 1 else 0) l
      = wsum k2 w2 (fun x => if x = k then 1 else 0) l) :
    ∀ (K : List Nat) (g : Nat → Nat), (∀ x, x ∉ K → g x = 0) →
      wsum k1 w1 g l = wsum k2 w2 g l
  | [], g, hg => by
    have : ∀ (key : α → Option Nat) (w : α → Nat), wsum key w g l = 0 := by
      intro key w
      apply sumBy_zero
      intro a _
      cases key a <;> simp [hg]
    rw [this, this]
  | k :: K, g, hg => by
    let g' : Nat → Nat := fun x => if x = k then 0 else g x
    have hsplit : ∀ x, g x = g' x + g k * (fun x => if x = k then 1 else 0) x := by
      intro x; by_cases hx : x = k <;> simp [g', hx]
    have hg' : ∀ x, x ∉ K → g' x = 0 := by
      intro x hx
      by_cases hxk : x = k
      · simp [g', hxk]
      · simp only [g', hxk, ite_false]
        exact hg x (by simp [hxk, hx])
    rw [wsum_add k1 w1 g g' _ (g k) hsplit, wsum_add k2 w2 g g' _ (g k) hsplit,
      wsum_eq_of_keys k1 k2 w1 w2 l h K g' hg', h k]

theorem wsum_eq {α : Type} (k1 k2 : α → Option Nat) (w1 w2 : α → Nat) (l : List α)
    (h : ∀ k, wsum k1 w1 (fun x => if x = k then 1 else 0) l
      = wsum k2 w2 (fun x => if x = k then 1 else 0) l) (g : Nat → Nat) :
    wsum k1 w1 g l = wsum k2 w2 g l := by
  let K := l.filterMap k1 ++ l.filterMap k2
  let g' : Nat → Nat := fun x => if x ∈ K then g x else 0
  have e1 : wsum k1 w1 g l = wsum k1 w1 g' l := by
    apply sumBy_congr
    intro a ha
    cases hk : k1 a with
    | none => rfl
    | some k =>
      have : k ∈ K := List.mem_append_left _ (List.mem_filterMap.mpr ⟨a, ha, hk⟩)
      simp [g', this]
  have e2 : wsum k2 w2 g l = wsum k2 w2 g' l := by
    apply sumBy_congr
    intro a ha
    cases hk : k2 a with
    | none => rfl
    | some k =>
      have : k ∈ K := List.mem_append_right _ (List.mem_filterMap.mpr ⟨a, ha, hk⟩)
      simp [g', this]
  rw [e1, e2]
  exact wsum_eq_of_keys k1 k2 w1 w2 l h K g' (by intro x hx; simp [g', hx])

/-- Receipts and deposits created together under one header are worth the same. -/
theorem created_receipts_eq_deposits {l : List Entry} {ar : Nat}
    (har : ∀ e ∈ l, e.hdr.ar = ar) (h : ∀ k, cntDep k l = cntRec k l) :
    sumBy recOf l = sumBy depOf l := by
  let kd : Entry → Option Nat := fun e =>
    if isDeposit e.cell then some (e.cell.capacity - e.cell.occupied) else none
  let kr : Entry → Option Nat := fun e =>
    if e.cell.type = some logicScript ∧ 12 ≤ e.cell.data.length then
      some (leNat ((e.cell.data.drop 4).take 8)) else none
  let wr : Entry → Nat := fun e => leNat (e.cell.data.take 4)
  have hd : sumBy depOf l = wsum kd (fun _ => 1) (fun a => toIckb a ar) l := by
    apply sumBy_congr
    intro e he
    by_cases c : isDeposit e.cell <;> simp [depOf, kd, c, har e he]
  have hr : sumBy recOf l = wsum kr wr (fun a => toIckb a ar) l := by
    apply sumBy_congr
    intro e he
    by_cases c : e.cell.type = some logicScript ∧ 12 ≤ e.cell.data.length
    · simp [recOf, kr, wr, c, har e he]
    · simp [recOf, kr, c]
  rw [hd, hr]
  apply wsum_eq
  intro k
  have a : wsum kd (fun _ => 1) (fun x => if x = k then 1 else 0) l = cntDep k l := by
    apply sumBy_congr
    intro e _
    by_cases c : isDeposit e.cell
    · by_cases c2 : e.cell.capacity - e.cell.occupied = k <;> simp [kd, c, c2]
    · simp [kd, c]
  have b : wsum kr wr (fun x => if x = k then 1 else 0) l = cntRec k l := by
    apply sumBy_congr
    intro e _
    by_cases c : e.cell.type = some logicScript ∧ 12 ≤ e.cell.data.length
    · by_cases c2 : leNat ((e.cell.data.drop 4).take 8) = k <;> simp [kr, wr, c, c2]
    · have : ¬ (e.cell.type = some logicScript ∧ 12 ≤ e.cell.data.length
          ∧ leNat ((e.cell.data.drop 4).take 8) = k) := fun x => c ⟨x.1, x.2.1⟩
      simp [kr, c, this]
  rw [a, b, h k]

/-- Everything the chain proof uses of an accepted run of iCKB Logic. -/
theorem logic_facts {ctx : Ctx} (h : Logic.main logicScript ctx = .ok ()) :
    sumBy udtOf ctx.ins + sumBy recOf ctx.ins = sumBy udtOf ctx.outs + sumBy depOf ctx.ins
      ∧ (∀ k, cntDep k ctx.outs = cntRec k ctx.outs)
      ∧ (∀ e ∈ ctx.outs, OutCellOk e) := by
  unfold Logic.main at h
  split at h
  · simp [throw, throwThe, MonadExceptOf.throw, bind, Except.bind] at h
  · simp only [bind_ok] at h
    obtain ⟨ou, ho, acc, hi, l, hl, r, hr, h⟩ := h
    obtain ⟨hou, hk, hok⟩ := checkOutput_ok ho
    obtain ⟨iu, ir, id⟩ := checkInput_ok hi
    have := add128_ok hl
    have := add128_ok hr
    split at h
    · simp [throw, throwThe, MonadExceptOf.throw] at h
    · rename_i hne
      simp only [ne_eq, Decidable.not_not] at hne
      refine ⟨by omega, hk, hok⟩

theorem checkOutput_classify : ∀ (l : List Entry) (acc acc' : OutAcc),
    l.foldlM (outStep logicScript) acc = .ok acc' →
    ∀ e ∈ l, ∃ k, classify logicScript e.cell = .ok k
  | [], _, _, _, e, he => by simp at he
  | x :: l, acc, acc', h, e, he => by
    rw [List.foldlM_cons, bind_ok] at h
    obtain ⟨a1, h1, h⟩ := h
    rcases List.mem_cons.mp he with rfl | he
    · unfold outStep at h1
      rw [bind_ok] at h1
      obtain ⟨k, hk, _⟩ := h1
      exact ⟨k, hk⟩
    · exact checkOutput_classify l a1 acc' h e he

/-- Every output of a transaction iCKB Logic accepted has a class. -/
theorem logic_classify {ctx : Ctx} (h : Logic.main logicScript ctx = .ok ()) :
    ∀ e ∈ ctx.outs, ∃ k, classify logicScript e.cell = .ok k := by
  unfold Logic.main at h
  split at h
  · simp [throw, throwThe, MonadExceptOf.throw, bind, Except.bind] at h
  · simp only [bind_ok] at h
    obtain ⟨ou, ho, _⟩ := h
    unfold checkOutput at ho
    rw [bind_ok] at ho
    obtain ⟨acc, hf, _⟩ := ho
    exact checkOutput_classify _ _ _ hf

end Ickb
