import Ickb.OwnedFacts
/-
Owned Owner pairs over chain states: which one-to-one statement holds, and which does not.
-/
namespace Ickb

open Owned

/-- An owner cell `o` and an owned cell `e` created by one committed transaction, with `o`
pointing to `e`. Owned Owner ran in that transaction: `o` carries it as its type. -/
def Pair (hist : List Committed) (o e : Entry) : Prop :=
  ∃ c ∈ hist, o ∈ c.outs ∧ e ∈ c.outs ∧ o.cell.type = some ownedScript
    ∧ e.cell.lock = ownedScript ∧ ownerKey .input o = mpOf .input e

/-- Owned Owner ran in a committed transaction that has it among its scripts. -/
theorem committed_owned {ext : Ext} {s : State} (inv : Inv ext s) {c : Committed} (hc : c ∈ s.hist)
    (hr : runs ownedScript c.tx) :
    checkSource ownedScript .input c.tx.inputs = .ok ()
      ∧ checkSource ownedScript .output c.outs = .ok () := by
  obtain ⟨s0, v, hcur⟩ := inv.valid c hc
  have := owned_facts (v.owned ownedScript rfl rfl hr)
  simpa [Tx.ctx, hcur, Committed.outs] using this

theorem key_out_iff {ext : Ext} {s : State} (inv : Inv ext s) {c : Committed} (hc : c ∈ s.hist)
    {o e : Entry} (ho : o ∈ c.outs) (he : e ∈ c.outs) :
    ownerKey .output o = mpOf .output e ↔ ownerKey .input o = mpOf .input e := by
  have io := inv.out_index hc ho
  have ie := inv.out_index hc he
  have to := outs_tx ho
  have te := outs_tx he
  simp only [ownerKey, mpOf, io, ie, to, te, Prod.mk.injEq, true_and]

theorem key_out_iff' {ext : Ext} {s : State} (inv : Inv ext s) {c : Committed} (hc : c ∈ s.hist)
    {o1 o2 : Entry} (h1 : o1 ∈ c.outs) (h2 : o2 ∈ c.outs) :
    ownerKey .output o1 = ownerKey .output o2 ↔ ownerKey .input o1 = ownerKey .input o2 := by
  have i1 := inv.out_index hc h1
  have i2 := inv.out_index hc h2
  have t1 := outs_tx h1
  have t2 := outs_tx h2
  simp only [ownerKey, mpOf, i1, i2, t1, t2, Prod.mk.injEq, true_and]

/-- An owned cell has one owner cell only. -/
theorem Pair.owner_unique {ext : Ext} {s : State} (inv : Inv ext s) {o1 o2 e : Entry}
    (p1 : Pair s.hist o1 e) (p2 : Pair s.hist o2 e) : o1 = o2 := by
  obtain ⟨c1, hc1, ho1, he1, t1, _, k1⟩ := p1
  obtain ⟨c2, hc2, ho2, he2, t2, _, k2⟩ := p2
  obtain ⟨rfl, _⟩ := entry_unique inv.hist hc1 hc2 he1 he2 rfl
  have hr : runs ownedScript c1.tx := Or.inr (Or.inr ⟨o1.cell, mkOuts_cell ho1, t1⟩)
  obtain ⟨_, cs⟩ := committed_owned inv hc1 hr
  exact Ickb.owner_unique cs ho1 ho2 t1 t2 ((key_out_iff' inv hc1 ho1 ho2).mpr (by rw [k1, k2]))

/-- An owner cell has one owned cell only. -/
theorem Pair.owned_unique {ext : Ext} {s : State} (inv : Inv ext s) {o e1 e2 : Entry}
    (p1 : Pair s.hist o e1) (p2 : Pair s.hist o e2) : e1 = e2 := by
  obtain ⟨c1, hc1, _, he1, _, _, k1⟩ := p1
  obtain ⟨c2, hc2, _, he2, _, _, k2⟩ := p2
  have : e1.op = e2.op := by
    have := k1.symm.trans k2
    simp only [mpOf, Prod.mk.injEq, Option.some.injEq, Int.natCast_inj] at this
    obtain ⟨⟨_, _⟩, _, _⟩ := e1
    obtain ⟨⟨_, _⟩, _, _⟩ := e2
    simp_all
  exact (entry_unique inv.hist hc1 hc2 he1 he2 this).2

/-- Spending a cell locked by Owned Owner takes an owner cell created beside it, pointing
to it, in the same transaction. -/
theorem spend_owned_needs_owner {ext : Ext} {s : State} (inv : Inv ext s) {t : Tx}
    {rest : List Entry} (v : Valid ext s t) (perm : s.live.Perm (t.inputs ++ rest))
    {e : Entry} (he : e ∈ t.inputs) (hl : e.cell.lock = ownedScript) :
    ∃ o ∈ t.inputs, Pair s.hist o e := by
  have hr : runs ownedScript t := Or.inl ⟨e, he, hl⟩
  obtain ⟨cs, _⟩ := owned_facts (v.owned ownedScript rfl rfl hr)
  obtain ⟨o, ho, ht, hk⟩ := owned_has_owner cs he hl
  obtain ⟨co, hco, mo⟩ := inv.prov o (Inv.inputs_live perm ho)
  obtain ⟨ce, hce, me⟩ := inv.prov e (Inv.inputs_live perm he)
  have htx : o.op.tx = e.op.tx := by
    have := hk
    simp only [ownerKey, mpOf, Prod.mk.injEq, Option.some.injEq] at this
    exact this.1
  have hc : co = ce := nodup_map_inj inv.hist.hashes hco hce (by rw [← outs_tx mo, ← outs_tx me, htx])
  subst hc
  exact ⟨o, ho, co, hco, mo, me, ht, hl, hk⟩

/-- Spending an owner cell takes its owned cell in the same transaction. -/
theorem spend_owner_needs_owned {ext : Ext} {s : State} (inv : Inv ext s) {t : Tx}
    {rest : List Entry} (v : Valid ext s t) (perm : s.live.Perm (t.inputs ++ rest))
    {o e : Entry} (p : Pair s.hist o e) (ho : o ∈ t.inputs) : e ∈ t.inputs := by
  obtain ⟨c, hc, mo, me, ht, hl, hk⟩ := p
  have hr : runs ownedScript t := Or.inr (Or.inl ⟨o, ho, ht⟩)
  obtain ⟨cs, _⟩ := owned_facts (v.owned ownedScript rfl rfl hr)
  obtain ⟨e', he', _, hk'⟩ := owner_has_owned cs ho ht
  obtain ⟨c', hc', me'⟩ := inv.prov e' (Inv.inputs_live perm he')
  have : e'.op = e.op := by
    have := hk'.trans hk
    simp only [mpOf, Prod.mk.injEq, Option.some.injEq, Int.natCast_inj] at this
    obtain ⟨⟨_, _⟩, _, _⟩ := e'
    obtain ⟨⟨_, _⟩, _, _⟩ := e
    simp_all
  rw [← (entry_unique inv.hist hc' hc me' me this).2]
  exact he'

/-- **Pairs, claimed only together.** A transaction that spends either cell of a pair
spends both, and so runs the lock of the owner cell: whoever cannot unlock the owner cell
can spend neither. -/
theorem pair_spent_together {ext : Ext} {s : State} (h : Reachable ext s) {t : Tx}
    {rest : List Entry} (v : Valid ext s t) (perm : s.live.Perm (t.inputs ++ rest))
    {o e : Entry} (p : Pair s.hist o e) (hsp : o ∈ t.inputs ∨ e ∈ t.inputs) :
    o ∈ t.inputs ∧ e ∈ t.inputs ∧ (¬ Modeled .lock o.cell.lock → ext .lock o.cell.lock t) := by
  have inv := h.inv
  have ho : o ∈ t.inputs := by
    rcases hsp with ho | he
    · exact ho
    · have hl : e.cell.lock = ownedScript := by
        obtain ⟨_, _, _, _, _, hl, _⟩ := p
        exact hl
      obtain ⟨o', ho', p'⟩ := spend_owned_needs_owner inv v perm he hl
      rw [Pair.owner_unique inv p p']
      exact ho'
  exact ⟨ho, spend_owner_needs_owned inv v perm p ho, v.extLock o ho⟩

/-- **Pairs, in lockstep.** On every reachable chain the two cells of a pair are live
together or spent together. -/
theorem pair_lockstep {ext : Ext} {s : State} (h : Reachable ext s) :
    ∀ {o e : Entry}, Pair s.hist o e → (o ∈ s.live ↔ e ∈ s.live) := by
  induction h with
  | init => intro o e p; obtain ⟨c, hc, _⟩ := p; simp [State.init] at hc
  | @step s s' hs st ih =>
    intro o e p
    have inv := hs.inv
    cases st with
    | block ar _ _ => exact ih p
    | tx t rest v perm =>
      obtain ⟨c, hc, mo, me, r⟩ := p
      rw [inv.apply_mem perm, inv.apply_mem perm]
      rcases List.mem_cons.mp hc with rfl | hc
      · exact ⟨fun _ => Or.inr me, fun _ => Or.inr mo⟩
      · have p' : Pair s.hist o e := ⟨c, hc, mo, me, r⟩
        have no := inv.old_not_new v hc mo
        have ne := inv.old_not_new v hc me
        have hiff := ih p'
        constructor
        · rintro (⟨hl, hn⟩ | hx)
          · exact Or.inl ⟨hiff.mp hl, fun hi => hn (pair_spent_together hs v perm p' (Or.inr hi)).1⟩
          · exact absurd hx no
        · rintro (⟨hl, hn⟩ | hx)
          · exact Or.inl ⟨hiff.mpr hl, fun hi => hn (pair_spent_together hs v perm p' (Or.inl hi)).2.1⟩
          · exact absurd hx ne

/-- **Pairs, the one-to-one statement that holds.** Every live owner cell has exactly
one owned cell: a live NervosDAO withdrawal request created beside it. -/
theorem owner_has_pair {ext : Ext} {s : State} (h : Reachable ext s) {o : Entry}
    (ho : o ∈ s.live) (ht : o.cell.type = some ownedScript) :
    ∃ e, Pair s.hist o e ∧ e ∈ s.live ∧ e.cell.type = some daoScript
      ∧ isWithdrawalRequestData e.cell.data = true ∧ o.cell.lock ≠ ownedScript
      ∧ 4 ≤ o.cell.data.length ∧ ∀ e', Pair s.hist o e' → e' = e := by
  have inv := h.inv
  obtain ⟨c, hc, mo⟩ := inv.prov o ho
  have hr : runs ownedScript c.tx := Or.inr (Or.inr ⟨o.cell, mkOuts_cell mo, ht⟩)
  obtain ⟨_, cs⟩ := committed_owned inv hc hr
  obtain ⟨e, me, hl, hk⟩ := owner_has_owned cs mo ht
  obtain ⟨_, ok⟩ := checkSource_ok cs
  have p : Pair s.hist o e := ⟨c, hc, mo, me, ht, hl, ((key_out_iff inv hc mo me).mp hk.symm)⟩
  obtain ⟨hty, hd⟩ := (ok e me).1 hl
  obtain ⟨hol, hlen⟩ := (ok o mo).2 ht
  exact ⟨e, p, (pair_lockstep h p).mp ho, hty, hd, hol, hlen, fun e' p' => Pair.owned_unique inv p' p⟩

/-- A cell locked by Owned Owner with no owner cell: created without the script running. -/
def Orphan (hist : List Committed) (e : Entry) : Prop := ¬ ∃ o, Pair hist o e

/-- **Pairs, look-alikes.** A live cell locked by Owned Owner either has its live owner
cell, or was created without the script running and has none. -/
theorem owned_paired_or_orphan {ext : Ext} {s : State} (h : Reachable ext s) {e : Entry}
    (he : e ∈ s.live) :
    (∃ o ∈ s.live, Pair s.hist o e) ∨ Orphan s.hist e := by
  by_cases x : ∃ o, Pair s.hist o e
  · obtain ⟨o, p⟩ := x
    exact Or.inl ⟨o, (pair_lockstep h p).mpr he, p⟩
  · exact Or.inr x

/-- An orphan was created by a transaction in which Owned Owner did not run. -/
theorem orphan_created_without_script {ext : Ext} {s : State} (h : Reachable ext s) {e : Entry}
    (he : e ∈ s.live) (hl : e.cell.lock = ownedScript) (orph : Orphan s.hist e) :
    ∃ c ∈ s.hist, e ∈ c.outs ∧ ¬ runs ownedScript c.tx := by
  have inv := h.inv
  obtain ⟨c, hc, me⟩ := inv.prov e he
  refine ⟨c, hc, me, fun hr => orph ?_⟩
  obtain ⟨_, cs⟩ := committed_owned inv hc hr
  obtain ⟨o, mo, ht, hk⟩ := owned_has_owner cs me hl
  exact ⟨o, c, hc, mo, me, ht, hl, (key_out_iff inv hc mo me).mp hk⟩

/-- An orphan can never be spent, and never gains an owner cell: it stays live for good. -/
theorem orphan_stuck {ext : Ext} {s s' : State} (h : Reachable ext s) (st : Step ext s s')
    {e : Entry} (he : e ∈ s.live) (hl : e.cell.lock = ownedScript) (orph : Orphan s.hist e) :
    e ∈ s'.live ∧ Orphan s'.hist e := by
  have inv := h.inv
  cases st with
  | block ar _ _ => exact ⟨he, orph⟩
  | tx t rest v perm =>
    constructor
    · rw [inv.apply_mem perm]
      refine Or.inl ⟨he, fun hi => ?_⟩
      obtain ⟨o, _, p⟩ := spend_owned_needs_owner inv v perm hi hl
      exact orph ⟨o, p⟩
    · rintro ⟨o, c, hc, mo, me, r⟩
      rcases List.mem_cons.mp hc with rfl | hc
      · obtain ⟨c0, hc0, m0⟩ := inv.prov e he
        exact inv.old_not_new v hc0 m0 me
      · exact orph ⟨o, c, hc, mo, me, r⟩

/-- **Pairs, no third-party harm.** A transaction that does not spend the owner cell
leaves both cells of the pair live. -/
theorem pair_persists {ext : Ext} {s : State} (h : Reachable ext s) {t : Tx} {rest : List Entry}
    (v : Valid ext s t) (perm : s.live.Perm (t.inputs ++ rest)) {o e : Entry}
    (p : Pair s.hist o e) (ho : o ∈ s.live) (hn : o ∉ t.inputs) :
    o ∈ (s.apply t rest).live ∧ e ∈ (s.apply t rest).live := by
  have inv := h.inv
  rw [inv.apply_mem perm, inv.apply_mem perm]
  exact ⟨Or.inl ⟨ho, hn⟩, Or.inl ⟨(pair_lockstep h p).mp ho,
    fun hi => hn (pair_spent_together h v perm p (Or.inr hi)).1⟩⟩

end Ickb
