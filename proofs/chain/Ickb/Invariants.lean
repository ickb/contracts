import Ickb.Pool
/-
Chain bookkeeping every later proof uses: where live cells come from, that out points are
never reused, that spent cells stay spent, and that every committed transaction was valid.
-/
namespace Ickb

set_option linter.unusedVariables false

theorem nodup_map_inj {α β : Type} {f : α → β} : ∀ {l : List α}, (l.map f).Nodup →
    ∀ {a b : α}, a ∈ l → b ∈ l → f a = f b → a = b
  | [], _, _, _, ha, _, _ => by simp at ha
  | x :: l, h, a, b, ha, hb, hab => by
    rw [List.map_cons, List.nodup_cons] at h
    rcases List.mem_cons.mp ha with ha | ha <;> rcases List.mem_cons.mp hb with hb | hb
    · rw [ha, hb]
    · exact absurd (List.mem_map.mpr ⟨b, hb, by rw [← hab, ha]⟩) h.1
    · exact absurd (List.mem_map.mpr ⟨a, ha, by rw [hab, hb]⟩) h.1
    · exact nodup_map_inj h.2 ha hb hab

theorem mkOuts_ops_nodup (h : Bytes) (hdr : Header) (outs : List Cell) :
    ((mkOuts h hdr outs).map (·.op)).Nodup := by
  have : (mkOuts h hdr outs).map (·.op) = (List.range outs.length).map (fun i => (⟨h, i⟩ : OutPoint)) := by
    unfold mkOuts
    rw [List.map_map]
    have : ((fun e : Entry => e.op) ∘ fun p : Cell × Nat => (⟨⟨h, p.2⟩, p.1, hdr⟩ : Entry))
        = (fun i => (⟨h, i⟩ : OutPoint)) ∘ Prod.snd := rfl
    rw [this, ← List.map_map, List.zipIdx_map_snd, List.range_eq_range']
  rw [this]
  refine List.Pairwise.map _ ?_ List.nodup_range
  intro a b hab hop
  exact hab (by simpa using hop)

/-- The history is well ordered: hashes are unique and every input was created earlier. -/
def HistOk : List Committed → Prop
  | [] => True
  | c :: h => HistOk h ∧ c.tx.hash ∉ h.map (·.tx.hash) ∧ ∀ e ∈ c.tx.inputs, ∃ c' ∈ h, e ∈ c'.outs

theorem HistOk.hashes : ∀ {h : List Committed}, HistOk h → (h.map (·.tx.hash)).Nodup
  | [], _ => by simp
  | c :: h, ok => by
    rw [List.map_cons, List.nodup_cons]
    exact ⟨ok.2.1, HistOk.hashes ok.1⟩

theorem HistOk.inProv : ∀ {h : List Committed}, HistOk h → ∀ c ∈ h, ∀ e ∈ c.tx.inputs,
    ∃ c' ∈ h, e ∈ c'.outs
  | [], _, c, hc, _, _ => by simp at hc
  | x :: h, ok, c, hc, e, he => by
    rcases List.mem_cons.mp hc with rfl | hc
    · obtain ⟨c', hc', h'⟩ := ok.2.2 e he
      exact ⟨c', List.mem_cons_of_mem _ hc', h'⟩
    · obtain ⟨c', hc', h'⟩ := HistOk.inProv ok.1 c hc e he
      exact ⟨c', List.mem_cons_of_mem _ hc', h'⟩

theorem outs_tx {c : Committed} {e : Entry} (h : e ∈ c.outs) : e.op.tx = c.tx.hash :=
  (mem_mkOuts.mp h).2.1

/-- An out point names one cell of one committed transaction. -/
theorem entry_unique {h : List Committed} (ok : HistOk h) {c1 c2 : Committed} {e1 e2 : Entry}
    (h1 : c1 ∈ h) (h2 : c2 ∈ h) (m1 : e1 ∈ c1.outs) (m2 : e2 ∈ c2.outs) (hop : e1.op = e2.op) :
    c1 = c2 ∧ e1 = e2 := by
  have hc : c1 = c2 := nodup_map_inj ok.hashes h1 h2 (by rw [← outs_tx m1, ← outs_tx m2, hop])
  subst hc
  refine ⟨rfl, ?_⟩
  obtain ⟨a1, b1, d1⟩ := mem_mkOuts.mp m1
  obtain ⟨a2, b2, d2⟩ := mem_mkOuts.mp m2
  rw [hop, a2] at a1
  obtain ⟨op1, cell1, hdr1⟩ := e1
  obtain ⟨op2, cell2, hdr2⟩ := e2
  simp_all

/-- Invariants of every reachable state. -/
structure Inv (ext : Ext) (s : State) : Prop where
  hist : HistOk s.hist
  prov : ∀ e ∈ s.live, ∃ c ∈ s.hist, e ∈ c.outs
  ops : (s.live.map (·.op)).Nodup
  spent : ∀ c ∈ s.hist, ∀ e ∈ c.tx.inputs, e ∉ s.live
  valid : ∀ c ∈ s.hist, ∃ s0, Valid ext s0 c.tx ∧ s0.cur = c.hdr
  ar : Logic.GENESIS_AR ≤ s.cur.ar ∧ s.cur.ar < U64
  arHist : ∀ c ∈ s.hist, Logic.GENESIS_AR ≤ c.hdr.ar ∧ c.hdr.ar < U64 ∧ c.hdr.number ≤ s.cur.number

theorem Inv.init (ext : Ext) : Inv ext State.init := by
  refine ⟨trivial, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;> simp [State.init, Logic.GENESIS_AR, U64]

theorem Inv.step {ext : Ext} {s s' : State} (inv : Inv ext s) (h : Step ext s s') : Inv ext s' := by
  cases h with
  | block ar h1 h2 =>
    refine ⟨inv.hist, inv.prov, inv.ops, inv.spent, inv.valid, ⟨Nat.le_trans inv.ar.1 h1, h2⟩, ?_⟩
    intro c hc
    obtain ⟨a, b, d⟩ := inv.arHist c hc
    exact ⟨a, b, Nat.le_succ_of_le d⟩
  | tx t rest v perm =>
    have sub : ∀ e, e ∈ t.inputs → e ∈ s.live := fun e he => perm.mem_iff.mpr (by simp [he])
    have subr : ∀ e, e ∈ rest → e ∈ s.live := fun e he => perm.mem_iff.mpr (by simp [he])
    have nd : ((t.inputs ++ rest).map (·.op)).Nodup := (perm.map _).nodup inv.ops
    rw [List.map_append, List.nodup_append] at nd
    obtain ⟨_, ndr, disj⟩ := nd
    have oldhash : ∀ e, e ∈ s.live → e.op.tx ∈ s.hist.map (·.tx.hash) := by
      intro e he
      obtain ⟨c, hc, m⟩ := inv.prov e he
      exact List.mem_map.mpr ⟨c, hc, (outs_tx m).symm⟩
    have newhash : ∀ e, e ∈ mkOuts t.hash s.cur t.outputs → e.op.tx = t.hash :=
      fun e he => (mem_mkOuts.mp he).2.1
    refine ⟨⟨inv.hist, v.fresh, ?_⟩, ?_, ?_, ?_, ?_, inv.ar, ?_⟩
    · intro e he; exact inv.prov e (sub e he)
    · intro e he
      rcases List.mem_append.mp he with he | he
      · obtain ⟨c, hc, m⟩ := inv.prov e (subr e he)
        exact ⟨c, List.mem_cons_of_mem _ hc, m⟩
      · exact ⟨⟨t, s.cur⟩, List.mem_cons_self, he⟩
    · show ((rest ++ mkOuts t.hash s.cur t.outputs).map (·.op)).Nodup
      rw [List.map_append, List.nodup_append]
      refine ⟨ndr, mkOuts_ops_nodup _ _ _, ?_⟩
      intro a ha b hb hab
      obtain ⟨e1, he1, rfl⟩ := List.mem_map.mp ha
      obtain ⟨e2, he2, rfl⟩ := List.mem_map.mp hb
      have := oldhash e1 (subr e1 he1)
      rw [hab, newhash e2 he2] at this
      exact v.fresh this
    · intro c hc e he hl
      have hold : e.op.tx ∈ s.hist.map (·.tx.hash) := by
        rcases List.mem_cons.mp hc with rfl | hc
        · exact oldhash e (sub e he)
        · obtain ⟨c', hc', m⟩ := inv.hist.inProv c hc e he
          exact List.mem_map.mpr ⟨c', hc', (outs_tx m).symm⟩
      rcases List.mem_append.mp hl with hl | hl
      · rcases List.mem_cons.mp hc with rfl | hc
        · exact disj e.op (List.mem_map.mpr ⟨e, he, rfl⟩) e.op (List.mem_map.mpr ⟨e, hl, rfl⟩) rfl
        · exact inv.spent c hc e he (subr e hl)
      · rw [newhash e hl] at hold
        exact v.fresh hold
    · intro c hc
      rcases List.mem_cons.mp hc with rfl | hc
      · exact ⟨s, v, rfl⟩
      · exact inv.valid c hc
    · intro c hc
      rcases List.mem_cons.mp hc with rfl | hc
      · exact ⟨inv.ar.1, inv.ar.2, Nat.le_refl _⟩
      · exact inv.arHist c hc

theorem Reachable.inv {ext : Ext} {s : State} (h : Reachable ext s) : Inv ext s := by
  induction h with
  | init => exact Inv.init ext
  | step _ st ih => exact ih.step st

/-- A live cell is determined by its out point. -/
theorem Inv.live_unique {ext : Ext} {s : State} (inv : Inv ext s) {e1 e2 : Entry}
    (h1 : e1 ∈ s.live) (h2 : e2 ∈ s.live) (hop : e1.op = e2.op) : e1 = e2 :=
  nodup_map_inj inv.ops h1 h2 hop

/-- A cell created by an earlier transaction is not an output of a new one. -/
theorem Inv.old_not_new {ext : Ext} {s : State} (inv : Inv ext s) {t : Tx} (v : Valid ext s t)
    {c : Committed} (hc : c ∈ s.hist) {x : Entry} (hx : x ∈ c.outs) :
    x ∉ mkOuts t.hash s.cur t.outputs := by
  intro hn
  have h1 : x.op.tx = t.hash := (mem_mkOuts.mp hn).2.1
  have h2 : x.op.tx ∈ s.hist.map (·.tx.hash) := List.mem_map.mpr ⟨c, hc, (outs_tx hx).symm⟩
  rw [h1] at h2
  exact v.fresh h2

/-- After a transaction, the live cells are the old ones it did not spend plus its outputs. -/
theorem Inv.apply_mem {ext : Ext} {s : State} (inv : Inv ext s) {t : Tx} {rest : List Entry}
    (perm : s.live.Perm (t.inputs ++ rest)) (x : Entry) :
    x ∈ (s.apply t rest).live ↔ (x ∈ s.live ∧ x ∉ t.inputs) ∨ x ∈ mkOuts t.hash s.cur t.outputs := by
  have nd : ((t.inputs ++ rest).map (·.op)).Nodup := (perm.map _).nodup inv.ops
  rw [List.map_append, List.nodup_append] at nd
  obtain ⟨_, _, disj⟩ := nd
  simp only [State.apply, List.mem_append]
  constructor
  · rintro (h | h)
    · refine Or.inl ⟨perm.mem_iff.mpr (by simp [h]), fun hi => ?_⟩
      exact disj x.op (List.mem_map.mpr ⟨x, hi, rfl⟩) x.op (List.mem_map.mpr ⟨x, h, rfl⟩) rfl
    · exact Or.inr h
  · rintro (⟨h, hn⟩ | h)
    · have := perm.mem_iff.mp h
      simp only [List.mem_append] at this
      rcases this with a | a
      · exact absurd a hn
      · exact Or.inl a
    · exact Or.inr h

theorem Inv.inputs_live {s : State} {t : Tx} {rest : List Entry}
    (perm : s.live.Perm (t.inputs ++ rest)) {x : Entry} (hx : x ∈ t.inputs) : x ∈ s.live :=
  perm.mem_iff.mpr (by simp [hx])

/-- An output index fits `u32`, so `index as u32` is the index. -/
theorem Inv.out_index {ext : Ext} {s : State} (inv : Inv ext s) {c : Committed} (hc : c ∈ s.hist)
    {x : Entry} (hx : x ∈ c.outs) : x.op.index % 4294967296 = x.op.index := by
  obtain ⟨s0, v, _⟩ := inv.valid c hc
  have h1 := (mem_mkOuts.mp hx).1
  obtain ⟨hlt, _⟩ := List.getElem?_eq_some_iff.mp h1
  exact Nat.mod_eq_of_lt (Nat.lt_trans hlt v.nOut)

end Ickb
