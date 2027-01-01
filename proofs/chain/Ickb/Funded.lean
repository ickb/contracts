import Ickb.Liveness
/-
Liveness with the holder's own cells in the transaction.

The model has no capacity rule, so the bare redemption of `redeem_valid` has outputs that hold
more CKB than its one input (`Example.redeem_unfunded`). A real redemption adds the holder's
own cells. `valid_plus` shows that such cells change no verdict of the modelled scripts, and
`receipt_redeem_funded` is the receipt's liveness with them. `master_melt_keeps_ickb` is the
melt that pays the order's iCKB out instead of burning it.
-/
namespace Ickb

open Logic

/-- A cell the modelled scripts skip: no type, and a lock that is none of the three iCKB
scripts, the DAO or the iCKB xUDT. An ordinary wallet cell. -/
def Plain (c : Cell) : Prop :=
  c.type = none ∧ ¬ isIckbCode c.lock ∧ c.lock ≠ daoScript ∧ c.lock ≠ xudtScript

/-- `t` with more inputs and more outputs, after its own. -/
def Tx.plus (t : Tx) (xi : List Entry) (xo : List Cell) : Tx :=
  ⟨t.hash, t.inputs ++ xi, t.outputs ++ xo, t.deps⟩

theorem foldlM_skip {α β ε : Type} (f : β → α → Except ε β) :
    ∀ (l : List α) (b : β), (∀ a ∈ l, ∀ b, f b a = .ok b) → l.foldlM f b = .ok b
  | [], b, _ => rfl
  | a :: l, b, h => by
    rw [List.foldlM_cons, h a List.mem_cons_self b]
    exact foldlM_skip f l b (fun a' ha' => h a' (List.mem_cons_of_mem _ ha'))

theorem foldlM_append_skip {α β ε : Type} (f : β → α → Except ε β) (l x : List α) (b : β)
    (hx : ∀ a ∈ x, ∀ b, f b a = .ok b) : (l ++ x).foldlM f b = l.foldlM f b := by
  rw [List.foldlM_append]
  cases h : l.foldlM f b with
  | error e => rfl
  | ok b' => exact foldlM_skip f x b' hx

theorem mkOuts_append (h : Bytes) (hdr : Header) (a b : List Cell) :
    ∃ x, mkOuts h hdr (a ++ b) = mkOuts h hdr a ++ x ∧ ∀ e ∈ x, e.cell ∈ b := by
  refine ⟨(b.zipIdx a.length).map (fun p => ⟨⟨h, p.2⟩, p.1, hdr⟩), ?_, ?_⟩
  · simp [mkOuts, List.zipIdx_append]
  · intro e he
    obtain ⟨p, hp, rfl⟩ := List.mem_map.mp he
    exact List.fst_mem_of_mem_zipIdx hp

theorem classify_plain {self : Script} (hs : isIckbCode self) {c : Cell} (p : Plain c) :
    classify self c = .ok .unknown := by
  obtain ⟨cap, lock, ty, data⟩ := c
  obtain ⟨ht, hl, hd, hx⟩ := p
  simp only at ht hl hd hx
  subst ht
  have h3 : lock ≠ self := fun h => hl (h ▸ hs)
  simp [classify, scriptType, hd, hx, h3]

theorem outStep_plain {self : Script} (hs : isIckbCode self) {acc : OutAcc} {e : Entry}
    (p : Plain e.cell) : outStep self acc e = .ok acc := by
  simp [outStep, classify_plain hs p, bind, Except.bind, pure, Except.pure]

theorem inStep_plain {self : Script} (hs : isIckbCode self) {ctx : Ctx} {acc : InAcc} {e : Entry}
    (p : Plain e.cell) : inStep self ctx acc e = .ok acc := by
  simp [inStep, classify_plain hs p, bind, Except.bind, pure, Except.pure]

theorem hasEmptyArgs_plus {self : Script} (hs : isIckbCode self) {ins xi outs xo : List Entry}
    {deps : List Nat} (po : ∀ e ∈ xo, ¬ isIckbCode e.cell.lock) :
    hasEmptyArgs self ⟨ins ++ xi, outs ++ xo, deps⟩ = hasEmptyArgs self ⟨ins, outs, deps⟩ := by
  have hx : xo.any (fun e => e.cell.lock.code == self.code
      && e.cell.lock.hashType == self.hashType && e.cell.lock.args != self.args) = false := by
    rw [List.any_eq_false]
    intro e he hb
    simp only [Bool.and_eq_true, beq_iff_eq] at hb
    exact po e he ⟨hb.1.2.trans hs.1, by rw [hb.1.1]; exact hs.2⟩
  simp [hasEmptyArgs, List.any_append, hx]

theorem logic_main_plus {self : Script} (hs : isIckbCode self) {ins xi outs xo : List Entry}
    {deps : List Nat} (pi : ∀ e ∈ xi, Plain e.cell) (po : ∀ e ∈ xo, Plain e.cell) :
    Logic.main self ⟨ins ++ xi, outs ++ xo, deps⟩ = Logic.main self ⟨ins, outs, deps⟩ := by
  have h0 := hasEmptyArgs_plus (ins := ins) (xi := xi) (outs := outs) (deps := deps) hs
    (fun e he => (po e he).2.1)
  have h1 : checkOutput self ⟨ins ++ xi, outs ++ xo, deps⟩ = checkOutput self ⟨ins, outs, deps⟩ := by
    simp only [checkOutput]
    rw [foldlM_append_skip _ _ _ _ (fun e he acc => outStep_plain hs (po e he))]
  have h2 : checkInput self ⟨ins ++ xi, outs ++ xo, deps⟩ = checkInput self ⟨ins, outs, deps⟩ := by
    simp only [checkInput]
    rw [foldlM_append_skip _ _ _ _ (fun e he acc => inStep_plain hs (pi e he))]
    rfl
  simp only [Logic.main, h0, h1, h2]

theorem order_step_plain {self : Script} (hs : isIckbCode self) {src : Src} {a : Order.Acc}
    {e : Entry} (p : Plain e.cell) : Order.step self src a e = .ok a := by
  have hl : e.cell.lock ≠ self := fun h => p.2.1 (h ▸ hs)
  simp [Order.step, hl, p.1, pure, Except.pure]

theorem order_main_plus {self : Script} (hs : isIckbCode self) {ins xi outs xo : List Entry}
    {deps : List Nat} (pi : ∀ e ∈ xi, Plain e.cell) (po : ∀ e ∈ xo, Plain e.cell) :
    Order.main self ⟨ins ++ xi, outs ++ xo, deps⟩ = Order.main self ⟨ins, outs, deps⟩ := by
  have h0 := hasEmptyArgs_plus (ins := ins) (xi := xi) (outs := outs) (deps := deps) hs
    (fun e he => (po e he).2.1)
  have h1 : ∀ b, (ins ++ xi).foldlM (Order.step self .input) b
      = ins.foldlM (Order.step self .input) b :=
    fun b => foldlM_append_skip _ _ _ _ (fun e he a => order_step_plain hs (pi e he))
  have h2 : ∀ b, (outs ++ xo).foldlM (Order.step self .output) b
      = outs.foldlM (Order.step self .output) b :=
    fun b => foldlM_append_skip _ _ _ _ (fun e he a => order_step_plain hs (po e he))
  simp only [Order.main, h0, h1, h2]

theorem owned_step_plain {self : Script} (hs : isIckbCode self) {src : Src} {a : Owned.Acc}
    {e : Entry} (p : Plain e.cell) : Owned.step self src a e = .ok a := by
  have hl : e.cell.lock ≠ self := fun h => p.2.1 (h ▸ hs)
  simp [Owned.step, hl, p.1, pure, Except.pure]

theorem owned_main_plus {self : Script} (hs : isIckbCode self) {ins xi outs xo : List Entry}
    {deps : List Nat} (pi : ∀ e ∈ xi, Plain e.cell) (po : ∀ e ∈ xo, Plain e.cell) :
    Owned.main self ⟨ins ++ xi, outs ++ xo, deps⟩ = Owned.main self ⟨ins, outs, deps⟩ := by
  have h0 := hasEmptyArgs_plus (ins := ins) (xi := xi) (outs := outs) (deps := deps) hs
    (fun e he => (po e he).2.1)
  have h1 : ∀ src b, (ins ++ xi).foldlM (Owned.step self src) b
      = ins.foldlM (Owned.step self src) b :=
    fun src b => foldlM_append_skip _ _ _ _ (fun e he a => owned_step_plain hs (pi e he))
  have h2 : ∀ src b, (outs ++ xo).foldlM (Owned.step self src) b
      = outs.foldlM (Owned.step self src) b :=
    fun src b => foldlM_append_skip _ _ _ _ (fun e he a => owned_step_plain hs (po e he))
  simp only [Owned.main, Owned.checkSource, h0, h1, h2]

theorem xudt_ok_plus {ins xi outs xo : List Entry} {deps : List Nat}
    (pi : ∀ e ∈ xi, Plain e.cell) (po : ∀ e ∈ xo, Plain e.cell) :
    Xudt.ok ⟨ins ++ xi, outs ++ xo, deps⟩ = Xudt.ok ⟨ins, outs, deps⟩ := by
  have a1 : xi.any (fun e => e.cell.lock == logicScript) = false := by
    rw [List.any_eq_false]
    intro e he hb
    exact (pi e he).2.1 (by rw [beq_iff_eq.mp hb]; exact logic_isIckb)
  have a2 : xi.any (fun e => e.cell.type == some logicScript) = false := by
    rw [List.any_eq_false]
    intro e he hb
    have := beq_iff_eq.mp hb
    rw [(pi e he).1] at this
    cases this
  have g : ∀ l : List Entry, (∀ e ∈ l, Plain e.cell) → Xudt.group l = [] := by
    intro l hl
    simp only [Xudt.group, List.filter_eq_nil_iff]
    intro e he hb
    have := beq_iff_eq.mp hb
    rw [(hl e he).1] at this
    cases this
  have ga : ∀ a b : List Entry, Xudt.group (a ++ b) = Xudt.group a ++ Xudt.group b := by
    intro a b
    simp [Xudt.group]
  simp [Xudt.ok, Xudt.ownerMode, List.any_append, a1, a2, ga, g xi pi, g xo po]

theorem typeRuns_plus {sc : Script} {t : Tx} {xi : List Entry} {xo : List Cell}
    (pi : ∀ e ∈ xi, Plain e.cell) (po : ∀ c ∈ xo, Plain c) (h : typeRuns sc (t.plus xi xo)) :
    typeRuns sc t := by
  rcases h with ⟨e, he, ht⟩ | ⟨c, hc, ht⟩
  · rcases List.mem_append.mp he with a | a
    · exact Or.inl ⟨e, a, ht⟩
    · rw [(pi e a).1] at ht; cases ht
  · rcases List.mem_append.mp hc with a | a
    · exact Or.inr ⟨c, a, ht⟩
    · rw [(po c a).1] at ht; cases ht

theorem runs_plus {sc : Script} {t : Tx} {xi : List Entry} {xo : List Cell}
    (pi : ∀ e ∈ xi, Plain e.cell) (po : ∀ c ∈ xo, Plain c) (h : runs sc (t.plus xi xo))
    (hi : isIckbCode sc) : runs sc t := by
  rcases h with ⟨e, he, hl⟩ | h
  · rcases List.mem_append.mp he with a | a
    · exact Or.inl ⟨e, a, hl⟩
    · exact absurd (by rw [hl]; exact hi) (pi e a).2.1
  · exact Or.inr (typeRuns_plus pi po h)

theorem Valid.open {ext : Ext} {s : State} {t : Tx} (v : Valid ext s t) :
    Valid allExt s t :=
  ⟨v.fresh, v.deps, v.nOut, v.caps, v.logic, v.order, v.owned, v.xudt,
    fun _ _ _ => trivial, fun _ _ _ => trivial⟩

/-- A chain reachable under some scripts is reachable when every other script accepts. -/
theorem Reachable.open {ext : Ext} {s : State} (h : Reachable ext s) :
    Reachable allExt s := by
  induction h with
  | init => exact .init
  | step _ st ih =>
    cases st with
    | block ar a b => exact .step ih (.block _ ar a b)
    | tx t rest v p => exact .step ih (.tx _ t rest v.open p)

/-- **Plain cells change no verdict.** If the modelled scripts accept `t`, they accept `t`
with plain inputs and plain outputs added after its own. The chain then accepts it as soon
as the other scripts do, on the larger transaction. -/
theorem valid_plus {ext : Ext} {s : State} {t : Tx} {xi : List Entry} {xo : List Cell}
    (v : Valid allExt s t) (pi : ∀ e ∈ xi, Plain e.cell)
    (po : ∀ c ∈ xo, Plain c ∧ c.occupied ≤ c.capacity ∧ c.capacity < U64)
    (n : (t.outputs ++ xo).length < 4294967296)
    (xl : ∀ e ∈ t.inputs ++ xi, ¬ Modeled .lock e.cell.lock →
      ext .lock e.cell.lock (t.plus xi xo))
    (xt : ∀ sc, typeRuns sc t → ¬ Modeled .type sc → ext .type sc (t.plus xi xo)) :
    Valid ext s (t.plus xi xo) := by
  have po' : ∀ c ∈ xo, Plain c := fun c hc => (po c hc).1
  obtain ⟨x, hx, hxc⟩ := mkOuts_append t.hash s.cur t.outputs xo
  have px : ∀ e ∈ x, Plain e.cell := fun e he => po' _ (hxc e he)
  have hctx : (t.plus xi xo).ctx s.cur
      = ⟨t.inputs ++ xi, mkOuts t.hash s.cur t.outputs ++ x, t.deps⟩ := by
    simp only [Tx.ctx, Tx.plus, hx]
  refine ⟨v.fresh, v.deps, n, ?_, ?_, ?_, ?_, ?_, xl, ?_⟩
  · intro c hc
    rcases List.mem_append.mp hc with a | a
    · exact v.caps c a
    · exact (po c a).2
  · intro sc hcode hht hr
    have hi : isIckbCode sc := ⟨hht, Or.inl hcode⟩
    rw [hctx, logic_main_plus hi pi px]
    exact v.logic sc hcode hht (runs_plus pi po' hr hi)
  · intro sc hcode hht hr
    have hi : isIckbCode sc := ⟨hht, Or.inr (Or.inl hcode)⟩
    rw [hctx, order_main_plus hi pi px]
    exact v.order sc hcode hht (runs_plus pi po' hr hi)
  · intro sc hcode hht hr
    have hi : isIckbCode sc := ⟨hht, Or.inr (Or.inr hcode)⟩
    rw [hctx, owned_main_plus hi pi px]
    exact v.owned sc hcode hht (runs_plus pi po' hr hi)
  · intro hx'
    rw [hctx, xudt_ok_plus pi px]
    exact v.xudt (typeRuns_plus pi po' hx')
  · intro sc hr hnm
    exact xt sc (typeRuns_plus pi po' hr) hnm

/-- The redemption of `redeem_valid`. -/
def redeemOf (hash : Bytes) (r : Entry) (cap : Nat) (lk : Script) : Tx :=
  redeemTx hash r (leNat (r.cell.data.take 4))
    (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar))

/-- **Liveness, receipt.** The redemption still passes with
any plain live cells `xi` added as inputs and any plain cells `xo` added as outputs, so the
holder can pay for the capacity of the iCKB cells and the fee. Open: the locks of the receipt
and of the added inputs, on this transaction. -/
theorem receipt_redeem_funded {ext : Ext} {s : State} (h : Reachable ext s) {r : Entry}
    (hr : r ∈ s.live) (ht : r.cell.type = some logicScript) (hlock : ¬ isIckbCode r.cell.lock)
    (hsealed : r.hdr.number < s.cur.number)
    (cap : Nat) (lk : Script) (hlk : ¬ isIckbCode lk) (hx : lk ≠ xudtScript)
    (hcap : (udtCell cap lk (toIckb (leNat ((r.cell.data.drop 4).take 8)) r.hdr.ar)).occupied ≤ cap
      ∧ cap < U64)
    (hash : Bytes) (hfresh : hash ∉ s.hist.map (·.tx.hash))
    (xi : List Entry) (xo : List Cell) (pi : ∀ e ∈ xi, Plain e.cell)
    (po : ∀ c ∈ xo, Plain c ∧ c.occupied ≤ c.capacity ∧ c.capacity < U64)
    (n : leNat (r.cell.data.take 4) + xo.length < 4294967296)
    (rest : List Entry) (perm : s.live.Perm ((r :: xi) ++ rest))
    (xl : ∀ e ∈ r :: xi, ¬ Modeled .lock e.cell.lock →
      ext .lock e.cell.lock ((redeemOf hash r cap lk).plus xi xo)) :
    Step ext s (s.apply ((redeemOf hash r cap lk).plus xi xo) rest) := by
  have v : Valid allExt s (redeemOf hash r cap lk) :=
    redeem_valid h.open hr ht hlock hsealed cap lk hlk hx hcap hash hfresh trivial
  have v' : Valid ext s ((redeemOf hash r cap lk).plus xi xo) := by
    refine valid_plus v pi po ?_ ?_ ?_
    · simpa [redeemOf, redeemTx] using n
    · intro e he
      exact xl e (by simpa [redeemOf, redeemTx] using he)
    · intro sc hr' hnm
      exfalso
      apply hnm
      rcases hr' with ⟨x, hx', hxt⟩ | ⟨x, hx', hxt⟩
      · simp [redeemOf, redeemTx] at hx'
        subst hx'
        rw [ht] at hxt
        simp at hxt
        subst hxt
        exact Or.inl logic_isIckb
      · simp only [redeemOf, redeemTx] at hx'
        rw [(List.mem_replicate.mp hx').2] at hxt
        simp [udtCell] at hxt
        subst hxt
        exact Or.inr ⟨rfl, rfl⟩
  exact Step.tx s _ rest v' (by simpa [Tx.plus, redeemOf, redeemTx] using perm)

theorem xudt_accepts_melt_keep {hash : Bytes} {e m : Entry} {cap : Nat} {lk : Script}
    {deps : List Nat} {cur : Header} (hl : e.cell.lock = orderScript)
    (hlen : e.cell.data.length = 89) (mt : m.cell.type = some orderScript)
    (ml : ¬ isIckbCode m.cell.lock) (ety : e.cell.type = some xudtScript) :
    Xudt.ok ((⟨hash, [e, m], [udtCell cap lk (leNat (e.cell.data.take 16))], deps⟩ : Tx).ctx cur)
      = true := by
  have h1 : m.cell.lock ≠ logicScript := fun h => ml (h ▸ logic_isIckb)
  have h2 : orderScript ≠ logicScript := by decide
  have h3' : (orderScript == xudtScript) = false := by decide
  have h4 := xudt_ne_logic
  have hl16 : (e.cell.data.take 16).length = 16 := by simp [hlen]
  have hlt : leNat (e.cell.data.take 16) < 256 ^ 16 := by
    have := leNat_lt (e.cell.data.take 16)
    rw [hl16] at this
    exact this
  have hlt' : leNat (e.cell.data.take 16) < U128 := hlt
  have hlen' : ¬ e.cell.data.length < 16 := by omega
  have hto : (toLE 16 (leNat (e.cell.data.take 16))).length = 16 := toLE_length _ _
  have htk : (toLE 16 (leNat (e.cell.data.take 16))).take 16
      = toLE 16 (leNat (e.cell.data.take 16)) := List.take_of_length_le (by omega)
  have hv := leNat_toLE 16 (leNat (e.cell.data.take 16)) hlt
  simp [Xudt.ok, Xudt.ownerMode, Xudt.group, Xudt.sumGroup, Tx.ctx, mkOuts_single, udtCell, hl,
    mt, ety, h1, h2, h3', h4, hlt', hlen', hto, htk, hv, List.filter]

/-- **Liveness, master of an iCKB order.** For an iCKB order, the melt can pay the whole
iCKB of the genuine order into one iCKB cell of the holder's choice: Limit Order and the iCKB
xUDT accept it, iCKB Logic does not run. Open: the holder's own lock on the master.
`master_melt_steps` has one untyped output, so its transaction burns that iCKB. -/
theorem master_melt_keeps_ickb {ext : Ext} {s : State} (h : Reachable ext s) {m e0 : Entry}
    (hm : MintOf s.hist m e0) (hlive : m ∈ s.live) (hlock : ¬ isIckbCode m.cell.lock)
    (cap : Nat) (lk : Script) (hlk : ¬ isIckbCode lk)
    (hash : Bytes) (hfresh : hash ∉ s.hist.map (·.tx.hash))
    (deps : List Nat) (hdeps : ∀ n ∈ deps, n < s.cur.number) :
    ∃ e ∈ s.live, Genuine s.hist m e ∧ Kept e0 e
      ∧ (e.cell.type = some xudtScript →
          (udtCell cap lk (leNat (e.cell.data.take 16))).occupied ≤ cap ∧ cap < U64 →
          ext .lock m.cell.lock
            ⟨hash, [e, m], [udtCell cap lk (leNat (e.cell.data.take 16))], deps⟩ →
          udtOf ⟨⟨hash, 0⟩, udtCell cap lk (leNat (e.cell.data.take 16)), s.cur⟩ = udtOf e
            ∧ ∃ rest, Step ext s
              (s.apply ⟨hash, [e, m], [udtCell cap lk (leNat (e.cell.data.take 16))], deps⟩ rest)) := by
  have inv := h.inv
  obtain ⟨e, el, eg, ek, _⟩ := order_inv h hm hlive
  obtain ⟨elock, d, hxe⟩ := eg.key inv
  have ety := eg.type_ne inv
  obtain ⟨_, _, _, _, mt, ml, _⟩ := hm
  refine ⟨e, el, eg, ek, fun ex hcap xl => ?_⟩
  obtain ⟨hde, _⟩ := extractOrder_ok hxe
  obtain ⟨hlen, _⟩ := extractData_ok hde
  have hne : e ≠ m := fun heq => ml (heq ▸ elock)
  have hox : xudtScript ≠ orderScript := by decide
  have hmain := order_accepts_melt (hash := hash) (deps := deps) (cur := s.cur)
    (out := udtCell cap lk (leNat (e.cell.data.take 16))) elock ety hxe mt ml hlk
    (by simp [udtCell, hox])
  have hxu := xudt_accepts_melt_keep (hash := hash) (cap := cap) (lk := lk) (deps := deps)
    (cur := s.cur) elock hlen mt hlock ex
  have hrun : ∀ sc, runs sc (⟨hash, [e, m], [udtCell cap lk (leNat (e.cell.data.take 16))], deps⟩ : Tx) →
      sc = orderScript ∨ sc = m.cell.lock ∨ sc = xudtScript := by
    intro sc hr
    rcases runs_two_one.mp hr with a | a | a | a | a
    · exact Or.inl (by rw [← a, elock])
    · exact Or.inr (Or.inl a.symm)
    · rw [ex] at a; simp at a; exact Or.inr (Or.inr a.symm)
    · rw [mt] at a; simp at a; exact Or.inl a.symm
    · simp [udtCell] at a; exact Or.inr (Or.inr a.symm)
  have hval : udtOf ⟨⟨hash, 0⟩, udtCell cap lk (leNat (e.cell.data.take 16)), s.cur⟩ = udtOf e := by
    have hl16 : (e.cell.data.take 16).length = 16 := by simp [hlen]
    have hlt : leNat (e.cell.data.take 16) < 256 ^ 16 := by
      have := leNat_lt (e.cell.data.take 16)
      rw [hl16] at this
      exact this
    have hto : (toLE 16 (leNat (e.cell.data.take 16))).length = 16 := toLE_length _ _
    have htk : (toLE 16 (leNat (e.cell.data.take 16))).take 16
        = toLE 16 (leNat (e.cell.data.take 16)) := List.take_of_length_le (by omega)
    have h16 : 16 ≤ e.cell.data.length := by omega
    simp [udtOf, udtCell, ex, hto, htk, leNat_toLE 16 _ hlt, h16]
  have v : Valid ext s ⟨hash, [e, m], [udtCell cap lk (leNat (e.cell.data.take 16))], deps⟩ := by
    refine ⟨hfresh, hdeps, by simp, ?_, ?_, ?_, ?_, fun _ => hxu, ?_, ?_⟩
    · intro c hc; simp at hc; subst hc; exact hcap
    · intro sc hcode hht hr
      rcases hrun sc hr with a | a | a
      · subst a; simp [orderScript, CODE_ORDER, CODE_LOGIC] at hcode
      · subst a; exact absurd ⟨hht, Or.inl hcode⟩ hlock
      · subst a; simp [xudtScript, CODE_XUDT, CODE_LOGIC] at hcode
    · intro sc hcode hht hr
      rcases hrun sc hr with a | a | a
      · subst a; exact hmain
      · subst a; exact absurd ⟨hht, Or.inr (Or.inl hcode)⟩ hlock
      · subst a; simp [xudtScript, CODE_XUDT, CODE_ORDER] at hcode
    · intro sc hcode hht hr
      rcases hrun sc hr with a | a | a
      · subst a; simp [orderScript, CODE_ORDER, CODE_OWNED] at hcode
      · subst a; exact absurd ⟨hht, Or.inr (Or.inr hcode)⟩ hlock
      · subst a; simp [xudtScript, CODE_XUDT, CODE_OWNED] at hcode
    · intro x hx hnm
      simp at hx
      rcases hx with rfl | rfl
      · exact absurd (Or.inl (elock ▸ order_isIckb)) hnm
      · exact xl
    · intro sc hr hnm
      exfalso
      apply hnm
      rcases hr with ⟨x, hx, hxt⟩ | ⟨c, hc, hct⟩
      · simp at hx
        rcases hx with rfl | rfl
        · rw [ex] at hxt; simp at hxt; subst hxt; exact Or.inr ⟨rfl, rfl⟩
        · rw [mt] at hxt; simp at hxt; subst hxt; exact Or.inl order_isIckb
      · simp at hc; subst hc; simp [udtCell] at hct; subst hct; exact Or.inr ⟨rfl, rfl⟩
  obtain ⟨rest, perm⟩ := perm_two el hlive hne
  exact ⟨hval, rest, Step.tx s _ rest v perm⟩

end Ickb
