// Benchmark 3 (Rust reference): manual fixed-scale i128 cents with HALF_EVEN division by 3.
fn div_half_even(a: i128, d: i128) -> i128 {
    let mut q = a / d;
    let r = (a % d).abs();
    let twice = 2 * r;
    if twice > d || (twice == d && q & 1 != 0) {
        q += if a < 0 { -1 } else { 1 };
    }
    q
}

fn run_installments(n: i64) -> i128 {
    let mut total: i128 = 0;
    let mut amount: i128 = 1000; // 10.00 (scale 2)
    let mut i: i64 = 1;
    while i <= n {
        total += div_half_even(amount, 3);
        amount += 7; // + 0.07
        i += 1;
    }
    total
}

fn main() {
    let n = std::hint::black_box(20_000i64);
    let t = run_installments(n);
    println!("{}.{:02}", t / 100, t % 100);
}
