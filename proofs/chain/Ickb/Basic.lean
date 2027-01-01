/-
Bytes, little-endian decoding, the error monad and a few list facts.
-/
namespace Ickb

abbrev Bytes := List UInt8

/-- `uN::from_le_bytes`: the value of a little-endian byte string. -/
def leNat : Bytes → Nat
  | [] => 0
  | b :: bs => b.toNat + 256 * leNat bs

/-- `i32::from_le_bytes` of 4 bytes (two's complement). -/
def leI32 (bs : Bytes) : Int :=
  if leNat bs < 2147483648 then (leNat bs : Int) else (leNat bs : Int) - 4294967296

theorem leNat_lt : ∀ bs : Bytes, leNat bs < 256 ^ bs.length
  | [] => by simp [leNat]
  | b :: bs => by
    have h := leNat_lt bs
    have hb : b.toNat < 256 := UInt8.toNat_lt b
    simp only [leNat, List.length_cons, Nat.pow_succ]
    omega

/-- Script results: `ok`, or the exit code. A Rust panic (overflow check, division by zero)
exits with -1. -/
abbrev Res := Except Int

def PANIC : Int := -1

def U64 : Nat := 18446744073709551616
def U128 : Nat := 340282366920938463463374607431768211456

/-- `a + b` on `u128` under `overflow-checks = true`. -/
def add128 (a b : Nat) : Res Nat :=
  if a + b < U128 then .ok (a + b) else .error PANIC

/-- `a * b` on `u128` under `overflow-checks = true`. -/
def mul128 (a b : Nat) : Res Nat :=
  if a * b < U128 then .ok (a * b) else .error PANIC

theorem add128_ok {a b c : Nat} (h : add128 a b = .ok c) : c = a + b := by
  unfold add128 at h; split at h <;> simp_all

theorem mul128_ok {a b c : Nat} (h : mul128 a b = .ok c) : c = a * b := by
  unfold mul128 at h; split at h <;> simp_all

/-- Sum of `f` over a list. -/
def sumBy {α : Type} (f : α → Nat) (l : List α) : Nat := (l.map f).sum

@[simp] theorem sumBy_nil {α} (f : α → Nat) : sumBy f [] = 0 := rfl
@[simp] theorem sumBy_cons {α} (f : α → Nat) (a : α) (l : List α) :
    sumBy f (a :: l) = f a + sumBy f l := by simp [sumBy]
@[simp] theorem sumBy_append {α} (f : α → Nat) (l₁ l₂ : List α) :
    sumBy f (l₁ ++ l₂) = sumBy f l₁ + sumBy f l₂ := by simp [sumBy, List.sum_append]

theorem sumBy_perm {α} (f : α → Nat) {l₁ l₂ : List α} (h : l₁.Perm l₂) :
    sumBy f l₁ = sumBy f l₂ := List.Perm.sum_nat (h.map f)

theorem sumBy_zero {α} (f : α → Nat) {l : List α} (h : ∀ a ∈ l, f a = 0) : sumBy f l = 0 := by
  induction l with
  | nil => rfl
  | cons a l ih =>
    simp only [sumBy_cons]
    rw [h a (by simp), ih (fun b hb => h b (by simp [hb]))]

theorem sumBy_congr {α} {f g : α → Nat} {l : List α} (h : ∀ a ∈ l, f a = g a) :
    sumBy f l = sumBy g l := by
  induction l with
  | nil => rfl
  | cons a l ih =>
    simp only [sumBy_cons]
    rw [h a (by simp), ih (fun b hb => h b (by simp [hb]))]

end Ickb
