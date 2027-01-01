#!/bin/sh
# Builds the proofs, compares the model with the deployed binaries, then weakens one rule at a
# time to show that each gets caught. usage: run.sh [proofs|compare|controls], all three by default.
# Needs podman and, past `proofs`, the Rust toolchain of scripts/tests. Works in a new folder from
# mktemp: the checkout only gains the cargo target directory.
set -u
STEP=${1:-all}
HERE=$(cd "$(dirname "$0")" && pwd) || exit 1
IMAGE=localhost/ickb-lean:4.37.1
WORK=$(mktemp -d) || exit 1
mkdir -p "$WORK/dumps" || exit 1
echo "working in $WORK, removed at the end of a clean run"
podman image exists "$IMAGE" || podman build -t "$IMAGE" -f "$HERE/Containerfile" "$HERE" || exit 1

# A copy of the Lean sources at $1, with one line of file $2 rewritten by the sed script $3.
sources() {
  mkdir -p "$1" && cp -r "$HERE/Ickb" "$HERE/Ickb.lean" "$HERE/Compare.lean" "$HERE/lakefile.toml" "$HERE/lean-toolchain" "$1/" || exit 1
  [ $# -eq 1 ] && return
  sed "$3" "$HERE/$2" > "$1/$2" || exit 1
  [ "$(diff "$HERE/$2" "$1/$2" | grep -c '^<')" = 1 ] || { echo "the rule to weaken is not one line of $2"; exit 1; }
}
# No network: the build fetches nothing.
lean() { dir=$1; shift; podman run --rm --network none --security-opt label=disable -v "$dir:/w" -v "$WORK/dumps:/d:ro" -w /w "$IMAGE" "$@"; }
# One run of the fuzzer, written with the exit codes the release binaries give.
dump() {
  [ -f "$WORK/dumps/$1.txt" ] || (cd "$HERE/../../scripts/tests" && ICKB_MODEL_DUMP="$WORK/dumps/$1.txt" ICKB_FUZZ_SEED=$2 \
    ICKB_FUZZ_CASES=${ICKB_FUZZ_CASES:-30000} ICKB_MODEL_MUTATIONS=$3 \
    cargo test -q --locked --release dump_fuzz_cases_for_the_lean_model -- --ignored --nocapture | grep "model dump") || exit 1
}

if [ "$STEP" = proofs ] || [ "$STEP" = all ]; then
  sources "$WORK/proofs"
  lean "$WORK/proofs" lake build > "$WORK/proofs.log" 2>&1 || { tail -30 "$WORK/proofs.log"; exit 1; }
  grep "axioms" "$WORK/proofs.log"
  # Every result of Axioms.lean is printed, with no name left once Lean's three are taken out.
  printed=$(grep -c "depends on axioms\|does not depend on any axioms" "$WORK/proofs.log")
  [ "$printed" = "$(grep -c '^#print axioms' "$HERE/Ickb/Axioms.lean")" ] || { echo "proofs: a result is missing"; exit 1; }
  if grep "depends on axioms" "$WORK/proofs.log" | sed 's/.*axioms: \[//; s/propext//; s/Classical\.choice//; s/Quot\.sound//; s/[], ]//g' | grep -q . \
    || grep -q "sorry" "$WORK/proofs.log"; then echo "proofs: an axiom beyond Lean's three"; exit 1; fi
  echo "proofs: $printed results, no axiom beyond Lean's three"
fi

if [ "$STEP" = compare ] || [ "$STEP" = all ]; then
  dump a 0x1c6bf0225eed0001 3
  dump b 0xc4a1f00d00000002 6
  sources "$WORK/compare"
  lean "$WORK/compare" lake build compare > "$WORK/compare.log" 2>&1 || { tail -30 "$WORK/compare.log"; exit 1; }
  lean "$WORK/compare" ./.lake/build/bin/compare /d/a.txt || exit 1
  lean "$WORK/compare" ./.lake/build/bin/compare /d/b.txt || exit 1
fi

# A weakened rule must stop the proofs. One of a script must also disagree with the binaries.
control() {
  controls=$((${controls:-0} + 1))
  dir="$WORK/controls/$controls"
  sources "$dir" "$2" "$3"
  caught="the proofs stop in"
  if [ "${4:-}" = script ]; then
    lean "$dir" lake build compare > "$dir/compare.log" 2>&1 || { tail -30 "$dir/compare.log"; exit 1; }
    if lean "$dir" ./.lake/build/bin/compare /d/a.txt > "$dir/compared.log"; then echo "$1: NOT CAUGHT, the comparison still agrees"; exit 1; fi
    caught="the comparison has$(tail -1 "$dir/compared.log" | sed 's/.*on exit codes//') disagreements, $caught"
  fi
  if lean "$dir" lake build > "$dir/proofs.log" 2>&1; then echo "$1: NOT CAUGHT, the proofs still build"; exit 1; fi
  echo "$1: caught, $caught $(grep '^error: Ickb/' "$dir/proofs.log" | head -1 | cut -d: -f2 | tr -d ' ')"
}
if [ "$STEP" = controls ] || [ "$STEP" = all ]; then
  dump a 0x1c6bf0225eed0001 3
  control "iCKB Logic without its receipt check" Ickb/Logic.lean '/throw RECEIPT_MISMATCH$/d' script
  control "xUDT without its amount check" Ickb/Xudt.lean 's/=> decide (o ≤ i)$/=> true/' script
  control "Limit Order without its value check" Ickb/Order.lean 's/if i\.ckb \* r\.ckbMul + i\.udt \* r\.udtMul > .* then$/if false then/' script
  control "Owned Owner without its owner count" Ickb/Owned.lean 's/a\.owned k != 1 || a\.owner k != 1/a.owned k != 1/' script
  control "a chain where a transaction hash may repeat" Ickb/Step.lean 's/fresh : t\.hash ∉ .*$/fresh : True/'
  control "added cells of any type" Ickb/Funded.lean 's/^  c\.type = none ∧ ¬ isIckbCode c\.lock/  True ∧ ¬ isIckbCode c.lock/'
  control "added cells under any lock" Ickb/Funded.lean 's/^  c\.type = none ∧ ¬ isIckbCode c\.lock/  c.type = none ∧ True/'
  echo "controls: all $controls caught"
fi
rm -rf "${WORK:?}"
