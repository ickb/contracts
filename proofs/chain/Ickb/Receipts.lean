import Ickb.Invariants
/-
Receipts: every live receipt was created beside the deposits it counts, within the bounds.
-/
namespace Ickb

open Logic

theorem le_sumBy {α : Type} (f : α → Nat) : ∀ {l : List α} {a : α}, a ∈ l → f a ≤ sumBy f l
  | [], _, h => by simp at h
  | x :: l, a, h => by
    simp only [sumBy_cons]
    rcases List.mem_cons.mp h with h | h
    · rw [h]; omega
    · have := le_sumBy f h; omega

theorem sumBy_ne_zero {α : Type} (f : α → Nat) : ∀ {l : List α}, sumBy f l ≠ 0 → ∃ a ∈ l, f a ≠ 0
  | [], h => by simp at h
  | x :: l, h => by
    simp only [sumBy_cons] at h
    by_cases hx : f x = 0
    · obtain ⟨a, ha, h'⟩ := sumBy_ne_zero f (l := l) (by omega)
      exact ⟨a, List.mem_cons_of_mem _ ha, h'⟩
    · exact ⟨x, List.mem_cons_self, hx⟩

/-- A committed transaction with an output typed by iCKB Logic passed `check_output`. -/
theorem committed_receipt_rule {ext : Ext} {s : State} (inv : Inv ext s) {c : Committed}
    (hc : c ∈ s.hist) {r : Entry} (hr : r ∈ c.outs) (ht : r.cell.type = some logicScript) :
    (∀ k, cntDep k c.outs = cntRec k c.outs) ∧ (∀ e ∈ c.outs, OutCellOk e) := by
  obtain ⟨s0, v, hcur⟩ := inv.valid c hc
  have hruns : runs logicScript c.tx := Or.inr (Or.inr ⟨r.cell, mkOuts_cell hr, ht⟩)
  have := (logic_facts (v.logic logicScript rfl rfl hruns)).2
  simpa [Tx.ctx, hcur, Committed.outs] using this

/-- **Receipts.** A live receipt for `q` deposits of amount `a` sits in the outputs of a
committed transaction `c` in which: the receipts of amount `a` count, together, exactly the
deposits of unused capacity `a` created by `c`; `q ≥ 1`; `1,000 CKB ≤ a ≤ 1,000,000 CKB`;
every deposit `c` created is within those bounds; and every output of `c`, so the receipt
and its deposits, lies in the same block. -/
theorem receipt_matches_deposits {ext : Ext} {s : State} (h : Reachable ext s) {r : Entry}
    (hr : r ∈ s.live) (ht : r.cell.type = some logicScript) :
    ∃ c ∈ s.hist, r ∈ c.outs
      ∧ (∀ e ∈ c.outs, e.hdr = c.hdr)
      ∧ (∀ k, cntDep k c.outs = cntRec k c.outs)
      ∧ 12 ≤ r.cell.data.length
      ∧ 1 ≤ leNat (r.cell.data.take 4)
      ∧ leNat (r.cell.data.take 4) ≤ cntDep (leNat ((r.cell.data.drop 4).take 8)) c.outs
      ∧ MIN_DEPOSIT ≤ leNat ((r.cell.data.drop 4).take 8)
      ∧ leNat ((r.cell.data.drop 4).take 8) ≤ MAX_DEPOSIT
      ∧ (∀ d ∈ c.outs, isDeposit d.cell → d.cell.occupied ≤ d.cell.capacity
          ∧ MIN_DEPOSIT ≤ d.cell.capacity - d.cell.occupied
          ∧ d.cell.capacity - d.cell.occupied ≤ MAX_DEPOSIT) := by
  have inv := h.inv
  obtain ⟨c, hc, m⟩ := inv.prov r hr
  obtain ⟨cnt, ok⟩ := committed_receipt_rule inv hc m ht
  obtain ⟨hlen, hq, _⟩ := (ok r m).2.1 ht
  have hle : leNat (r.cell.data.take 4) ≤ cntRec (leNat ((r.cell.data.drop 4).take 8)) c.outs := by
    have := le_sumBy (fun e => if e.cell.type = some logicScript ∧ 12 ≤ e.cell.data.length
      ∧ leNat ((e.cell.data.drop 4).take 8) = leNat ((r.cell.data.drop 4).take 8)
      then leNat (e.cell.data.take 4) else 0) m
    simpa [ht, hlen, cntRec] using this
  rw [← cnt] at hle
  have hne : cntDep (leNat ((r.cell.data.drop 4).take 8)) c.outs ≠ 0 := by omega
  obtain ⟨d, hd, hd'⟩ := sumBy_ne_zero _ hne
  have hdep : isDeposit d.cell ∧ d.cell.capacity - d.cell.occupied = leNat ((r.cell.data.drop 4).take 8) := by
    by_cases x : isDeposit d.cell ∧ d.cell.capacity - d.cell.occupied = leNat ((r.cell.data.drop 4).take 8)
    · exact x
    · simp [x] at hd'
  obtain ⟨_, lo, hi⟩ := (ok d hd).1 hdep.1
  refine ⟨c, hc, m, fun e he => (mem_mkOuts.mp he).2.2, cnt, hlen, by omega, hle, by omega, by omega, ?_⟩
  intro d hd hdep
  exact (ok d hd).1 hdep

end Ickb
