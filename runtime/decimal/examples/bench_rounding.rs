use std::hint::black_box;
use velo_rt_decimal::{Decimal, RoundingMode};

fn run_installments(n: i64) -> Decimal {
    let mut total = Decimal::parse_str("0.00").unwrap();
    let mut amount = Decimal::parse_str("10.00").unwrap();
    let three = Decimal::parse_str("3.0").unwrap();
    let step = Decimal::parse_str("0.07").unwrap();
    for _ in 0..n {
        let installment = amount
            .checked_div_round(three, 2, RoundingMode::HalfEven)
            .unwrap();
        total = total.checked_add(installment).unwrap();
        amount = amount.checked_add(step).unwrap();
    }
    total
}

fn main() {
    println!("{}", run_installments(black_box(20_000)));
}
