// Benchmark 2 (Rust reference): manual fixed-scale i128 (scale=4), no dynamic scale alignment.
fn run_ledger(n: i64) -> i128 {
    let mut balance: i128 = 0;
    let mut unit: i128 = 10; // 0.10 (scale 2)
    let tax_rate: i128 = 18; // 0.18 (scale 2)
    let mut i: i64 = 1;
    while i <= n {
        let gross = unit * 100 + unit * tax_rate; // scale 4
        balance += gross;
        unit += 1;
        i += 1;
    }
    balance
}

fn main() {
    let n = std::hint::black_box(50_000i64);
    let b = run_ledger(n);
    println!("{}.{:04}", b / 10_000, b % 10_000);
}
