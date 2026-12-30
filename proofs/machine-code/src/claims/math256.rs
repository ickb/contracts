//! The checked 256-bit numbers of Limit Order (C256): add, sub, mul, compare, the zero test and the two conversions,
//! for all operands. `mul` multiplies by hand, limb by limb: the products of limbs stay unknown and the solver checks
//! the carries.
use crate::engine::*;

/// The registers a row of the multiplication ends in, and where it ends.
struct Row {
    end: u64,
    takes: &'static [usize],
    gives: &'static [usize],
}
const ROWS: [Row; 4] = [
    Row { end: 0x154ba, takes: &[], gives: &[T0, T1, T2, T4] },
    Row { end: 0x15526, takes: &[T0, T1, T2, T4], gives: &[T0, T1, T2, T4, T3] },
    Row { end: 0x1558c, takes: &[T1, T2, T4, T3], gives: &[T1, T2, T4, T3, A1] },
    Row { end: 0x155f4, takes: &[T2, T4, T3, A1], gives: &[A2, T4, T3, A1] },
];

struct Operands {
    a: Place,
    b: Place,
    out: Place,
    x: Bv,
    y: Bv,
}

fn operands() -> Operands {
    let [a, b, out] = ["a", "b", "o"].map(|name| Block::new(name).at(0));
    let (x, y) = (a.block.untouched_number(0, 32), b.block.untouched_number(0, 32));
    Operands { a, b, out, x, y }
}

impl Operands {
    /// It returns, writes only its result and leaves the operands alone.
    fn returned(&self, s: &State) {
        returned_writing(s, &[&self.out.block]);
        assert!(s.written(&self.out.block).iter().all(|o| (0..32).contains(o)), "writes behind its result");
    }

    /// Either it fits and this is the result, or it doesn't and the code panics.
    fn result_or_panic(&self, ends: &[State], fits: &Bool, value: &Bv, what: &str) {
        assert!([PANIC, RETURN].iter().all(|pc| ends.iter().any(|s| s.pc == *pc)), "{what}: both can happen");
        for s in ends {
            if s.pc == PANIC {
                holds(&fits.not(), &s.path, what);
            } else {
                self.returned(s);
                holds(&all(&[fits.clone(), s.number(&self.out, 32).eq(value)]), &s.path, what);
            }
        }
    }
}

pub fn prove(files: &Files) -> Vec<Statement> {
    let code = Code::new(files, Script::LimitOrder);
    let at = code.at;
    let o = operands();
    let mut ex = code.exec::<()>();
    let mut run = |f: u64, arguments: &[Value]| ex.run(enter(f, arguments.iter().cloned()));
    let [a, b, out] = [&o.a, &o.b, &o.out].map(Value::from);

    let ends = run(at.add, &[out.clone(), a.clone(), b.clone()]);
    o.result_or_panic(&ends, &o.y.bvule(o.x.bvnot()), &(&o.x + &o.y), "add");
    let ends = run(at.sub, &[out.clone(), a.clone(), b.clone()]);
    o.result_or_panic(&ends, &o.x.bvuge(&o.y), &(&o.x - &o.y), "sub");
    let order = o.x.eq(&o.y).ite(&number(0, 8), &o.x.bvult(&o.y).ite(&number(255, 8), &number(1, 8)));
    for s in run(at.partial_cmp, &[a.clone(), b]) {
        o.returned(&s);
        holds(&s.regs[A0].term().extract(7, 0).eq(&order), &s.path, "compare");
    }
    for s in run(at.is_zero, &[a]) {
        o.returned(&s);
        holds(&s.regs[A0].eq(yes_or_no(&o.x.eq(0))), &s.path, "zero test");
    }
    let (u, v) = (unknown("u", 64), unknown("v", 64));
    for (f, value) in [(at.from_u64, wide(&u, 256)), (at.from_u128, wide(&v.concat(&u), 256))] {
        for s in run(f, &[out.clone(), (&u).into(), (&v).into()]) {
            o.returned(&s);
            holds(&s.number(&o.out, 32).eq(value.clone()), &s.path, "conversion");
        }
    }
    let text =
        "C256 add and sub give the exact result or panic if it doesn't fit, compare orders all 256 bits, plus the \
        zero test and conversions, for all operands";
    vec![Statement::new("c256", text).with(code.script, [&ex])]
}

/// The rows of the multiplication are proven apart, since each takes minutes.
pub const PRODUCT_PARTS: usize = 4;

/// Each row adds a * b_k to the limbs k to k + 3 found so far, whatever they are, and gives the limbs k to k + 4. The
/// products a_j * b_k stay unknown, up to the most a product of two limbs can be.
pub fn prove_product(files: &Files, part: usize) -> Vec<Statement> {
    let code = Code::new(files, Script::LimitOrder);
    const WIDTH: u32 = 328;
    let limb = |name: &str, i: usize| Int::new_const(format!("{name}{i}"));
    let sum = |terms: Vec<Int>| Int::add(&terms);
    let [xs, ys] = ["x", "y"].map(|name| [0, 1, 2, 3].map(|i| limb(name, i)));
    let value = |limbs: &[Int]| sum((0..4).map(|i| &limbs[i as usize] * power(64 * i)).collect());
    let row = |k: usize| sum((0..4).map(|j| &xs[j as usize] * &ys[k] * power(64 * j)).collect());
    let rows = sum((0..4).map(|k| row(k as usize) * power(64 * k)).collect());
    holds(&(value(&xs) * value(&ys)).eq(rows), &[], "the rows sum to the product");
    let (x, y, most) = (&xs[0], &ys[0], Int::from_u64(u64::MAX));
    let limbs = [x.ge(0), x.le(&most), y.ge(0), y.le(&most)];
    holds(&(x * y).le(&most * &most), &limbs, "the most a product of limbs can be");

    let o = operands();
    let mut ex = code.exec::<()>().stop_at(ROWS.map(|row| row.end)).opaque(Products::OfUnknowns, false);
    let mut s = enter(code.at.mul, [&o.out, &o.a, &o.b].map(Value::from));
    let limb = |v: &Bv, i: usize| Value::of(v.extract(64 * i as u32 + 63, 64 * i as u32));
    let product_of = |j: usize, k: usize| product(&limb(&o.x, j), &limb(&o.y, k), Products::OfUnknowns);
    let sum = |limbs: &[Bv]| {
        let terms = (0u64..).zip(limbs).map(|(i, v)| wide(v, WIDTH) << (64 * i));
        terms.fold(number(0, WIDTH), |sum, v| sum + v)
    };
    let products: Vec<Bv> = (0..4).map(|j| unknown(format!("p{j}"), 128)).collect();
    let most = products.iter().map(|p| p.bvule(number(u64::MAX as u128 * u64::MAX as u128, 128))).collect::<Vec<_>>();
    for (k, row) in ROWS.iter().enumerate() {
        let before: Vec<Bv> = (0..row.takes.len()).map(|j| unknown(format!("before{k}_{j}"), 64)).collect();
        for (r, v) in row.takes.iter().zip(&before) {
            s.regs[*r] = v.into();
        }
        s = ex.run_to_one(s);
        assert!(s.pc == row.end && s.path.is_empty(), "row {k} ends");
        let real: Vec<Bv> = (0..4).map(|j| product_of(j, k)).collect();
        let mut gives: Vec<Bv> = row.gives.iter().map(|r| s.regs[*r].term()).collect();
        if k == 0 {
            gives.insert(0, low(&real[0])); // limb 0 is computed again at the very end
        }
        if k == 3 {
            gives.push(s.regs[A4].term() - s.regs[A3].term()); // limb 7 is a4 plus a carry, with a3 = -carry
        }
        let as_unknown: Vec<(&Bv, &Bv)> = real.iter().zip(&products).collect();
        let gives: Vec<Bv> = gives.iter().map(|v| v.substitute(&as_unknown)).collect();
        if k == part {
            holds_within(&sum(&gives).eq(sum(&before) + sum(&products)), &most, format!("mul row {k}"), 3_600_000);
        }
    }
    let names = [
        (T0, "limb1"),
        (T1, "limb2"),
        (A2, "limb3"),
        (T4, "limb4"),
        (T3, "limb5"),
        (A1, "limb6"),
        (A4, "top"),
        (A3, "minus_carry"),
    ];
    let [one, two, three, four, five, six, top, minus_carry] = names.map(|(r, name)| {
        let v = unknown(name, 64);
        s.regs[r] = (&v).into();
        v
    });
    let fits = all(&[four.eq(0), five.eq(0), six.eq(0), (top - minus_carry).eq(0)]);
    let value = three.concat(two).concat(one).concat(low(&product_of(0, 0)));
    o.result_or_panic(&ex.run(s), &fits, &value, "mul");
    let text = "C256 mul gives the exact product below 2^256, else panics, for all operands";
    vec![Statement::new("c256_mul", text).with(code.script, [&ex])]
}
