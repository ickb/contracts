import Ickb.Receipts
/-
What an accepted run of Owned Owner says about the cells of its transaction.
-/
namespace Ickb

set_option linter.unusedSimpArgs false

open Owned

/-- The metapoint an owner cell points to. -/
def ownerKey (src : Src) (e : Entry) : MetaPoint :=
  ((mpOf src e).1, (mpOf src e).2 + leI32 (e.cell.data.take 4))

/-- Cells of `l` locked by Owned Owner at metapoint `k`. -/
def cntOwned (src : Src) (k : MetaPoint) (l : List Entry) : Nat :=
  sumBy (fun e => if e.cell.lock = ownedScript ∧ mpOf src e = k then 1 else 0) l

/-- Cells of `l` typed by Owned Owner that point to metapoint `k`. -/
def cntOwner (src : Src) (k : MetaPoint) (l : List Entry) : Nat :=
  sumBy (fun e => if e.cell.type = some ownedScript ∧ ownerKey src e = k then 1 else 0) l

/-- Per-cell conditions Owned Owner enforces. -/
def OwnedCellOk (e : Entry) : Prop :=
  (e.cell.lock = ownedScript → e.cell.type = some daoScript
      ∧ isWithdrawalRequestData e.cell.data = true)
    ∧ (e.cell.type = some ownedScript → e.cell.lock ≠ ownedScript ∧ 4 ≤ e.cell.data.length)

theorem dao_ne_owned : daoScript ≠ ownedScript := by decide

theorem ownedStep_ok {src : Src} {a a' : Acc} {e : Entry} (h : step ownedScript src a e = .ok a') :
    (∀ k, a'.owned k = a.owned k + cntOwned src k [e])
      ∧ (∀ k, a'.owner k = a.owner k + cntOwner src k [e])
      ∧ (∀ k, k ∈ a.keys → k ∈ a'.keys)
      ∧ (∀ k, cntOwned src k [e] ≠ 0 ∨ cntOwner src k [e] ≠ 0 → k ∈ a'.keys)
      ∧ OwnedCellOk e := by
  unfold step at h
  by_cases hl : e.cell.lock = ownedScript <;> by_cases ht : e.cell.type = some ownedScript
  · simp [hl, ht, throw, throwThe, MonadExceptOf.throw] at h
  · simp only [hl, ht, decide_true, decide_false] at h
    split at h
    · simp [throw, throwThe, MonadExceptOf.throw] at h
    · rename_i hc
      simp only [Bool.or_eq_true, Bool.not_eq_eq_eq_not, Bool.not_true, decide_eq_false_iff_not,
        not_or, Decidable.not_not, Bool.not_eq_false] at hc
      simp [pure, Except.pure] at h
      subst h
      refine ⟨?_, ?_, ?_, ?_, ?_⟩
      · intro k; simp only [cntOwned, sumBy_cons, sumBy_nil, hl, true_and]
        by_cases hk : k = mpOf src e
        · simp [hk]
        · simp [hk, Ne.symm hk]
      · intro k; simp [cntOwner, ht]
      · intro k hk; simp [hk]
      · intro k hk
        simp only [cntOwned, cntOwner, sumBy_cons, sumBy_nil, hl, ht, true_and, false_and] at hk
        by_cases hk' : mpOf src e = k
        · simp [hk']
        · simp [hk'] at hk
      · exact ⟨fun _ => ⟨hc.1, by simpa using hc.2⟩, fun x => absurd x ht⟩
  · simp only [hl, ht, decide_true, decide_false, bind_ok] at h
    obtain ⟨k0, hk0, h⟩ := h
    unfold ownedMetapoint at hk0
    split at hk0
    · simp at hk0
    · rename_i hlen
      simp at hk0
      simp [pure, Except.pure] at h
      subst h
      have hkey : ownerKey src e = k0 := by rw [← hk0]; rfl
      refine ⟨?_, ?_, ?_, ?_, ?_⟩
      · intro k; simp [cntOwned, hl]
      · intro k; simp only [cntOwner, sumBy_cons, sumBy_nil, ht, true_and, hkey]
        by_cases hk : k = k0
        · simp [hk]
        · simp [hk, Ne.symm hk]
      · intro k hk; simp [hk]
      · intro k hk
        simp only [cntOwned, cntOwner, sumBy_cons, sumBy_nil, hl, ht, true_and, false_and, hkey] at hk
        by_cases hk' : k0 = k
        · simp [hk']
        · simp [hk'] at hk
      · exact ⟨fun x => absurd x hl, fun _ => ⟨hl, by omega⟩⟩
  · simp [hl, ht, pure, Except.pure] at h
    subst h
    simp [cntOwned, cntOwner, hl, ht, OwnedCellOk]

theorem ownedFold_ok {src : Src} : ∀ (l : List Entry) (a a' : Acc),
    l.foldlM (step ownedScript src) a = .ok a' →
    (∀ k, a'.owned k = a.owned k + cntOwned src k l)
      ∧ (∀ k, a'.owner k = a.owner k + cntOwner src k l)
      ∧ (∀ k, k ∈ a.keys → k ∈ a'.keys)
      ∧ (∀ k, cntOwned src k l ≠ 0 ∨ cntOwner src k l ≠ 0 → k ∈ a'.keys)
      ∧ (∀ e ∈ l, OwnedCellOk e)
  | [], a, a', h => by
    simp [pure, Except.pure] at h; subst h; simp [cntOwned, cntOwner]
  | e :: l, a, a', h => by
    rw [List.foldlM_cons, bind_ok] at h
    obtain ⟨a1, h1, h⟩ := h
    obtain ⟨d, r, ks, kn, ok⟩ := ownedStep_ok h1
    obtain ⟨d', r', ks', kn', ok'⟩ := ownedFold_ok l a1 a' h
    have cd : ∀ k, cntOwned src k (e :: l) = cntOwned src k [e] + cntOwned src k l := by
      intro k; simp [cntOwned]
    have cr : ∀ k, cntOwner src k (e :: l) = cntOwner src k [e] + cntOwner src k l := by
      intro k; simp [cntOwner]
    refine ⟨?_, ?_, ?_, ?_, ?_⟩
    · intro k; rw [cd, d', d]; omega
    · intro k; rw [cr, r', r]; omega
    · intro k hk; exact ks' k (ks k hk)
    · intro k hk
      rw [cd, cr] at hk
      by_cases h0 : cntOwned src k [e] ≠ 0 ∨ cntOwner src k [e] ≠ 0
      · exact ks' k (kn k h0)
      · exact kn' k (by omega)
    · intro x hx
      rcases List.mem_cons.mp hx with rfl | hx
      · exact ok
      · exact ok' x hx

/-- One source passed: every metapoint in play has exactly one owned and one owner cell. -/
theorem checkSource_ok {src : Src} {l : List Entry} (h : checkSource ownedScript src l = .ok ()) :
    (∀ k, (cntOwned src k l = 0 ∧ cntOwner src k l = 0) ∨ (cntOwned src k l = 1 ∧ cntOwner src k l = 1))
      ∧ (∀ e ∈ l, OwnedCellOk e) := by
  unfold checkSource at h
  rw [bind_ok] at h
  obtain ⟨a, hf, h⟩ := h
  obtain ⟨d, r, _, kn, ok⟩ := ownedFold_ok l _ a hf
  simp only [Acc.empty, Nat.zero_add] at d r
  split at h
  · simp [throw, throwThe, MonadExceptOf.throw] at h
  · rename_i hany
    refine ⟨?_, ok⟩
    intro k
    by_cases h0 : cntOwned src k l ≠ 0 ∨ cntOwner src k l ≠ 0
    · have hk := kn k h0
      simp only [List.any_eq_true, not_exists, not_and, Bool.or_eq_true, bne_iff_ne, ne_eq,
        not_or, Decidable.not_not] at hany
      have := hany k hk
      rw [d, r] at this
      exact Or.inr this
    · exact Or.inl (by omega)

theorem owned_facts {ctx : Ctx} (h : Owned.main ownedScript ctx = .ok ()) :
    checkSource ownedScript .input ctx.ins = .ok () ∧ checkSource ownedScript .output ctx.outs = .ok () := by
  unfold Owned.main at h
  split at h
  · simp [throw, throwThe, MonadExceptOf.throw, bind, Except.bind] at h
  · simp only [bind_ok] at h
    obtain ⟨_, h1, h2⟩ := h
    exact ⟨h1, h2⟩

/-- A sum of 0/1 indicators that is at most one has at most one member satisfying it. -/
theorem ind_unique {α : Type} (p : α → Prop) [DecidablePred p] : ∀ {l : List α},
    sumBy (fun e => if p e then 1 else 0) l ≤ 1 → ∀ {a b : α}, a ∈ l → b ∈ l → p a → p b → a = b
  | [], _, _, _, ha, _, _, _ => by simp at ha
  | x :: l, h, a, b, ha, hb, pa, pb => by
    simp only [sumBy_cons] at h
    rcases List.mem_cons.mp ha with ha | ha <;> rcases List.mem_cons.mp hb with hb | hb
    · rw [ha, hb]
    · have := le_sumBy (fun e => if p e then 1 else 0) hb
      rw [ha] at pa
      simp [pa, pb] at h this
      omega
    · have := le_sumBy (fun e => if p e then 1 else 0) ha
      rw [hb] at pb
      simp [pa, pb] at h this
      omega
    · exact ind_unique p (by omega) ha hb pa pb

/-- An owned cell among `l` has an owner cell among `l` pointing to it. -/
theorem owned_has_owner {src : Src} {l : List Entry} (h : checkSource ownedScript src l = .ok ())
    {e : Entry} (he : e ∈ l) (hl : e.cell.lock = ownedScript) :
    ∃ o ∈ l, o.cell.type = some ownedScript ∧ ownerKey src o = mpOf src e := by
  obtain ⟨cnt, _⟩ := checkSource_ok h
  have h1 : 1 ≤ cntOwned src (mpOf src e) l := by
    have := le_sumBy (fun x => if x.cell.lock = ownedScript ∧ mpOf src x = mpOf src e then 1 else 0) he
    simpa [hl, cntOwned] using this
  have h2 : cntOwner src (mpOf src e) l ≠ 0 := by
    rcases cnt (mpOf src e) with c | c <;> omega
  obtain ⟨o, ho, ho'⟩ := sumBy_ne_zero _ h2
  by_cases x : o.cell.type = some ownedScript ∧ ownerKey src o = mpOf src e
  · exact ⟨o, ho, x.1, x.2⟩
  · simp [x] at ho'

/-- An owner cell among `l` has an owned cell among `l` at the metapoint it points to. -/
theorem owner_has_owned {src : Src} {l : List Entry} (h : checkSource ownedScript src l = .ok ())
    {o : Entry} (ho : o ∈ l) (ht : o.cell.type = some ownedScript) :
    ∃ e ∈ l, e.cell.lock = ownedScript ∧ mpOf src e = ownerKey src o := by
  obtain ⟨cnt, _⟩ := checkSource_ok h
  have h1 : 1 ≤ cntOwner src (ownerKey src o) l := by
    have := le_sumBy (fun x => if x.cell.type = some ownedScript ∧ ownerKey src x = ownerKey src o then 1 else 0) ho
    simpa [ht, cntOwner] using this
  have h2 : cntOwned src (ownerKey src o) l ≠ 0 := by
    rcases cnt (ownerKey src o) with c | c <;> omega
  obtain ⟨e, he, he'⟩ := sumBy_ne_zero _ h2
  by_cases x : e.cell.lock = ownedScript ∧ mpOf src e = ownerKey src o
  · exact ⟨e, he, x.1, x.2⟩
  · simp [x] at he'

/-- Two owner cells among `l` pointing to one metapoint are the same cell. -/
theorem owner_unique {src : Src} {l : List Entry} (h : checkSource ownedScript src l = .ok ())
    {o1 o2 : Entry} (h1 : o1 ∈ l) (h2 : o2 ∈ l) (t1 : o1.cell.type = some ownedScript)
    (t2 : o2.cell.type = some ownedScript) (hk : ownerKey src o1 = ownerKey src o2) : o1 = o2 := by
  obtain ⟨cnt, _⟩ := checkSource_ok h
  have le1 : cntOwner src (ownerKey src o1) l ≤ 1 := by
    rcases cnt (ownerKey src o1) with c | c <;> omega
  exact ind_unique (fun x : Entry => x.cell.type = some ownedScript ∧ ownerKey src x = ownerKey src o1)
    (l := l) (by simpa [cntOwner] using le1) h1 h2 ⟨t1, rfl⟩ ⟨t2, hk.symm⟩

end Ickb
