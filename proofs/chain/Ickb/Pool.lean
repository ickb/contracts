import Ickb.LogicFacts
/-
The pool: on every reachable chain, iCKB supply plus the value of live receipts is at most
the value of live pool deposits. Covers transactions where iCKB Logic does not run.
-/
namespace Ickb

open Logic

theorem mem_mkOuts {h : Bytes} {hdr : Header} {outs : List Cell} {e : Entry} :
    e ∈ mkOuts h hdr outs ↔ outs[e.op.index]? = some e.cell ∧ e.op.tx = h ∧ e.hdr = hdr := by
  unfold mkOuts
  simp only [List.mem_map, Prod.exists, List.mk_mem_zipIdx_iff_getElem?]
  constructor
  · rintro ⟨c, i, hc, rfl⟩
    exact ⟨hc, rfl, rfl⟩
  · rintro ⟨hc, ht, hh⟩
    refine ⟨e.cell, e.op.index, hc, ?_⟩
    obtain ⟨⟨tx, idx⟩, cell, hdr'⟩ := e
    simp_all

theorem mkOuts_cell {h : Bytes} {hdr : Header} {outs : List Cell} {e : Entry}
    (he : e ∈ mkOuts h hdr outs) : e.cell ∈ outs :=
  List.mem_of_getElem? (mem_mkOuts.mp he).1

theorem sumGroup_group : ∀ (l : List Entry) (s : Nat),
    Xudt.sumGroup (Xudt.group l) = some s → s = sumBy udtOf l
  | [], s, h => by simp [Xudt.group, Xudt.sumGroup] at h; simp [h]
  | e :: l, s, h => by
    unfold Xudt.group at h
    rw [List.filter_cons] at h
    by_cases ht : e.cell.type = some xudtScript
    · simp only [ht, beq_self_eq_true, ite_true] at h
      unfold Xudt.sumGroup at h
      split at h
      · simp at h
      · rename_i hlen
        split at h
        · simp at h
        · rename_i s' hs'
          have ih := sumGroup_group l s' hs'
          split at h
          · simp at h
            simp only [sumBy_cons, udtOf, ht, true_and]
            have : 16 ≤ e.cell.data.length := by omega
            simp [this]; omega
          · simp at h
    · have hb : (e.cell.type == some xudtScript) = false := by simp [ht]
      simp only [hb] at h
      have ih := sumGroup_group l s h
      simp [udtOf, ht, ih]

/-- Outside owner mode the xUDT keeps or burns supply. -/
theorem xudt_no_mint {ctx : Ctx} (hok : Xudt.ok ctx = true) (hown : Xudt.ownerMode ctx = false) :
    sumBy udtOf ctx.outs ≤ sumBy udtOf ctx.ins := by
  unfold Xudt.ok at hok
  simp only [hown] at hok
  cases hi : Xudt.sumGroup (Xudt.group ctx.ins) with
  | none => simp [hi] at hok
  | some i =>
    cases ho : Xudt.sumGroup (Xudt.group ctx.outs) with
    | none => simp [hi, ho] at hok
    | some o =>
      have := sumGroup_group _ _ hi
      have := sumGroup_group _ _ ho
      simp [hi, ho] at hok
      omega

def supply (s : State) : Nat := sumBy udtOf s.live
def receiptsValue (s : State) : Nat := sumBy recOf s.live
def depositsValue (s : State) : Nat := sumBy depOf s.live

theorem step_pool {ext : Ext} {s s' : State} (h : Step ext s s')
    (inv : supply s + receiptsValue s ≤ depositsValue s) :
    supply s' + receiptsValue s' ≤ depositsValue s' := by
  cases h with
  | block ar _ _ => exact inv
  | tx t rest v perm =>
    simp only [supply, receiptsValue, depositsValue, State.apply, sumBy_append] at inv ⊢
    rw [sumBy_perm udtOf perm, sumBy_perm recOf perm, sumBy_perm depOf perm] at inv
    simp only [sumBy_append] at inv
    by_cases hr : runs logicScript t
    · -- iCKB Logic runs: the surplus is unchanged.
      obtain ⟨eq, cnt, _⟩ := logic_facts (v.logic logicScript rfl rfl hr)
      have cr := created_receipts_eq_deposits (l := mkOuts t.hash s.cur t.outputs) (ar := s.cur.ar)
        (fun e he => by rw [(mem_mkOuts.mp he).2.2]) cnt
      simp only [Tx.ctx] at eq
      omega
    · -- iCKB Logic does not run: no deposit spent, no receipt made or spent, no iCKB minted.
      have nolock : ∀ e ∈ t.inputs, e.cell.lock ≠ logicScript :=
        fun e he hl => hr (Or.inl ⟨e, he, hl⟩)
      have notype : ∀ e ∈ t.inputs, e.cell.type ≠ some logicScript :=
        fun e he hl => hr (Or.inr (Or.inl ⟨e, he, hl⟩))
      have nout : ∀ e ∈ mkOuts t.hash s.cur t.outputs, e.cell.type ≠ some logicScript :=
        fun e he hl => hr (Or.inr (Or.inr ⟨e.cell, mkOuts_cell he, hl⟩))
      have d0 : sumBy depOf t.inputs = 0 := sumBy_zero _ (fun e he => by
        simp [depOf, isDeposit, nolock e he])
      have r0 : sumBy recOf t.inputs = 0 := sumBy_zero _ (fun e he => by
        simp [recOf, notype e he])
      have r1 : sumBy recOf (mkOuts t.hash s.cur t.outputs) = 0 := sumBy_zero _ (fun e he => by
        simp [recOf, nout e he])
      have hown : Xudt.ownerMode (t.ctx s.cur) = false := by
        simp only [Xudt.ownerMode, Tx.ctx, Bool.or_eq_false_iff, List.any_eq_false, beq_iff_eq]
        exact ⟨nolock, notype⟩
      have u : sumBy udtOf (mkOuts t.hash s.cur t.outputs) ≤ sumBy udtOf t.inputs := by
        by_cases hx : typeRuns xudtScript t
        · exact xudt_no_mint (v.xudt hx) hown
        · have : sumBy udtOf (mkOuts t.hash s.cur t.outputs) = 0 := sumBy_zero _ (fun e he => by
            have : e.cell.type ≠ some xudtScript :=
              fun hl => hx (Or.inr ⟨e.cell, mkOuts_cell he, hl⟩)
            simp [udtOf, this])
          omega
      omega

/-- **Pool.** iCKB supply + value of live receipts ≤ value of live pool deposits, on
every chain reachable from the empty one, whatever the other scripts do. -/
theorem pool_backed {ext : Ext} {s : State} (h : Reachable ext s) :
    supply s + receiptsValue s ≤ depositsValue s := by
  induction h with
  | init => simp [supply, receiptsValue, depositsValue, State.init]
  | step _ st ih => exact step_pool st ih

/-- When iCKB Logic runs, the surplus `deposits - supply - receipts` is unchanged. -/
theorem step_pool_exact {ext : Ext} {s : State} {t : Tx} {rest : List Entry} (v : Valid ext s t)
    (perm : s.live.Perm (t.inputs ++ rest)) (hr : runs logicScript t) :
    supply (s.apply t rest) + receiptsValue (s.apply t rest) + depositsValue s
      = supply s + receiptsValue s + depositsValue (s.apply t rest) := by
  simp only [supply, receiptsValue, depositsValue, State.apply, sumBy_append]
  rw [sumBy_perm udtOf perm, sumBy_perm recOf perm, sumBy_perm depOf perm]
  simp only [sumBy_append]
  obtain ⟨eq, cnt, _⟩ := logic_facts (v.logic logicScript rfl rfl hr)
  have cr := created_receipts_eq_deposits (l := mkOuts t.hash s.cur t.outputs) (ar := s.cur.ar)
    (fun e he => by rw [(mem_mkOuts.mp he).2.2]) cnt
  simp only [Tx.ctx] at eq
  omega

end Ickb
