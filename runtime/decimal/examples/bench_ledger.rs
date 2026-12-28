use std::hint::black_box;
use velo_rt_decimal::Decimal;

fn run_ledger(n: i64) -> Decimal {
    let mut balance = Decimal::parse_str("0.0000").unwrap();
    let mut unit = Decimal::parse_str("0.10").unwrap();
    let tax_rate = Decimal::parse_str("0.18").unwrap();
    let step = Decimal::parse_str("0.01").unwrap();
    for _ in 0..n {
        let tax = unit.checked_mul(tax_rate).unwrap();
        let gross = unit.checked_add(tax).unwrap();
        balance = balance.checked_add(gross).unwrap();
        unit = unit.checked_add(step).unwrap();
    }
    balance
}

fn main() {
    println!("{}", run_ledger(black_box(50_000)));
}
