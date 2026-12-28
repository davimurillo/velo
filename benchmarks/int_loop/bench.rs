use std::hint::black_box;

fn compute(n: i64) -> i64 {
    let mut acc: i64 = 1;
    let mut i: i64 = 1;
    while i <= n {
        acc = (acc * 16807) % 2147483647;
        i += 1;
    }
    acc
}

fn main() {
    println!("{}", compute(black_box(20_000_000)));
}
