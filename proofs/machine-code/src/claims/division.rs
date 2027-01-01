//! The 128-bit division in iCKB Logic (__udivti3): floor(n / d) for every 128-bit n and every 64-bit d but 0.
//!
//! The machine code runs from cut to cut with every register unknown. A solver can't take on a 128-bit division whole.
//! So a product of two unknowns stays one unknown 128-bit value per pair of factors, a hardware quotient comes with the
//! definition of division, and what is left of the argument is a few lemmas over the integers, each checked on its own.
//!
//! Throughout, q is the quotient built so far and r what is left. The code never holds q*d, so each part proves how q
//! and r move together, and the lemma `step` turns that into q*d + r = n. That last step is argued here, not by the
//! solver.
use crate::engine::*;

// where the two leading-zero counts are known, and the cuts in the loop
const COUNTS: [u64; 2] = [0x1da96, 0x1db48];
const LOOP: u64 = 0x1dce2;
const SUBTRACTED: u64 = 0x1dd80;
const COUNTED: u64 = 0x1de36;
/// The three hardware divisions of the case d < 2^32 lie from here on.
const THREE_DIVISIONS: u64 = 0x1dbac;
const ONE_DIVISION: u64 = 0x1db58;

/// So wide that nothing below wraps around.
fn w(v: &Bv) -> Bv {
    wide(v, 256)
}

/// 128 bits.
fn half(v: &Bv) -> Bv {
    wide(v, 128)
}

fn times(a: &Bv, b: &Bv) -> Bv {
    w(&product(&a.into(), &b.into(), Products::OfUnknowns))
}

/// `count` is the number of leading zeros of the 128-bit x, 128 for 0.
fn leading_zeros(x: &Bv, count: &Bv) -> Bool {
    let top = x.bvlshr(half(&(number(127, 64) - count))).eq(1);
    all(&[count.bvule(128), x.eq(0).ite(&count.eq(128), &all(&[count.bvult(128), top]))])
}

/// Dividend and divisor of a hardware division.
fn operands(quotient: &Bv) -> (Bv, Bv) {
    let [x, y] = &quotient.children()[..] else { panic!("a quotient") };
    (x.as_bv().unwrap(), y.as_bv().unwrap())
}

/// The hardware divisions in these terms.
fn divisions(terms: &[&Bv]) -> Vec<Bv> {
    let (mut seen, mut found) = (std::collections::HashSet::new(), vec![]);
    let mut open: Vec<z3::ast::Dynamic> = terms.iter().map(|t| z3::ast::Dynamic::from_ast(*t)).collect();
    while let Some(t) = open.pop() {
        if seen.insert(id(&t)) {
            open.extend(t.children());
            if t.is_app() && t.decl().name() == "quotient" {
                found.push(t.as_bv().unwrap());
            }
        }
    }
    found
}

/// What makes h the quotient of x and y: h*y <= x < h*y + y.
fn definition(h: &Bv) -> Bool {
    let (x, y) = operands(h);
    let p = times(h, &y);
    y.eq(0).not().implies(all(&[p.bvule(w(&x)), w(&x).bvult(&p + w(&y))]))
}

/// The dividend and the divisor, and the counts of leading zeros: `zeros_d` of d, `zeros` of what is left.
struct Numbers {
    n: Bv,
    d: Bv,
    zeros_d: Bv,
    zeros: Bv,
}

impl Numbers {
    fn new() -> Numbers {
        Numbers { n: unknown("n", 128), d: unknown("d", 64), zeros_d: unknown("LD", 64), zeros: unknown("LN", 64) }
    }

    /// d isn't 0 and fits 64 bits.
    fn divisor(&self) -> Vec<Bool> {
        vec![self.d.eq(0).not(), leading_zeros(&half(&self.d), &self.zeros_d), self.zeros_d.bvuge(64)]
    }

    /// x without its low 64 - LN bits.
    fn cut(&self, x: &Bv) -> Bv {
        low(&x.bvlshr(half(&(number(64, 64) - &self.zeros))))
    }

    fn near(&self) -> Bool {
        (&self.zeros_d - &self.zeros).bvult(32)
    }

    /// With r and d cut at the same bit, their leading zeros less than 32 apart, the quotient h of what is left of them
    /// is right or one too large: h*d <= r + d and r < h*d + d. Returns the condition, the claim and h.
    fn estimate(&self, r: &Bv) -> (Bool, Bool, Bv) {
        let h = quotient(&self.cut(r), &self.cut(&half(&self.d)));
        let mut condition = self.divisor();
        condition.extend([leading_zeros(r, &self.zeros), self.zeros.bvult(64), self.zeros_d.bvule(95), self.near()]);
        (all(&condition), self.right_or_one_larger(&h, r), h)
    }

    fn right_or_one_larger(&self, h: &Bv, r: &Bv) -> Bool {
        let p = times(h, &self.d);
        all(&[p.bvule(w(r) + w(&self.d)), w(r).bvult(p + w(&self.d))])
    }

    /// Proves the goal for each value of the two counts apart: a shift by a known number is easy, by an unknown one
    /// not. `facts` are lemmas that hold for these values. `ranges`: (unknown, all its values, those to look at here).
    fn case_by_case(
        &self,
        goal: &Bool,
        given: &[Bool],
        facts: &[Bool],
        ranges: &[(&Bv, std::ops::Range<u64>, Vec<u64>)],
        what: &str,
    ) {
        let mut cases = vec![vec![]];
        for &(count, ref every, ref here) in ranges {
            holds(&any(&every.clone().map(|v| count.eq(v)).collect::<Vec<_>>()), given, format!("{what}: every count"));
            let one_more =
                |case: &Vec<(Bv, Bv)>, v: &u64| [&case[..], &[(count.clone(), number(*v as u128, 64))]].concat();
            cases = cases.iter().flat_map(|case| here.iter().map(move |v| one_more(case, v))).collect();
        }
        for case in cases {
            let known: Vec<(&Bv, &Bv)> = case.iter().map(|(from, to)| (from, to)).collect();
            let here: Vec<Bool> = given.iter().chain(facts).map(|c| c.substitute(&known).simplify()).collect();
            if !here.iter().any(|c| c.as_bool() == Some(false)) {
                holds(&goal.substitute(&known), &here, format!("{what} {case:?}"));
            }
        }
    }
}

/// Lemma `larger` for these: a <= b*2^k makes h*a <= (h*b)*2^k. Without b, a <= 2^k makes h*a <= h*2^k.
fn larger(h: &Bv, a: &Bv, b: Option<&Bv>, k: &Bv) -> Bool {
    let (one, k) = (number(1, 256), w(k));
    let (bound, product) = b.map_or((one, w(h)), |b| (w(b), times(h, b)));
    w(a).bvule(bound << &k).implies(times(h, a).bvule(product << k))
}

fn lemmas() {
    let [a, b, h, k, q, q2, r, r2, n, e] = ["a", "b", "h", "K", "q", "Q", "r", "R", "N", "e"].map(Int::new_const); // e is d
    let natural = [&a, &b, &h, &k, &q, &q2, &r, &r2, &n, &e].map(|x| x.ge(0));
    let (one, word) = (Int::from_u64(1), Int::from_u64(1 << 32));
    // larger: used as h*a <= (h*b)*2^k with K = 2^k
    let bounded = [a.ge(0), b.ge(0), h.ge(0), k.ge(0), a.le(&b * &k)];
    let larger = all(&bounded).implies((&h * &a).le(&h * (&b * &k)));
    holds(&z3::ast::forall_const(&[&a, &b, &h, &k], &[], &larger), &[], "lemma larger");
    holds(&(&h * (&b * &k)).eq((&h * &b) * &k), &[], "lemma larger, regrouped");
    holds(&(&h * (&a * &k + &b)).eq((&h * &a) * &k + &h * &b), &[], "lemma split");
    // step: the quotient grows by h*K, or by h - 1, and its product with d grows to match
    holds(&((&q + &h * &k) * &e).eq(&q * &e + (&h * &e) * &k), &[], "lemma step");
    holds(&((&q + &h - &one) * &e).eq(&q * &e + &h * &e - &e), &[], "lemma step, one less");
    // a quotient whose product fits in 128 bits fits too, so the machine's q is the real one
    let next = &n + &one;
    let fits = all(&[(&q * &e).le(&n), e.ge(1), q.ge(&next)]);
    holds(&fits.implies(all(&[(&next * &e).le(&q * &e), (&next * &e).ge(&next)])), &natural, "lemma fits");
    // h*d <= x < d*2^32 makes h < 2^32
    holds(&all(&[(&h * &e).le(&a), a.lt(&e * &word), h.ge(&word)]).not(), &natural, "lemma digit");
    // q*d + r = n with r < d has one solution
    let more = &q2 + &one;
    holds(&all(&[q.ge(&more), e.gt(0)]).implies((&q * &e).ge(&more * &e)), &natural, "lemma unique, order");
    let (qe, q2e) = (Int::new_const("qe"), Int::new_const("Qe"));
    let two = [(&qe + &r).eq(&n), (&q2e + &r2).eq(&n), r.lt(&e), r2.lt(&e)];
    holds(&qe.ge(&q2e + &e).not(), &[&natural[..], &two].concat(), "lemma unique");
}

pub const ESTIMATE_PARTS: usize = 3;

/// The estimate of a digit, for the pairs of leading-zero counts of this part.
pub fn prove_estimate(part: usize) -> Vec<Statement> {
    let v = Numbers::new();
    let (condition, claim, h) = v.estimate(&unknown("x", 128));
    let (d, (_, dt)) = (&v.d, operands(&h));
    let s = number(64, 64) - &v.zeros;
    let rest = (d & (number(u64::MAX as u128, 64) << &s).bvnot()).simplify(); // d = dt * 2^s + rest
    let m = number(127, 64) - &v.zeros_d - &s; // 2^m <= dt
    let one = number(1, 256);
    let facts = [
        definition(&h),
        times(&h, d).eq((times(&h, &dt) << w(&s)) + times(&h, &rest)),
        larger(&h, &rest, None, &s),
        (one << w(&m)).bvule(w(&dt)).implies((w(&h) << w(&m)).bvule(times(&h, &dt))),
    ];
    let goal = all(&[w(d).eq((w(&dt) << w(&s)) + w(&rest)), claim]);
    let of_part = (64 + part as u64..96).step_by(ESTIMATE_PARTS).collect();
    let ranges = [(&v.zeros, 33..64, (33..64).collect()), (&v.zeros_d, 64..96, of_part)];
    v.case_by_case(&goal, &[condition], &facts, &ranges, "estimate");
    let text =
        "the estimate of a digit in the division is right or one too large, for every pair of leading-zero counts";
    vec![Statement::new(format!("estimate {part}/{ESTIMATE_PARTS}"), text)]
}

/// Which of the watched addresses a path went through.
#[derive(Clone, Default)]
struct Passed(Vec<u64>);
type State = crate::engine::State<Passed>;

fn pair(s: &State, high: usize, low: usize) -> Bv {
    s.regs[high].term().concat(s.regs[low].term())
}

/// The quotient and the rest at the return.
fn answer(s: &State) -> (Bv, Bv) {
    let out = Block::new("out");
    returned_writing(s, &[&out]);
    assert_eq!(s.written(&out), (0..32).collect(), "its result, and nothing else");
    (s.number(&out.at(0), 16), s.number(&out.at(16), 16))
}

impl Numbers {
    /// q1 is q0 plus the digit h, or h - 1, and r1 what is left of r0, below d.
    fn last_digit(
        &self,
        (q1, r1): &(Bv, Bv),
        (q0, r0): (&Bv, &Bv),
        h: &Bv,
        given: &[Bool],
        estimated: bool,
        what: &str,
    ) {
        let p = times(h, &self.d);
        let near = self.right_or_one_larger(h, r0);
        if estimated {
            let (condition, claim, h0) = self.estimate(r0);
            holds(&all(&[condition, h.eq(&h0)]), given, format!("{what}, an estimate"));
            holds(&near, &[claim, times(h, &self.d).eq(times(&h0, &self.d))], format!("{what}, near"));
        } else {
            holds(&near, given, format!("{what}, near"));
        }
        let right = all(&[p.bvule(w(r0)), w(r1).eq(w(r0) - &p), q1.eq(q0 + half(h))]);
        let one_less = all(&[h.eq(0).not(), w(r1).eq(w(r0) + w(&self.d) - &p), q1.eq(q0 + half(h) - 1u64)]);
        let goal = all(&[any(&[right, one_less]), r1.bvult(half(&self.d))]);
        holds(&goal, &[given, &[near, h.eq(0).implies(p.eq(0))]].concat(), what);
    }

    /// The same when the digit comes from the estimate.
    fn cut_digit(&self, answer: &(Bv, Bv), (q0, r0): (&Bv, &Bv), h: &Bv, given: &[Bool], what: &str) {
        let (top, dt) = operands(h);
        let cut = [top.eq(self.cut(r0)), dt.eq(self.cut(&half(&self.d)))];
        holds(&all(&[all(&cut), self.near(), dt.eq(0).not()]), given, format!("{what}, cut"));
        self.last_digit(answer, (q0, r0), h, &[given, &cut, &[definition(h)]].concat(), true, what);
    }

    fn zero_or_one(&self, (q1, r1): &(Bv, Bv), (q0, r0): (&Bv, &Bv), given: &[Bool], what: &str) {
        let d = half(&self.d);
        let one = all(&[q1.eq(q0 + 1u64), r1.eq(r0 - &d)]);
        let goal = r0.bvuge(&d).ite(&one, &all(&[q1.eq(q0), r1.eq(r0)]));
        holds(&all(&[goal, r1.bvult(&d)]), given, what);
    }

    /// d < 2^32: by hand in digits of 32 bits, each what is left and the next digit over d.
    fn three_digits(&self, (q1, r1): &(Bv, Bv), mut hs: Vec<Bv>, path: &[Bool]) {
        let d = &self.d;
        hs.sort_by_key(|h| divisions(&[h]).len());
        let [h1, h2, h3] = &hs[..] else { panic!("three divisions") };
        let [(x1, p1), (x2, p2), (x3, p3)] = [h1, h2, h3].map(|h| (w(&operands(h).0), times(h, d)));
        let divisors: Vec<Bool> = hs.iter().map(|h| operands(h).1.eq(d)).collect();
        holds(&all(&[operands(h1).0.eq(high(&self.n)), all(&divisors)]), path, "digits: the divisor is d");
        let mut given = path.to_vec();
        // equal factors, equal products
        given.extend(hs.iter().flat_map(|h| [definition(h), times(h, &operands(h).1).eq(times(h, d))]));
        let digit = |high, low| w(&self.n.extract(high, low));
        for goal in [x2.eq(((x1 - &p1) << 32u64) + digit(63, 32)), x3.eq(((&x2 - &p2) << 32u64) + digit(31, 0))] {
            holds(&goal, &given, "digits: the next dividend");
            given.push(goal);
        }
        for (h, x) in [(h2, &x2), (h3, &x3)] {
            holds(&x.bvult(w(d) << 32u64), &given, "digits: dividend below d*2^32");
            given.push(h.bvult(1u64 << 32)); // lemma digit
        }
        let sum = (p1 << 64u64) + (p2 << 32u64) + p3 + w(r1);
        holds(&all(&[w(&self.n).eq(sum), r1.bvult(half(d))]), &given, "digits: what is left");
        holds(&w(q1).eq((w(h1) << 64u64) + (w(h2) << 32u64) + w(h3)), &given, "digits: quotient");
    }

    /// The registers at the loop head, for this quotient, this rest and its leading zeros.
    fn loop_state(&self, s: &State, q: &Bv, r: &Bv, zeros: &Bv) -> Bool {
        let t0 = number(96, 64) - &self.zeros_d;
        all(&[
            leading_zeros(r, zeros),
            zeros.bvult(64),
            self.zeros_d.bvuge(64),
            self.zeros_d.bvule(95),
            s.regs[T2].eq(self.d.bvlshr(&t0) + 1u64),
            s.regs[T0].eq(t0),
            pair(s, A6, S4).eq(q),
            pair(s, A2, A1).eq(r),
            s.regs[A3].eq(&self.d),
            s.regs[A7].eq(&self.zeros_d),
        ])
    }
}

/// Registers that hold a constant all through the loop.
const CONSTANT: [usize; 8] = [T1, T3, T4, T5, T6, S2, S3, A4];

fn executor(code: &Code) -> Exec<Passed> {
    code.exec().opaque(Products::OfUnknowns, true)
}

pub fn prove(files: &Files) -> Vec<Statement> {
    lemmas();
    let (code, v) = (Code::new(files, Script::IckbLogic), Numbers::new());
    let (n, d, nothing) = (&v.n, &v.d, number(0, 128));
    let out = Block::new("out");

    // 1. The two leading-zero counts, then to a result or to the loop.
    let watch = |at: u64| {
        move |ex: &mut Exec<Passed>, mut s: State| {
            s.notes.0.push(at);
            let mut open = vec![];
            if ex.step(&mut s, &mut open) {
                open.push(s);
            }
            open
        }
    };
    let mut to_counts = executor(&code).stop_at(COUNTS);
    let mut to_loop = executor(&code).stop_at([LOOP]);
    for at in [ONE_DIVISION, THREE_DIVISIONS] {
        to_loop = to_loop.replace(at, watch(at));
    }
    let arguments = |first: Value| [first, low(n).into(), high(n).into(), d.into(), 0.into()];
    let mut s = enter(code.at.u128_div_rem, arguments(out.at(0).into()));
    s.path = vec![d.eq(0).not()];
    let mut loops = vec![];
    for mut head in to_counts.run(s) {
        assert_ne!(head.pc, RETURN);
        holds(&leading_zeros(&half(d), &head.regs[A7].term()), &head.path, "leading zeros of d");
        holds(&leading_zeros(n, &head.regs[S1].term()), &head.path, "leading zeros of n");
        (head.regs[A7], head.regs[S1]) = ((&v.zeros_d).into(), (&v.zeros).into());
        (head.regs[A5], head.regs[S0]) = (unknown("any_a5", 64).into(), unknown("any_s0", 64).into());
        head.path = [v.divisor(), vec![leading_zeros(n, &v.zeros)]].concat();
        for s in to_loop.run(head) {
            if s.pc == LOOP {
                loops.push(s);
                continue;
            }
            let answer = answer(&s);
            let hs = divisions(&[&answer.0, &answer.1]);
            let start = (&nothing, n);
            if hs.is_empty() {
                v.zero_or_one(&answer, start, &s.path, "n < 2*d");
                case("no digit");
            } else if s.notes.0.contains(&ONE_DIVISION) {
                v.last_digit(
                    &answer,
                    start,
                    &hs[0],
                    &[&s.path[..], &[definition(&hs[0])]].concat(),
                    false,
                    "both fit in 64 bits",
                );
                case("both fit in 64 bits");
            } else if s.notes.0.contains(&THREE_DIVISIONS) {
                v.three_digits(&answer, hs, &s.path);
                case("a divisor below 2^32");
            } else {
                v.cut_digit(&answer, start, &hs[0], &s.path, "few digits");
                case("few digits");
            }
        }
    }

    // 2. The loop. At its head q*d + r = n, LN counts r and is below 64, and t2 is the top 32 bits of d, plus 1.
    let constants = |s: &State| CONSTANT.map(|r| s.regs[r].known().expect("a constant"));
    assert_eq!(loops.len(), 2);
    let entry = loops[0].clone();
    for s in &loops {
        holds(&v.loop_state(s, &nothing, n, &s.regs[S1].term()), &s.path, "into the loop");
        assert_eq!(constants(s), constants(&entry));
    }
    let (q, r, t2) = (unknown("q", 128), unknown("r", 128), unknown("t2", 64));
    let t0 = number(96, 64) - &v.zeros_d;
    let in_loop = |pc: u64, path: &[Bool]| {
        let mut s = entry.clone();
        s.pc = pc;
        s.path = [&v.divisor(), &[v.zeros_d.bvule(95), t2.eq(d.bvlshr(&t0) + 1u64)][..], path].concat();
        for x in [A5, S0, S5, S6, S7, S8, S9, S10] {
            s.regs[x] = unknown(format!("any_x{x}"), 64).into();
        }
        let known = [(A1, low(&r)), (A2, high(&r)), (A3, d.clone()), (A7, v.zeros_d.clone()), (S1, v.zeros.clone())];
        for (x, value) in known.into_iter().chain([(T0, t0.clone()), (T2, t2.clone()), (A6, high(&q)), (S4, low(&q))]) {
            s.regs[x] = value.into();
        }
        s
    };
    let counted = leading_zeros(&r, &v.zeros);
    let mut to_subtracted = executor(&code).stop_at([SUBTRACTED]);
    let mut to_counted = executor(&code).stop_at([COUNTED]);
    let mut turns = 0;
    for mut s in to_subtracted.run(in_loop(LOOP, &[counted.clone(), v.zeros.bvult(64)])) {
        if s.pc == RETURN {
            let answer = answer(&s);
            let h = &divisions(&[&answer.0, &answer.1])[0];
            v.cut_digit(&answer, (&q, &r), h, &s.path, "loop, few digits left");
            case("loop, few digits left");
            continue;
        }
        turns += 1;
        let (h, k) = v.digit_taken_off(&s, &r, &t2);
        let r_next = unknown("r_next", 128);
        (s.regs[A1], s.regs[A2]) = (low(&r_next).into(), high(&r_next).into());
        for e in to_counted.run(s) {
            holds(&leading_zeros(&r_next, &e.regs[S1].term()), &e.path, "loop: leading zeros of what is left");
            let grown = pair(&e, A6, S4).eq(&q + (half(&h) << half(&k)));
            let rest = [
                pair(&e, A2, A1).eq(&r_next),
                e.regs[A3].eq(d),
                e.regs[A7].eq(&v.zeros_d),
                e.regs[T0].eq(&t0),
                e.regs[T2].eq(&t2),
            ];
            let given = [&e.path[..], &[k.bvult(64)]].concat();
            holds(&all(&[grown, all(&rest)]), &given, "loop: the quotient grows by h*2^k, the rest stays");
            assert_eq!(constants(&e), constants(&entry));
            case("loop, a digit");
        }
    }
    assert!(turns > 0);

    // 3. After the count: back to the head, or a last small division.
    let mut on = executor(&code).stop_at([LOOP]);
    for s in on.run(in_loop(COUNTED, &[counted])) {
        if s.pc == LOOP {
            holds(&v.loop_state(&s, &q, &r, &s.regs[S1].term()), &s.path, "loop: once more");
            assert_eq!(constants(&s), constants(&entry));
            continue;
        }
        let answer = answer(&s);
        match divisions(&[&answer.0, &answer.1]).first() {
            Some(h) => v.last_digit(
                &answer,
                (&q, &r),
                h,
                &[&s.path[..], &[definition(h)]].concat(),
                false,
                "loop: 64 bits left",
            ),
            None => v.zero_or_one(&answer, (&q, &r), &s.path, "loop: r < 2*d"),
        }
        case("loop, the last digit");
    }

    // 4. The wrapper hands the arguments on and returns the quotient.
    let result = unknown("quotient", 128);
    let (handed_on, given) = (arguments(0.into()), result.clone());
    let mut wrapper = code.exec::<Passed>().replace(code.at.u128_div_rem, move |ex, mut s| {
        assert!((1..5).all(|i| s.regs[A0 + i].same(&handed_on[i])), "hands its arguments on");
        let out = ex.place_in(&s, A0);
        s.store_words(&out, [low(&given), high(&given), ex.fresh("rest", 64), ex.fresh("rest", 64)]);
        vec![back(ex, s, &[])]
    });
    let s = wrapper.run_to_one(enter(code.at.udivti3, arguments(0.into()).into_iter().skip(1)));
    returned_writing(&s, &[]);
    holds(&pair(&s, A1, A0).eq(&result), &s.path, "wrapper");
    let text = "iCKB Logic: the 128-bit division is exact for every dividend and every 64-bit divisor but 0";
    vec![Statement::new("udivti3", text)
        .with(code.script, [&to_counts, &to_loop, &to_subtracted, &to_counted, &on, &wrapper])]
}

impl Numbers {
    /// A turn takes a digit h, from the top 64 bits of r over t2, off at bit k: r falls by (h*d)*2^k. Returns h and k.
    fn digit_taken_off(&self, s: &State, r: &Bv, t2: &Bv) -> (Bv, Bv) {
        let (d, zeros, zeros_d) = (&self.d, &self.zeros, &self.zeros_d);
        let h = s.regs[S8].term();
        let (top, t) = operands(&h);
        let t0 = number(96, 64) - zeros_d;
        let s0 = number(64, 64) - zeros;
        let k = &s0 - &t0;
        let at_k = k.bvult(64);
        let given = |more: &[Bool]| [&s.path[..], more].concat();
        let cut = top.eq(self.cut(r));
        holds(&all(&[cut.clone(), t.eq(t2), at_k.clone(), t2.eq(0).not()]), &s.path, "loop: the digit");
        let (p, pt) = (times(&h, d), times(&h, &t));
        holds(&p.bvule(&pt << w(&t0)), &given(&[t.eq(t2), larger(&h, d, Some(&t), &t0)]), "loop: d <= t2 * 2^t0");

        // it isn't too large: (h*d)*2^k <= (h*t2)*2^(t0 + k) = (h*t2)*2^s0 <= top*2^s0 <= r, one comparison at a time
        let (small, large, some) = (unknown("small", 192), unknown("large", 192), unknown("some", 128)); // any product
        for i in 0..64u64 {
            let shifted = (w(&small) << i).bvule(w(&large) << i);
            holds(&small.bvule(&large).implies(shifted), &[], format!("a shift by {i} keeps the order"));
        }
        let place = [&self.divisor()[..], &[zeros_d.bvule(95), zeros.bvult(64), at_k]].concat();
        let two_shifts = ((w(&some) << w(&t0)) << w(&k)).eq(w(&some) << w(&s0));
        self.case_by_case(
            &two_shifts,
            &place,
            &[],
            &[(zeros_d, 64..96, (64..96).collect())],
            "loop: two shifts are one",
        );
        let place = [&place[..], &[leading_zeros(r, zeros)]].concat();
        let top_of_r = (w(&self.cut(r)) << w(&s0)).bvule(w(r));
        self.case_by_case(
            &top_of_r,
            &place,
            &[],
            &[(zeros, 0..64, (0..64).collect())],
            "loop: the top of r is at most r",
        );
        let chain = [
            (&p << w(&k)).bvule((&pt << w(&t0)) << w(&k)),
            ((&pt << w(&t0)) << w(&k)).eq(&pt << w(&s0)),
            (&pt << w(&s0)).bvule(w(&top) << w(&s0)),
            (w(&top) << w(&s0)).bvule(w(r)),
        ];
        holds(&(&p << w(&k)).bvule(w(r)), &chain, "loop: the digit isn't too large");

        // the machine subtracts just that, shift by shift, k = LD - LN - 32, for any value of h*d
        let every: Vec<Bool> = (0..64u64).map(|i| (zeros_d - zeros - 32u64).eq(i)).collect();
        holds(&any(&every), &s.path, "loop: every shift");
        let (hd, any_hd) = (product(&(&h).into(), &d.into(), Products::OfUnknowns), unknown("any_hd", 128));
        let left = pair(s, A2, A1);
        for i in 0..64u64 {
            let here = left.substitute(&[(&hd, &any_hd)]).substitute(&[(zeros_d, &(zeros + (32 + i)))]);
            let taken = w(&any_hd) << i;
            holds(
                &w(&here.simplify()).eq(w(r) - &taken),
                &[taken.bvule(w(r))],
                format!("loop: subtraction at bit {i}"),
            );
        }
        let given = given(&[definition(&h), cut, h.eq(0).implies(pt.eq(0))]);
        holds(&h.eq(0).not(), &given, "loop: r shrinks, so the loop ends");
        (h, k)
    }
}
