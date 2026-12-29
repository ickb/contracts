import Ickb.OrderFacts
/-
Orders: an order that traces to a real mint keeps its info and its value through every
fill, until its own master melts it. What LO-01 leaves out is stated and proved at the end.
-/
namespace Ickb

set_option linter.unusedVariables false

open Order

theorem keyOf_out_none {i j : Int} {data : Bytes} (h : keyOf (none, i) data = (none, j))
    (tx : Bytes) : keyOf (some tx, i) data = (some tx, j) := by
  unfold keyOf at *
  split at h <;> simp_all

theorem keyOf_out_some {i j : Int} {data tx : Bytes} (h : keyOf (none, i) data = (some tx, j))
    (own : MetaPoint) : keyOf own data = (some tx, j) := by
  unfold keyOf at *
  split at h <;> simp_all

theorem mp_out {ext : Ext} {s : State} (inv : Inv ext s) {c : Committed} (hc : c ∈ s.hist)
    {x : Entry} (hx : x ∈ c.outs) : mpOf .output x = (none, (x.op.index : Int)) := by
  simp [mpOf, inv.out_index hc hx]

theorem mp_in {c : Committed} {x : Entry} (hx : x ∈ c.outs) :
    mpOf .input x = (some c.tx.hash, (x.op.index : Int)) := by
  simp [mpOf, outs_tx hx]

/-- A mint: master `m` and, beside it in the same committed transaction, the order `e0`
whose `Mint` distance points to it. Limit Order ran there: `m` carries it as its type. -/
def MintOf (hist : List Committed) (m e0 : Entry) : Prop :=
  ∃ c ∈ hist, m ∈ c.outs ∧ e0 ∈ c.outs ∧ m.cell.type = some orderScript
    ∧ m.cell.lock ≠ orderScript ∧ e0.cell.lock = orderScript
    ∧ ∃ d, extractOrder (mpOf .output e0) e0.cell = .ok (mpOf .output m, d)

/-- Lineage: the order minted beside master `m`, and every order a committed transaction
continued it into while leaving `m` unspent. This is what an owner checks on chain. -/
inductive Genuine (hist : List Committed) (m : Entry) : Entry → Prop
  | mint {e : Entry} : MintOf hist m e → Genuine hist m e
  | fill {e e' : Entry} {c : Committed} : Genuine hist m e → c ∈ hist → e ∈ c.tx.inputs →
      m ∉ c.tx.inputs → e' ∈ c.outs → e'.cell.lock = orderScript →
      (∃ d, extractOrder (mpOf .output e') e'.cell = .ok (mpOf .input m, d)) → Genuine hist m e'

theorem MintOf.mono {hist : List Committed} {m e : Entry} (c0 : Committed) (h : MintOf hist m e) :
    MintOf (c0 :: hist) m e := by
  obtain ⟨c, hc, r⟩ := h
  exact ⟨c, List.mem_cons_of_mem _ hc, r⟩

theorem Genuine.mono {hist : List Committed} {m e : Entry} (c0 : Committed)
    (h : Genuine hist m e) : Genuine (c0 :: hist) m e := by
  induction h with
  | mint hm => exact .mint (hm.mono c0)
  | fill _ hc hi hn ho hl hk ih => exact .fill ih (List.mem_cons_of_mem _ hc) hi hn ho hl hk

theorem Genuine.prov {hist : List Committed} {m e : Entry} (h : Genuine hist m e) :
    ∃ c ∈ hist, e ∈ c.outs := by
  cases h with
  | mint hm => obtain ⟨c, hc, _, he, _⟩ := hm; exact ⟨c, hc, he⟩
  | fill _ hc _ _ ho _ _ => exact ⟨_, hc, ho⟩

/-- A genuine order is locked by Limit Order and names its master's out point. -/
theorem Genuine.key {ext : Ext} {s : State} (inv : Inv ext s) {m e : Entry}
    (h : Genuine s.hist m e) :
    e.cell.lock = orderScript ∧ ∃ d, extractOrder (mpOf .input e) e.cell = .ok (mpOf .input m, d) := by
  cases h with
  | mint hm =>
    obtain ⟨c, hc, mm, me, _, _, hl, d, hx⟩ := hm
    refine ⟨hl, d, ?_⟩
    obtain ⟨hd, hk⟩ := extractOrder_ok hx
    rw [mp_out inv hc mm, mp_out inv hc me] at hk
    rw [extractOrder_of_data hd, mp_in me, mp_in mm, keyOf_out_none hk.symm]
  | fill _ hc _ _ ho hl hk =>
    obtain ⟨d, hx⟩ := hk
    refine ⟨hl, d, ?_⟩
    obtain ⟨hd, hk⟩ := extractOrder_ok hx
    rw [mp_out inv hc ho] at hk
    have hk' : keyOf (none, (e.op.index : Int)) e.cell.data = (some m.op.tx, (m.op.index : Int)) := hk.symm
    rw [extractOrder_of_data hd, keyOf_out_some hk' (mpOf .input e)]
    rfl

/-- Two committed transactions that both created a cell are the same transaction. -/
theorem same_tx {hist : List Committed} (ok : HistOk hist) {c1 c2 : Committed} {x : Entry}
    (h1 : c1 ∈ hist) (h2 : c2 ∈ hist) (m1 : x ∈ c1.outs) (m2 : x ∈ c2.outs) : c1 = c2 :=
  (entry_unique ok h1 h2 m1 m2 rfl).1

/-- The newest transaction created none of the cells an older one created. -/
theorem not_in_newest {c0 : Committed} {hist : List Committed} (ok : HistOk (c0 :: hist))
    {c : Committed} (hc : c ∈ hist) {x : Entry} (hx : x ∈ c.outs) : x ∉ c0.outs := by
  intro h0
  have := same_tx ok List.mem_cons_self (List.mem_cons_of_mem _ hc) h0 hx
  subst this
  exact ok.2.1 (List.mem_map.mpr ⟨c0, hc, rfl⟩)

/-- Inputs of any committed transaction were created by a transaction older than the newest. -/
theorem input_old {c0 : Committed} {hist : List Committed} (ok : HistOk (c0 :: hist))
    {c : Committed} (hc : c ∈ c0 :: hist) {x : Entry} (hx : x ∈ c.tx.inputs) :
    ∃ c' ∈ hist, x ∈ c'.outs := by
  rcases List.mem_cons.mp hc with rfl | hc
  · exact ok.2.2 x hx
  · exact ok.1.inProv c hc x hx

/-- A genuine order created before the newest transaction is genuine without it. -/
theorem Genuine.old {c0 : Committed} {hist : List Committed} (ok : HistOk (c0 :: hist))
    {m e : Entry} (h : Genuine (c0 :: hist) m e) : (∃ c ∈ hist, e ∈ c.outs) → Genuine hist m e := by
  induction h with
  | mint hm =>
    rintro ⟨c, hc, he⟩
    obtain ⟨c', hc', mm, me, r⟩ := hm
    have := same_tx ok hc' (List.mem_cons_of_mem _ hc) me he
    subst this
    exact .mint ⟨c', hc, mm, me, r⟩
  | @fill e1 e2 c1 hg hc1 hi hn ho hl hk ih =>
    rintro ⟨c, hc, he⟩
    have := same_tx ok hc1 (List.mem_cons_of_mem _ hc) ho he
    subst this
    exact .fill (ih (ok.1.inProv c1 hc e1 hi)) hc hi hn ho hl hk

/-- While the newest transaction is the mint, the only genuine order is the minted one. -/
theorem Genuine.fresh {c0 : Committed} {hist : List Committed} (ok : HistOk (c0 :: hist))
    {m e : Entry} (hm : m ∈ c0.outs) (h : Genuine (c0 :: hist) m e) : MintOf (c0 :: hist) m e := by
  induction h with
  | mint h => exact h
  | @fill e1 e2 c1 hg hc1 hi hn ho hl hk ih =>
    obtain ⟨c', hc', mm, me, _⟩ := ih
    have := same_tx ok hc' List.mem_cons_self mm hm
    subst this
    obtain ⟨c2, hc2, m2⟩ := input_old ok hc1 hi
    exact absurd me (not_in_newest ok hc2 m2)

/-- Order data read off a cell, when it parses. -/
def Kept (e0 e : Entry) : Prop :=
  ∃ d0 d, extractData e0.cell = .ok d0 ∧ extractData e.cell = .ok d ∧ d.info = d0.info
    ∧ ValueKept d0 d ∧ e.cell.lock = orderScript

theorem ValueKept.trans {a b c : Data} (hab : ValueKept a b) (hinfo : a.info = b.info)
    (hbc : ValueKept b c) : ValueKept a c := by
  intro r hr
  exact Nat.le_trans (hab r hr) (hbc r (by rw [← hinfo]; exact hr))

/-- Spending any cell locked by Limit Order: either the master it names is spent with it, or
exactly one output order continues it under the same master, with `validate` accepting. -/
theorem spend_order {ext : Ext} {s : State} {t : Tx} (v : Valid ext s t) {e : Entry}
    (he : e ∈ t.inputs) (hl : e.cell.lock = orderScript) {k : MetaPoint} {d : Data}
    (hx : extractOrder (mpOf .input e) e.cell = .ok (k, d)) :
    (∃ m' ∈ t.inputs, m'.cell.type = some orderScript ∧ m'.cell.lock ≠ orderScript
        ∧ mpOf .input m' = k)
      ∨ ((¬ ∃ m' ∈ t.inputs, m'.cell.type = some orderScript ∧ m'.cell.lock ≠ orderScript
            ∧ mpOf .input m' = k)
          ∧ ∃ e' ∈ mkOuts t.hash s.cur t.outputs, e'.cell.lock = orderScript
            ∧ ∃ d2, extractOrder (mpOf .output e') e'.cell = .ok (k, d2) ∧ validate d d2 = .ok ()
              ∧ ∀ e'' ∈ mkOuts t.hash s.cur t.outputs, e''.cell.lock = orderScript →
                  ∀ d3, extractOrder (mpOf .output e'') e''.cell = .ok (k, d3) → e'' = e') := by
  have hr : runs orderScript t := Or.inl ⟨e, he, hl⟩
  obtain ⟨oi, oo, sl⟩ := order_facts (v.order orderScript rfl rfl hr)
  simp only [Tx.ctx] at oi oo sl
  have hin : Ord .input t.inputs k d := ⟨e, he, hl, hx⟩
  rcases sl k with ⟨a, _⟩ | ⟨a, _⟩ | ⟨_, a, _⟩ | ⟨di, d2, a, b, c, f, _⟩
  · exact absurd hin (a d)
  · exact absurd hin (a d)
  · exact Or.inl a
  · refine Or.inr ⟨f, ?_⟩
    obtain ⟨e1, he1, hl1, hx1⟩ := a
    obtain ⟨_, k1, d1, hx', hu⟩ := oi e he hl
    rw [hx] at hx'
    simp at hx'
    have : e1 = e := hu e1 he1 hl1 di (by rw [← hx'.1]; exact hx1)
    subst this
    rw [hx] at hx1
    simp at hx1
    subst hx1
    obtain ⟨e', he', hl', hxo⟩ := b
    refine ⟨e', he', hl', d2, hxo, c, ?_⟩
    intro e'' he'' hl'' d3 hx3
    obtain ⟨_, k2, d2', hx2, hu2⟩ := oo e' he' hl'
    rw [hxo] at hx2
    simp at hx2
    exact hu2 e'' he'' hl'' d3 (by rw [← hx2.1]; exact hx3)

/-- Spending a master takes, in the same transaction, an order cell that names it. -/
theorem spend_master {ext : Ext} {s : State} {t : Tx} (v : Valid ext s t) {m : Entry}
    (hm : m ∈ t.inputs) (ht : m.cell.type = some orderScript) (hl : m.cell.lock ≠ orderScript) :
    ∃ e ∈ t.inputs, e.cell.lock = orderScript
      ∧ ∃ d, extractOrder (mpOf .input e) e.cell = .ok (mpOf .input m, d) := by
  have hr : runs orderScript t := Or.inr (Or.inl ⟨m, hm, ht⟩)
  obtain ⟨_, _, sl⟩ := order_facts (v.order orderScript rfl rfl hr)
  simp only [Tx.ctx] at sl
  have hin : Mst .input t.inputs (mpOf .input m) := ⟨m, hm, ht, hl, rfl⟩
  rcases sl (mpOf .input m) with ⟨_, a, _⟩ | ⟨_, a, _⟩ | ⟨⟨d, e, he, hle, hx⟩, _⟩ | ⟨_, _, _, _, _, a, _⟩
  · exact absurd hin a
  · exact absurd hin a
  · exact ⟨e, he, hle, d, hx⟩
  · exact absurd hin a

theorem mp_in_inj {a b : Entry} (h : mpOf .input a = mpOf .input b) : a.op = b.op := by
  simp only [mpOf, Prod.mk.injEq, Option.some.injEq, Int.natCast_inj] at h
  obtain ⟨⟨_, _⟩, _, _⟩ := a
  obtain ⟨⟨_, _⟩, _, _⟩ := b
  simp_all

/-- What holds of a minted order while its master is live. -/
def OrderInv (s : State) (m e0 : Entry) : Prop :=
  m ∈ s.live → ∃ e ∈ s.live, Genuine s.hist m e ∧ Kept e0 e
    ∧ ∀ e' ∈ s.live, Genuine s.hist m e' → e' = e

theorem order_inv {ext : Ext} {s : State} (h : Reachable ext s) :
    ∀ {m e0 : Entry}, MintOf s.hist m e0 → OrderInv s m e0 := by
  induction h with
  | init => intro m e0 hm; obtain ⟨c, hc, _⟩ := hm; simp [State.init] at hc
  | @step s s' hs st ih =>
    intro m e0 hmint hlive
    have inv := hs.inv
    have inv' := (Reachable.step hs st).inv
    cases st with
    | block ar _ _ => exact ih hmint hlive
    | tx t rest v perm =>
      have ok' : HistOk (⟨t, s.cur⟩ :: s.hist) := inv'.hist
      have newOut : ∀ x, x ∈ mkOuts t.hash s.cur t.outputs → x ∈ (s.apply t rest).live :=
        fun x hx => (inv.apply_mem perm x).mpr (Or.inr hx)
      obtain ⟨c, hc, mm, me0, mt, ml, e0l, d0, hx0⟩ := hmint
      rcases List.mem_cons.mp hc with rfl | hc
      · -- The transaction just committed is the mint.
        have hr : runs orderScript t := Or.inr (Or.inr ⟨m.cell, mkOuts_cell mm, mt⟩)
        obtain ⟨_, oo, _⟩ := order_facts (v.order orderScript rfl rfl hr)
        simp only [Tx.ctx] at oo
        refine ⟨e0, newOut e0 me0, .mint ⟨_, List.mem_cons_self, mm, me0, mt, ml, e0l, d0, hx0⟩, ?_, ?_⟩
        · obtain ⟨hd, _⟩ := extractOrder_ok hx0
          exact ⟨d0, d0, hd, hd, rfl, fun r _ => Nat.le_refl _, e0l⟩
        · intro e' _ hg
          obtain ⟨c', hc', mm', me', _, _, hl', d', hx'⟩ := Genuine.fresh ok' mm hg
          have := same_tx ok' hc' List.mem_cons_self mm' mm
          subst this
          obtain ⟨_, k, d, hxk, hu⟩ := oo e0 me0 e0l
          rw [hx0] at hxk
          simp at hxk
          exact hu e' me' hl' d' (by rw [← hxk.1]; exact hx')
      · -- The mint is older.
        have hm' : MintOf s.hist m e0 := ⟨c, hc, mm, me0, mt, ml, e0l, d0, hx0⟩
        have mlive : m ∈ s.live ∧ m ∉ t.inputs := by
          rcases (inv.apply_mem perm m).mp hlive with a | a
          · exact a
          · exact absurd a (inv.old_not_new v hc mm)
        obtain ⟨e, el, eg, ek, eu⟩ := ih hm' mlive.1
        obtain ⟨ce, hce, mce⟩ := eg.prov
        -- A genuine order among the new outputs was created by a fill of `e` in `t`.
        have newGen : ∀ e'', e'' ∈ mkOuts t.hash s.cur t.outputs →
            Genuine (⟨t, s.cur⟩ :: s.hist) m e'' →
            e ∈ t.inputs ∧ e''.cell.lock = orderScript
              ∧ ∃ d, extractOrder (mpOf .output e'') e''.cell = .ok (mpOf .input m, d) := by
          intro e'' hnew hg
          cases hg with
          | mint hmm =>
            obtain ⟨c', hc', mm', me', _⟩ := hmm
            have := same_tx ok' hc' (List.mem_cons_of_mem _ hc) mm' mm
            subst this
            exact absurd hnew (not_in_newest ok' hc me')
          | @fill e1 _ c1 hg1 hc1 hi hn ho hl hk =>
            have := same_tx ok' hc1 List.mem_cons_self ho hnew
            subst this
            have g1 : Genuine s.hist m e1 := hg1.old ok' (ok'.2.2 e1 hi)
            have : e1 = e := eu e1 (Inv.inputs_live perm hi) g1
            subst this
            exact ⟨hi, hl, hk⟩
        have oldGen : ∀ e'', e'' ∈ s.live → Genuine (⟨t, s.cur⟩ :: s.hist) m e'' → e'' = e := by
          intro e'' hl hg
          exact eu e'' hl (hg.old ok' (inv.prov e'' hl))
        by_cases hin : e ∈ t.inputs
        · -- `e` is spent without its master: it continues into one order.
          obtain ⟨elock, d, hxe⟩ := eg.key inv
          rcases spend_order v hin elock hxe with ⟨m', hm'in, _, _, hk⟩ | ⟨_, e', he', hl', d2, hxo, hval, huniq⟩
          · have : m' = m := inv.live_unique (Inv.inputs_live perm hm'in) mlive.1 (mp_in_inj hk)
            subst this
            exact absurd hm'in mlive.2
          · refine ⟨e', newOut e' he', ?_, ?_, ?_⟩
            · exact .fill (eg.mono _) List.mem_cons_self hin mlive.2 he' hl' ⟨d2, hxo⟩
            · obtain ⟨dd0, dd, h0, h1, hinfo, hkept, _⟩ := ek
              obtain ⟨hde, _⟩ := extractOrder_ok hxe
              rw [h1] at hde
              simp at hde
              subst hde
              obtain ⟨hd2, _⟩ := extractOrder_ok hxo
              obtain ⟨_, _, _, _, wf, _⟩ := extractData_ok h1
              obtain ⟨hi2, hk2⟩ := validate_ok hval wf
              exact ⟨dd0, d2, h0, hd2, by rw [← hi2, hinfo], hkept.trans hinfo.symm hk2, hl'⟩
            · intro e'' hl'' hg
              rcases (inv.apply_mem perm e'').mp hl'' with ⟨a, b⟩ | a
              · have := oldGen e'' a hg
                subst this
                exact absurd hin b
              · obtain ⟨_, l3, d3, hx3⟩ := newGen e'' a hg
                exact huniq e'' a l3 d3 hx3
        · -- `e` is untouched.
          refine ⟨e, (inv.apply_mem perm e).mpr (Or.inl ⟨el, hin⟩), eg.mono _, ek, ?_⟩
          intro e'' hl'' hg
          rcases (inv.apply_mem perm e'').mp hl'' with ⟨a, _⟩ | a
          · exact oldGen e'' a hg
          · exact absurd (newGen e'' a hg).1 hin

theorem Genuine.root {hist : List Committed} {m e : Entry} (h : Genuine hist m e) :
    ∃ e0, MintOf hist m e0 := by
  induction h with
  | mint hm => exact ⟨_, hm⟩
  | fill _ _ _ _ _ _ _ ih => exact ih

/-- A genuine order is never also typed by Limit Order. -/
theorem Genuine.type_ne {ext : Ext} {s : State} (inv : Inv ext s) {m e : Entry}
    (h : Genuine s.hist m e) : e.cell.type ≠ some orderScript := by
  have key : ∀ c ∈ s.hist, e ∈ c.outs → e.cell.lock = orderScript → runs orderScript c.tx →
      e.cell.type ≠ some orderScript := by
    intro c hc he hl hr
    obtain ⟨s0, v, hcur⟩ := inv.valid c hc
    obtain ⟨_, oo, _⟩ := order_facts (v.order orderScript rfl rfl hr)
    simp only [Tx.ctx, hcur] at oo
    exact (oo e he hl).1
  cases h with
  | mint hm =>
    obtain ⟨c, hc, mm, me, mt, _, hl, _⟩ := hm
    exact key c hc me hl (Or.inr (Or.inr ⟨m.cell, mkOuts_cell mm, mt⟩))
  | @fill e1 _ c1 hg hc1 hi _ ho hl _ =>
    exact key c1 hc1 ho hl (Or.inl ⟨e1, hi, (hg.key inv).1⟩)

/-- **Orders, value.** While the master of a minted order is live, exactly one live cell
is the genuine order: it is locked by Limit Order, carries the info of the mint (so the same
UDT, ratios and minimum match), and holds at least the mint's value at each ratio the order
sets. Whoever filled it, however often. -/
theorem order_keeps_value {ext : Ext} {s : State} (h : Reachable ext s) {m e0 : Entry}
    (hm : MintOf s.hist m e0) (hl : m ∈ s.live) :
    ∃ e ∈ s.live, Genuine s.hist m e ∧ Kept e0 e ∧ ∀ e' ∈ s.live, Genuine s.hist m e' → e' = e :=
  order_inv h hm hl

/-- **Orders, who can end one.** A transaction that spends a genuine order either spends
its own master with it (a melt, which the master's lock must allow), or leaves the master
alone and continues the order into a genuine order of the same info and at least its value. -/
theorem genuine_spend {ext : Ext} {s : State} (h : Reachable ext s) {t : Tx} {rest : List Entry}
    (v : Valid ext s t) (perm : s.live.Perm (t.inputs ++ rest)) {m e : Entry}
    (hg : Genuine s.hist m e) (he : e ∈ t.inputs) :
    m ∈ t.inputs
      ∨ (m ∉ t.inputs ∧ ∃ e' ∈ (s.apply t rest).live, Genuine (s.apply t rest).hist m e'
          ∧ ∃ d d', extractData e.cell = .ok d ∧ extractData e'.cell = .ok d'
            ∧ d.info = d'.info ∧ ValueKept d d') := by
  have inv := h.inv
  by_cases hmi : m ∈ t.inputs
  · exact Or.inl hmi
  · refine Or.inr ⟨hmi, ?_⟩
    obtain ⟨elock, d, hxe⟩ := hg.key inv
    rcases spend_order v he elock hxe with ⟨m', hm'in, _, _, hk⟩ | ⟨_, e', he', hl', d2, hxo, hval, _⟩
    · obtain ⟨e0, c, hc, mm, _⟩ := hg.root
      obtain ⟨c', hc', mm'⟩ := inv.prov m' (Inv.inputs_live perm hm'in)
      have := (entry_unique inv.hist hc' hc mm' mm (mp_in_inj hk)).2
      subst this
      exact absurd hm'in hmi
    · refine ⟨e', (inv.apply_mem perm e').mpr (Or.inr he'), ?_, ?_⟩
      · exact .fill (hg.mono _) List.mem_cons_self he hmi he' hl' ⟨d2, hxo⟩
      · obtain ⟨hde, _⟩ := extractOrder_ok hxe
        obtain ⟨hd2, _⟩ := extractOrder_ok hxo
        obtain ⟨_, _, _, _, wf, _⟩ := extractData_ok hde
        obtain ⟨hi2, hk2⟩ := validate_ok hval wf
        exact ⟨d, d2, hde, hd2, hi2, hk2⟩

/-- **What LO-01 leaves out, part 1.** Spending a master takes *some* cell locked by Limit
Order whose data names it. Nothing makes that cell the genuine order: a cell created with
the same data in a transaction where Limit Order did not run satisfies this just as well. -/
theorem master_spend_takes_a_naming_order {ext : Ext} {s : State} {t : Tx} (v : Valid ext s t)
    {m : Entry} (hm : m ∈ t.inputs) (ht : m.cell.type = some orderScript)
    (hl : m.cell.lock ≠ orderScript) :
    ∃ e ∈ t.inputs, e.cell.lock = orderScript
      ∧ ∃ d, extractOrder (mpOf .input e) e.cell = .ok (mpOf .input m, d) :=
  spend_master v hm ht hl

/-- **What LO-01 leaves out, part 2.** Once a master is spent while its genuine order is
still live (its holder melted another cell that named it), the genuine order can never be
melted: every later transaction leaves a genuine order live. Its value stays in order form,
fillable by anyone, out of its owner's reach. -/
theorem stranded_for_good {ext : Ext} {s s' : State} (h : Reachable ext s) (st : Step ext s s')
    {m e : Entry} (hg : Genuine s.hist m e) (he : e ∈ s.live) (hm : m ∉ s.live) :
    m ∉ s'.live ∧ ∃ e' ∈ s'.live, Genuine s'.hist m e' := by
  have inv := h.inv
  cases st with
  | block ar _ _ => exact ⟨hm, e, he, hg⟩
  | tx t rest v perm =>
    obtain ⟨e0, c, hc, mm, _⟩ := hg.root
    refine ⟨?_, ?_⟩
    · intro hl
      rcases (inv.apply_mem perm m).mp hl with a | a
      · exact hm a.1
      · exact inv.old_not_new v hc mm a
    · by_cases hin : e ∈ t.inputs
      · rcases genuine_spend h v perm hg hin with a | ⟨_, e', he', hg', _⟩
        · exact absurd (Inv.inputs_live perm a) hm
        · exact ⟨e', he', hg'⟩
      · exact ⟨e, (inv.apply_mem perm e).mpr (Or.inl ⟨he, hin⟩), hg.mono _⟩

/-- **For owners who check lineage.** While the master is live, no transaction that leaves
the master unspent can remove the genuine order: afterwards the master is live and a genuine
order of the mint's info and at least the mint's value is live. So an owner who melts only
the genuine order always finds it, worth at least what was minted, at the order's own ratios. -/
theorem lineage_owner_keeps_order {ext : Ext} {s : State} (h : Reachable ext s) {t : Tx}
    {rest : List Entry} (v : Valid ext s t) (perm : s.live.Perm (t.inputs ++ rest)) {m e0 : Entry}
    (hm : MintOf s.hist m e0) (hl : m ∈ s.live) (hn : m ∉ t.inputs) :
    m ∈ (s.apply t rest).live
      ∧ ∃ e ∈ (s.apply t rest).live, Genuine (s.apply t rest).hist m e ∧ Kept e0 e
        ∧ ∀ e' ∈ (s.apply t rest).live, Genuine (s.apply t rest).hist m e' → e' = e := by
  have hl' : m ∈ (s.apply t rest).live := (h.inv.apply_mem perm m).mpr (Or.inl ⟨hl, hn⟩)
  exact ⟨hl', order_inv (Reachable.step h (Step.tx s t rest v perm)) (hm.mono _) hl'⟩

end Ickb
