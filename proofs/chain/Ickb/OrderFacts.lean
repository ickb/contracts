import Ickb.Pairs
/-
What an accepted run of Limit Order says about the cells of its transaction.
-/
namespace Ickb

set_option linter.unusedSimpArgs false
set_option linter.unusedVariables false

open Order

/-- What `extract_order` guarantees of the ratios: both multipliers of a set ratio are
non-zero, and two set ratios are concave (a round trip does not lose value). -/
def WFInfo (i : Info) : Prop :=
  (∀ r, i.ckbToUdt = some r → r.ckbMul ≠ 0 ∧ r.udtMul ≠ 0)
    ∧ (∀ r, i.udtToCkb = some r → r.ckbMul ≠ 0 ∧ r.udtMul ≠ 0)
    ∧ (∀ a b, i.ckbToUdt = some a → i.udtToCkb = some b → a.udtMul * b.ckbMul ≤ a.ckbMul * b.udtMul)

theorem loadRatio_ok {a b : Nat} {r : Option Ratio} (h : loadRatio a b = .ok r) :
    ∀ x, r = some x → x.ckbMul ≠ 0 ∧ x.udtMul ≠ 0 := by
  unfold loadRatio at h
  split at h
  · rename_i hne
    simp at h; subst h
    intro x hx; simp at hx; subst hx; exact hne
  · split at h
    · simp at h; subst h; intro x hx; simp at hx
    · simp at h

theorem extractData_ok {c : Cell} {d : Data} (h : extractData c = .ok d) :
    c.data.length = 89 ∧ c.type = some d.info.udtHash ∧ d.ckb = c.capacity
      ∧ d.udt = leNat (c.data.take 16) ∧ WFInfo d.info ∧ c.occupied ≤ c.capacity
      ∧ (leNat ((c.data.drop 16).take 4) = 0 ∨ leNat ((c.data.drop 16).take 4) = 1) := by
  unfold extractData at h
  simp only at h
  split at h
  · cases h
  · split at h
    · cases h
    · rename_i hlen1 hlen2
      split at h
      · cases h
      · rename_i hact
        split at h
        · cases h
        · split at h
          · cases h
          · rename_i c2u hc2u
            split at h
            · cases h
            · rename_i u2c hu2c
              split at h
              · cases h
              · split at h
                · cases h
                · rename_i hconc
                  split at h
                  · cases h
                  · split at h
                    · cases h
                    · rename_i hcap
                      split at h
                      · cases h
                      · rename_i t ht
                        simp at h
                        subst h
                        refine ⟨by omega, ht, rfl, rfl, ⟨loadRatio_ok hc2u, loadRatio_ok hu2c, ?_⟩, by omega, by omega⟩
                        intro a b ha hb
                        simp only at ha hb
                        subst ha hb
                        simp [concaveBad] at hconc
                        exact hconc

theorem extractOrder_ok {own : MetaPoint} {c : Cell} {k : MetaPoint} {d : Data}
    (h : extractOrder own c = .ok (k, d)) : extractData c = .ok d ∧ k = keyOf own c.data := by
  unfold extractOrder at h
  split at h
  · cases h
  · rename_i d' hd
    simp at h
    exact ⟨by rw [hd, h.2], h.1.symm⟩

theorem extractOrder_of_data {own : MetaPoint} {c : Cell} {d : Data} (h : extractData c = .ok d) :
    extractOrder own c = .ok (keyOf own c.data, d) := by
  simp [extractOrder, h]

theorem dir_spec {i o : Data} {b : Bool} {r : Ratio} (h : dir i o = some (b, r)) :
    (b = true ∧ i.info.ckbToUdt = some r ∧ o.ckb < i.ckb ∧ i.udt ≤ o.udt)
      ∨ (b = false ∧ i.info.udtToCkb = some r ∧ i.ckb ≤ o.ckb ∧ o.udt < i.udt) := by
  unfold dir at h
  cases h1 : i.info.ckbToUdt <;> cases h2 : i.info.udtToCkb <;> by_cases h3 : i.ckb > o.ckb
    <;> by_cases h4 : i.udt > o.udt <;> simp [h1, h2, h3, h4] at h
  all_goals
    obtain ⟨hb, hr⟩ := h
    subst hb; subst hr
    first
      | exact Or.inl ⟨rfl, rfl, by omega, by omega⟩
      | exact Or.inr ⟨rfl, rfl, by omega, by omega⟩

/-- A CKB to UDT fill that keeps the value at its own ratio keeps it at the other ratio too. -/
theorem cross_c2u {ic iu oc ou a b c d : Nat} (hck : oc < ic) (hud : iu ≤ ou)
    (hv : ic * a + iu * b ≤ oc * a + ou * b) (hconc : b * c ≤ a * d) (hb : b ≠ 0) :
    ic * c + iu * d ≤ oc * c + ou * d := by
  obtain ⟨x, rfl⟩ := Nat.exists_eq_add_of_le (Nat.le_of_lt hck)
  obtain ⟨y, rfl⟩ := Nat.exists_eq_add_of_le hud
  simp only [Nat.add_mul] at hv ⊢
  have h1 : x * a ≤ y * b := by omega
  have h2 : x * c * b ≤ y * d * b := by
    calc x * c * b = x * (b * c) := by ac_rfl
      _ ≤ x * (a * d) := Nat.mul_le_mul_left x hconc
      _ = x * a * d := by ac_rfl
      _ ≤ y * b * d := Nat.mul_le_mul_right d h1
      _ = y * d * b := by ac_rfl
  have h3 : x * c ≤ y * d := Nat.le_of_mul_le_mul_right h2 (Nat.pos_of_ne_zero hb)
  omega

/-- A UDT to CKB fill that keeps the value at its own ratio keeps it at the other ratio too. -/
theorem cross_u2c {ic iu oc ou a b c d : Nat} (hck : ic ≤ oc) (hud : ou < iu)
    (hv : ic * c + iu * d ≤ oc * c + ou * d) (hconc : b * c ≤ a * d) (hd : d ≠ 0) :
    ic * a + iu * b ≤ oc * a + ou * b := by
  obtain ⟨x, rfl⟩ := Nat.exists_eq_add_of_le hck
  obtain ⟨y, rfl⟩ := Nat.exists_eq_add_of_le (Nat.le_of_lt hud)
  simp only [Nat.add_mul] at hv ⊢
  have h1 : y * d ≤ x * c := by omega
  have h2 : y * b * d ≤ x * a * d := by
    calc y * b * d = y * d * b := by ac_rfl
      _ ≤ x * c * b := Nat.mul_le_mul_right b h1
      _ = x * (b * c) := by ac_rfl
      _ ≤ x * (a * d) := Nat.mul_le_mul_left x hconc
      _ = x * a * d := by ac_rfl
  have h3 : y * b ≤ x * a := Nat.le_of_mul_le_mul_right h2 (Nat.pos_of_ne_zero hd)
  omega

/-- The value of order data at ratio `r`. -/
def valueAt (r : Ratio) (d : Data) : Nat := d.ckb * r.ckbMul + d.udt * r.udtMul

/-- `o` holds at least the value of `i`, at each ratio the order sets. -/
def ValueKept (i o : Data) : Prop :=
  ∀ r, (i.info.ckbToUdt = some r ∨ i.info.udtToCkb = some r) → valueAt r i ≤ valueAt r o

/-- An accepted match keeps the info and, at every ratio of the order, the value. -/
theorem validate_ok {i o : Data} (h : validate i o = .ok ()) (wf : WFInfo i.info) :
    i.info = o.info ∧ ValueKept i o := by
  unfold validate at h
  split at h
  · cases h
  · rename_i hinfo
    simp only [ne_eq, Decidable.not_not] at hinfo
    refine ⟨hinfo, ?_⟩
    split at h
    · cases h
    · rename_i b r hd
      split at h
      · cases h
      · rename_i hval
        have hv : i.ckb * r.ckbMul + i.udt * r.udtMul ≤ o.ckb * r.ckbMul + o.udt * r.udtMul := by omega
        obtain ⟨wc, wu, wconc⟩ := wf
        intro r' hr'
        simp only [valueAt]
        rcases dir_spec hd with ⟨_, hr, hck, hud⟩ | ⟨_, hr, hck, hud⟩
        · rcases hr' with hr' | hr'
          · rw [hr] at hr'; simp at hr'; subst hr'; exact hv
          · exact cross_c2u hck hud hv (wconc r r' hr hr') (wc r hr).2
        · rcases hr' with hr' | hr'
          · exact cross_u2c hck hud hv (wconc r' r hr' hr) (wu r hr).2
          · rw [hr] at hr'; simp at hr'; subst hr'; exact hv

/-- An order cell among `l` naming master metapoint `k`, with data `d`. -/
def Ord (src : Src) (l : List Entry) (k : MetaPoint) (d : Data) : Prop :=
  ∃ e ∈ l, e.cell.lock = orderScript ∧ extractOrder (mpOf src e) e.cell = .ok (k, d)

/-- A master cell among `l` at metapoint `k`. -/
def Mst (src : Src) (l : List Entry) (k : MetaPoint) : Prop :=
  ∃ e ∈ l, e.cell.type = some orderScript ∧ e.cell.lock ≠ orderScript ∧ mpOf src e = k

theorem Ord_cons {src : Src} {e : Entry} {l : List Entry} {k : MetaPoint} {d : Data} :
    Ord src (e :: l) k d ↔
      (e.cell.lock = orderScript ∧ extractOrder (mpOf src e) e.cell = .ok (k, d)) ∨ Ord src l k d := by
  simp [Ord]

theorem Mst_cons {src : Src} {e : Entry} {l : List Entry} {k : MetaPoint} :
    Mst src (e :: l) k ↔
      (e.cell.type = some orderScript ∧ e.cell.lock ≠ orderScript ∧ mpOf src e = k) ∨ Mst src l k := by
  simp [Mst]

theorem get_set_same (a : Acc) (src : Src) (k k' : MetaPoint) (s : Slot) :
    (a.set src k s).get src k' = if k' = k then s else a.get src k' := by
  cases src <;> simp [Acc.set, Acc.get]

theorem get_set_other (a : Acc) {src src' : Src} (h : src' ≠ src) (k : MetaPoint) (s : Slot) :
    (a.set src k s).get src' = a.get src' := by
  cases src <;> cases src' <;> simp_all [Acc.set, Acc.get]

theorem keys_set (a : Acc) (src : Src) (k : MetaPoint) (s : Slot) :
    (a.set src k s).keys = k :: a.keys := by
  cases src <;> simp [Acc.set]

/-- What one turn of the loop does to the map. -/
def StepChar (src : Src) (e : Entry) (a a1 : Acc) : Prop :=
  (∀ src', src' ≠ src → a1.get src' = a.get src')
    ∧ (∀ k d, (a1.get src k).data = some d ↔ (a.get src k).data = some d
        ∨ (e.cell.lock = orderScript ∧ extractOrder (mpOf src e) e.cell = .ok (k, d)))
    ∧ (∀ k, (a1.get src k).hasMaster = true ↔ (a.get src k).hasMaster = true
        ∨ (e.cell.type = some orderScript ∧ e.cell.lock ≠ orderScript ∧ mpOf src e = k))
    ∧ (e.cell.lock = orderScript → e.cell.type ≠ some orderScript
        ∧ ∃ k d, extractOrder (mpOf src e) e.cell = .ok (k, d) ∧ (a.get src k).data = none)
    ∧ (∀ k, k ∈ a.keys → k ∈ a1.keys)
    ∧ (e.cell.lock = orderScript → ∀ k d, extractOrder (mpOf src e) e.cell = .ok (k, d) → k ∈ a1.keys)
    ∧ (e.cell.type = some orderScript → e.cell.lock ≠ orderScript → mpOf src e ∈ a1.keys)

theorem orderStep_ok {src : Src} {a a1 : Acc} {e : Entry} (h : step orderScript src a e = .ok a1) :
    StepChar src e a a1 := by
  unfold step at h
  by_cases hl : e.cell.lock = orderScript <;> by_cases ht : e.cell.type = some orderScript
  · simp [hl, ht, throw, throwThe, MonadExceptOf.throw] at h
  · simp only [hl, ht, decide_true, decide_false, bind_ok] at h
    obtain ⟨⟨k0, d0⟩, hx, h⟩ := h
    simp only at h
    split at h
    · simp [throw, throwThe, MonadExceptOf.throw] at h
    · rename_i hnone
      simp only [Bool.not_eq_true, Option.isSome_eq_false_iff, Option.isNone_iff_eq_none] at hnone
      simp [pure, Except.pure] at h
      subst h
      refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
      · intro src' hs; exact get_set_other a hs _ _
      · intro k d
        rw [get_set_same]
        by_cases hk : k = k0
        · subst hk
          simp [hnone, hl, hx, eq_comm]
        · simp only [hk, ite_false, hl, hx, true_and, Except.ok.injEq, Prod.mk.injEq]
          constructor
          · intro hd; exact Or.inl hd
          · rintro (hd | ⟨hd, _⟩)
            · exact hd
            · exact absurd hd.symm hk
      · intro k
        rw [get_set_same]
        by_cases hk : k = k0
        · subst hk; simp [ht]
        · simp [hk, ht]
      · intro _; exact ⟨ht, k0, d0, hx, hnone⟩
      · intro k hk; rw [keys_set]; exact List.mem_cons_of_mem _ hk
      · intro _ k d hkd
        rw [hx] at hkd
        simp at hkd
        rw [keys_set, ← hkd.1]
        exact List.mem_cons_self
      · intro hh; exact absurd hh ht
  · simp only [hl, ht, decide_true, decide_false] at h
    split at h
    · simp [throw, throwThe, MonadExceptOf.throw] at h
    · rename_i hm
      simp [pure, Except.pure] at h
      subst h
      refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
      · intro src' hs; exact get_set_other a hs _ _
      · intro k d
        rw [get_set_same]
        by_cases hk : k = mpOf src e
        · subst hk; simp [hl]
        · simp [hk, hl]
      · intro k
        rw [get_set_same]
        by_cases hk : k = mpOf src e
        · subst hk; simp [ht, hl]
        · simp only [hk, ite_false, ht, hl, true_and, ne_eq, not_false_eq_true]
          constructor
          · intro hd; exact Or.inl hd
          · rintro (hd | hd)
            · exact hd
            · exact absurd hd.symm hk
      · intro hh; exact absurd hh hl
      · intro k hk; rw [keys_set]; exact List.mem_cons_of_mem _ hk
      · intro hh; exact absurd hh hl
      · intro _ _; rw [keys_set]; exact List.mem_cons_self
  · simp [hl, ht, pure, Except.pure] at h
    subst h
    refine ⟨fun _ _ => rfl, ?_, ?_, ?_, fun _ hk => hk, ?_, ?_⟩
    · intro k d; simp [hl]
    · intro k; simp [ht]
    · intro hh; exact absurd hh hl
    · intro hh; exact absurd hh hl
    · intro hh; exact absurd hh ht

/-- What a whole loop over one source does to the map. -/
def FoldChar (src : Src) (l : List Entry) (a a' : Acc) : Prop :=
  (∀ src', src' ≠ src → a'.get src' = a.get src')
    ∧ (∀ k d, (a'.get src k).data = some d ↔ (a.get src k).data = some d ∨ Ord src l k d)
    ∧ (∀ k, (a'.get src k).hasMaster = true ↔ (a.get src k).hasMaster = true ∨ Mst src l k)
    ∧ (∀ e ∈ l, e.cell.lock = orderScript → e.cell.type ≠ some orderScript
        ∧ ∃ k d, extractOrder (mpOf src e) e.cell = .ok (k, d) ∧ (a.get src k).data = none
          ∧ ∀ e2 ∈ l, e2.cell.lock = orderScript →
              ∀ d2, extractOrder (mpOf src e2) e2.cell = .ok (k, d2) → e2 = e)
    ∧ (∀ k, k ∈ a.keys → k ∈ a'.keys)
    ∧ (∀ k d, Ord src l k d → k ∈ a'.keys)
    ∧ (∀ k, Mst src l k → k ∈ a'.keys)

theorem orderFold_ok {src : Src} : ∀ (l : List Entry) (a a' : Acc),
    l.foldlM (step orderScript src) a = .ok a' → FoldChar src l a a'
  | [], a, a', h => by
    simp [pure, Except.pure] at h; subst h
    refine ⟨fun _ _ => rfl, ?_, ?_, ?_, fun _ hk => hk, ?_, ?_⟩ <;> simp [Ord, Mst]
  | e :: l, a, a', h => by
    rw [List.foldlM_cons, bind_ok] at h
    obtain ⟨a1, h1, h⟩ := h
    obtain ⟨t1, t2, t3, t4, t5, t6, t7⟩ := orderStep_ok h1
    obtain ⟨f1, f2, f3, f4, f5, f6, f7⟩ := orderFold_ok l a1 a' h
    refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
    · intro src' hs; rw [f1 src' hs, t1 src' hs]
    · intro k d; rw [f2, t2, Ord_cons, or_assoc]
    · intro k; rw [f3, t3, Mst_cons, or_assoc]
    · intro x hx hlx
      rcases List.mem_cons.mp hx with rfl | hx
      · obtain ⟨hty, k0, d0, hx0, hnone⟩ := t4 hlx
        refine ⟨hty, k0, d0, hx0, hnone, ?_⟩
        intro e2 he2 hl2 d2 hx2
        rcases List.mem_cons.mp he2 with rfl | he2
        · rfl
        · obtain ⟨_, k', d', hx', hnone', _⟩ := f4 e2 he2 hl2
          rw [hx2] at hx'
          simp at hx'
          have : (a1.get src k0).data = some d0 := (t2 k0 d0).mpr (Or.inr ⟨hlx, hx0⟩)
          rw [← hx'.1, this] at hnone'
          cases hnone'
      · obtain ⟨hty, k', d', hx', hnone', huniq⟩ := f4 x hx hlx
        refine ⟨hty, k', d', hx', ?_, ?_⟩
        · cases hd : (a.get src k').data with
          | none => rfl
          | some dd =>
            have := (t2 k' dd).mpr (Or.inl hd)
            rw [this] at hnone'
            cases hnone'
        · intro e2 he2 hl2 d2 hx2
          rcases List.mem_cons.mp he2 with rfl | he2
          · have := (t2 k' d2).mpr (Or.inr ⟨hl2, hx2⟩)
            rw [this] at hnone'
            cases hnone'
          · exact huniq e2 he2 hl2 d2 hx2
    · intro k hk; exact f5 k (t5 k hk)
    · intro k d ho
      rcases Ord_cons.mp ho with ⟨hl, hx⟩ | ho
      · exact f5 k (t6 hl k d hx)
      · exact f6 k d ho
    · intro k hm
      rcases Mst_cons.mp hm with ⟨ht, hl, hk⟩ | hm
      · rw [← hk]; exact f5 _ (t7 ht hl)
      · exact f7 k hm

theorem checkSlot_ok {i o : Slot} (h : checkSlot i o = .ok ()) :
    (i.data = none ∧ i.hasMaster = false ∧ (∃ d, o.data = some d) ∧ o.hasMaster = true)
      ∨ ((∃ d, i.data = some d) ∧ i.hasMaster = true ∧ o.data = none ∧ o.hasMaster = false)
      ∨ (∃ di d2, i.data = some di ∧ i.hasMaster = false ∧ o.data = some d2
          ∧ o.hasMaster = false ∧ validate di d2 = .ok ()) := by
  obtain ⟨id, im⟩ := i
  obtain ⟨od, om⟩ := o
  unfold checkSlot at h
  cases id <;> cases im <;> cases od <;> cases om <;>
    simp [throw, throwThe, MonadExceptOf.throw, pure, Except.pure] at h ⊢
  exact h

theorem forM_ok {α : Type} {f : α → Res Unit} : ∀ {l : List α}, l.forM f = .ok () →
    ∀ x ∈ l, f x = .ok ()
  | [], _, x, hx => by simp at hx
  | a :: l, h, x, hx => by
    simp only [List.forM_eq_forM, List.forM_cons, bind_ok] at h
    obtain ⟨u, h1, h2⟩ := h
    rcases List.mem_cons.mp hx with rfl | hx
    · exact h1
    · exact forM_ok (by simpa using h2) x hx

theorem mem_insertKey {k x : MetaPoint} : ∀ {l : List MetaPoint}, x ∈ insertKey k l ↔ x = k ∨ x ∈ l
  | [] => by simp [insertKey]
  | y :: l => by
    unfold insertKey
    split
    · simp
    · simp only [List.mem_cons, mem_insertKey (l := l)]
      constructor
      · rintro (h | h | h)
        · exact Or.inr (Or.inl h)
        · exact Or.inl h
        · exact Or.inr (Or.inr h)
      · rintro (h | h | h)
        · exact Or.inr (Or.inl h)
        · exact Or.inl h
        · exact Or.inr (Or.inr h)

theorem mem_sortKeys {x : MetaPoint} : ∀ {l : List MetaPoint}, x ∈ sortKeys l ↔ x ∈ l
  | [] => by simp [sortKeys]
  | k :: l => by simp [sortKeys, mem_insertKey, mem_sortKeys (l := l)]

/-- The four configurations Limit Order accepts for one master metapoint. -/
def SlotCase (ctx : Ctx) (k : MetaPoint) : Prop :=
  -- nothing of this master in the transaction
  ((∀ d, ¬ Ord .input ctx.ins k d) ∧ ¬ Mst .input ctx.ins k
      ∧ (∀ d, ¬ Ord .output ctx.outs k d) ∧ ¬ Mst .output ctx.outs k)
  -- mint: an order and its master created
  ∨ ((∀ d, ¬ Ord .input ctx.ins k d) ∧ ¬ Mst .input ctx.ins k
      ∧ (∃ d, Ord .output ctx.outs k d) ∧ Mst .output ctx.outs k)
  -- melt: an order and its master spent
  ∨ ((∃ d, Ord .input ctx.ins k d) ∧ Mst .input ctx.ins k
      ∧ (∀ d, ¬ Ord .output ctx.outs k d) ∧ ¬ Mst .output ctx.outs k)
  -- match: an order continues into an order, no master involved
  ∨ (∃ di d2, Ord .input ctx.ins k di ∧ Ord .output ctx.outs k d2 ∧ validate di d2 = .ok ()
      ∧ ¬ Mst .input ctx.ins k ∧ ¬ Mst .output ctx.outs k)

/-- Per source: every cell locked by Limit Order parses as an order, is not also typed by
it, and is the only order of its source naming its master. -/
def OrdersOk (src : Src) (l : List Entry) : Prop :=
  ∀ e ∈ l, e.cell.lock = orderScript → e.cell.type ≠ some orderScript
    ∧ ∃ k d, extractOrder (mpOf src e) e.cell = .ok (k, d)
      ∧ ∀ e2 ∈ l, e2.cell.lock = orderScript →
          ∀ d2, extractOrder (mpOf src e2) e2.cell = .ok (k, d2) → e2 = e

/-- Everything the chain proof uses of an accepted run of Limit Order. -/
theorem order_facts {ctx : Ctx} (h : Order.main orderScript ctx = .ok ()) :
    OrdersOk .input ctx.ins ∧ OrdersOk .output ctx.outs ∧ ∀ k, SlotCase ctx k := by
  unfold Order.main at h
  split at h
  · simp [throw, throwThe, MonadExceptOf.throw, bind, Except.bind] at h
  · simp only [bind_ok] at h
    obtain ⟨a1, h1, a2, h2, h3⟩ := h
    obtain ⟨x1, d1, m1, u1, k1, ko1, km1⟩ := orderFold_ok _ _ _ h1
    obtain ⟨x2, d2, m2, u2, k2, ko2, km2⟩ := orderFold_ok _ _ _ h2
    have e1 : a2.inp = a1.inp := x2 .input (by decide)
    have e2 : ∀ k, a1.out k = Slot.empty := fun k => by
      have := x1 .output (by decide); exact congrFun this k
    have D1 : ∀ k d, (a2.inp k).data = some d ↔ Ord .input ctx.ins k d := by
      intro k d; rw [e1]; have := d1 k d; simpa [Acc.get, Slot.empty] using this
    have M1 : ∀ k, (a2.inp k).hasMaster = true ↔ Mst .input ctx.ins k := by
      intro k; rw [e1]; have := m1 k; simpa [Acc.get, Slot.empty] using this
    have D2 : ∀ k d, (a2.out k).data = some d ↔ Ord .output ctx.outs k d := by
      intro k d; have := d2 k d; simpa [Acc.get, e2 k, Slot.empty] using this
    have M2 : ∀ k, (a2.out k).hasMaster = true ↔ Mst .output ctx.outs k := by
      intro k; have := m2 k; simpa [Acc.get, e2 k, Slot.empty] using this
    refine ⟨?_, ?_, ?_⟩
    · intro e he hl
      obtain ⟨a, k, d, hx, _, hu⟩ := u1 e he hl
      exact ⟨a, k, d, hx, hu⟩
    · intro e he hl
      obtain ⟨a, k, d, hx, _, hu⟩ := u2 e he hl
      exact ⟨a, k, d, hx, hu⟩
    · intro k
      by_cases hk : k ∈ a2.keys
      · have hs := forM_ok h3 k (mem_sortKeys.mpr hk)
        have nI : (a2.inp k).data = none → ∀ d, ¬ Ord .input ctx.ins k d := by
          intro hn d ho; rw [(D1 k d).mpr ho] at hn; cases hn
        have nO : (a2.out k).data = none → ∀ d, ¬ Ord .output ctx.outs k d := by
          intro hn d ho; rw [(D2 k d).mpr ho] at hn; cases hn
        have fI : (a2.inp k).hasMaster = false → ¬ Mst .input ctx.ins k := by
          intro hn hm; rw [(M1 k).mpr hm] at hn; cases hn
        have fO : (a2.out k).hasMaster = false → ¬ Mst .output ctx.outs k := by
          intro hn hm; rw [(M2 k).mpr hm] at hn; cases hn
        rcases checkSlot_ok hs with ⟨a, b, ⟨d, c⟩, e⟩ | ⟨⟨d, a⟩, b, c, e⟩ | ⟨di, dd, a, b, c, e, f⟩
        · exact Or.inr (Or.inl ⟨nI a, fI b, ⟨d, (D2 k d).mp c⟩, (M2 k).mp e⟩)
        · exact Or.inr (Or.inr (Or.inl ⟨⟨d, (D1 k d).mp a⟩, (M1 k).mp b, nO c, fO e⟩))
        · exact Or.inr (Or.inr (Or.inr ⟨di, dd, (D1 k di).mp a, (D2 k dd).mp c, f, fI b, fO e⟩))
      · refine Or.inl ⟨?_, ?_, ?_, ?_⟩
        · intro d ho; exact hk (k2 k (ko1 k d ho))
        · intro hm; exact hk (k2 k (km1 k hm))
        · intro d ho; exact hk (ko2 k d ho)
        · intro hm; exact hk (km2 k hm)

end Ickb
