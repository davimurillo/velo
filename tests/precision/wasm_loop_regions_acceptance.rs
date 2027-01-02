//! Acceptance tests for WASM loop regions (`VELO-SPEC-045`): a long loop releases what its past
//! iterations allocated, and everything still reachable survives. The native backend does not
//! share this code, so parity checks every result. Memory is released every 256 KiB or more, so each
//! iteration also allocates a discarded text (`pad`) to force many releases.

use std::process::Command;
use velo_acceptance_tests::{assert_wasm_and_native_parity, compile_and_run};
use velo_driver::{CompileOptions, compile_source_to_wasm, find_wasmtime};

fn parity(name: &str, source: &str) -> String {
    let out = assert_wasm_and_native_parity(name, source, CompileOptions::default());
    assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

/// AT-46a: each iteration allocates a 64 KiB text, so 100,000 of them would need 6 GiB, more than
/// WASM can address.
#[test]
fn at46a_a_loop_allocating_more_than_4_gib_completes() {
    let src = r#"import std::text { repeat }

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let base = repeat("x", 65536)
    let mut total = 0
    let mut last = ""
    for i in 0..100000 {
        last = base + "!"
        total = total + last.len()
    }
    print(total)
    print(last.len())
    return Ok(())
}
"#;
    let out = compile_and_run("at46a", src, CompileOptions::default());
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "6553700000\n65537\n");
}

/// AT-46b: accumulators of every movable kind survive many releases, in nested loops with
/// `continue` and `break`.
#[test]
fn at46b_accumulators_survive_the_releases() {
    let src = r#"import std::text { repeat }

struct Line {
    name: String,
    total: Decimal,
    tag: Option<String>,
}

struct Bag {
    items: Vec<String>,
    lines: Vec<Line>,
    count: Int64,
}

fn make(i: Int64) -> Result<Line, Error> {
    return Ok(Line { name: "n" + i.to_string(), total: 1.25, tag: None })
}

fn add(v: &mut Vec<String>, i: Int64) -> Decimal {
    v.push("item" + i.to_string())
    return 1.5 * 2.0
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let base = repeat("x", 2048)
    let mut padded = 0
    let mut bag = Bag { items: Vec::<String>::new(), lines: Vec::<Line>::new(), count: 0 }
    let mut names = Vec::<String>::new()
    let mut totals = Vec::<Decimal>::new()
    let mut best: Option<String> = None
    let mut line = make(0)?
    let mut sum = 0.0
    let mut text = ""
    for i in 0..300 {
        let mut local = Vec::<String>::new()
        for j in 0..200 {
            let pad = base + "!"
            padded = padded + pad.len()
            let l = make(i * 200 + j)?
            if j % 7 == 3 { continue }
            if j > 190 { break }
            local.push(l.name + "/" + j.to_string())
            sum = sum + l.total
            text = l.total.to_string() + "-" + j.to_string()
        }
        if i % 60 == 0 {
            sum = sum + add(&mut names, i)
            totals.push(sum * 1.1)
            bag.items.push("b" + text)
            bag.lines.push(Line { name: "l" + i.to_string(), total: sum, tag: Some(local[2] + "?") })
            best = Some(local[1] + "*")
            line.name = line.name + "+" + i.to_string()
            line.total = line.total * 1.5
        }
        bag.count = bag.count + local.len()
    }
    for n in names { print(n) }
    for t in totals { print(t) }
    for b in bag.items { print(b) }
    for l in bag.lines {
        print(l.name + " " + l.total.to_string())
        print(l.tag.unwrap())
    }
    print(bag.count)
    print(padded)
    print(best.unwrap())
    print(line.name)
    print(line.total)
    print(sum)
    print(text)
    return Ok(())
}
"#;
    let out = parity("at46b", src);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(&lines[..5], ["item0", "item60", "item120", "item180", "item240"]);
    assert_eq!(lines[10], "b1.25-190");
    assert!(lines.contains(&"49200"), "{out}");
    assert!(lines.contains(&"118022400"), "{out}");
    assert!(lines.contains(&"n0+0+60+120+180+240"), "{out}");
    assert!(lines.contains(&"n48001/1*"), "{out}");
}

/// AT-46c: a value too large for a register switches to the exact engine in the middle of the
/// loop; boxes made at that moment are moved like any other.
#[test]
fn at46c_deoptimization_inside_a_releasing_loop() {
    let src = r#"import std::text { repeat }

fn main() effects [io.stdout] {
    let base = repeat("x", 4096)
    let mut padded = 0
    let rate = 1.5 * 2.0
    let mut sum = 0.00
    let mut big = 1.0
    let mut label = ""
    for i in 0..20000 {
        let pad = base + "!"
        padded = padded + pad.len()
        if i == 5000 { big = 99999999999999999999.5 }
        sum = sum + big * rate
        label = sum.to_string() + "@" + i.to_string()
    }
    print(sum)
    print(rate)
    print(label)
    print(padded)
}
"#;
    assert_eq!(
        parity("at46c", src),
        "4499999999999999999992500.000\n3.00\n4499999999999999999992500.000@19999\n81940000\n"
    );
}

/// AT-46d: memory the loop cannot prove to be its own is never released under a live value.
#[test]
fn at46d_shared_memory_is_left_alone() {
    let src = r#"import std::text { repeat }

fn fill(out: &mut Vec<String>, n: Int64) -> Int64 {
    for i in 0..n {
        let pad = "y" + repeat("x", 2048)
        let t = "long text number " + i.to_string()
        if i % 5000 == 0 { out.push(t) }
    }
    return out.len()
}

fn main() effects [io.stdout] {
    let mut out = Vec::<String>::new()
    let mut seen = HashMap::<String, String>::new()
    let n = fill(&mut out, 20000)
    for i in 0..20000 {
        let pad = "y" + repeat("x", 2048)
        let t = "value " + i.to_string()
        if i % 5000 == 0 { seen.insert(t, "k" + i.to_string()) }
    }
    print(n)
    for o in out { print(o) }
    for k in seen.keys() { print(k) }
    for v in seen.values() { print(v) }
}
"#;
    assert_eq!(
        parity("at46d", src),
        "4\nlong text number 0\nlong text number 5000\nlong text number 10000\n\
         long text number 15000\nvalue 0\nvalue 5000\nvalue 10000\nvalue 15000\nk0\nk5000\n\
         k10000\nk15000\n"
    );
}

/// AT-46e: a long loop fits in the memory of a small device. 3 million iterations build a
/// `Result`, a `struct` and a text each, with WASM memory capped at 1 MiB.
#[test]
fn at46e_a_long_loop_fits_in_1_mib() {
    let src = r#"struct Reading { value: Decimal, sensor: Int64 }

fn read(i: Int64) -> Result<Reading, Error> {
    return Ok(Reading { value: 21.5, sensor: i % 7 })
}

fn main() -> Unit effects [io.stdout] {
    let mut total = 0
    let mut letters = 0
    for i in 0..3000000 {
        let mut r = read(i).unwrap()
        r.sensor = r.sensor + 1
        total = total + r.sensor
        let line = "sensor " + r.sensor.to_string()
        letters = letters + line.len()
    }
    print(total)
    print(letters)
}
"#;
    let compiled = compile_source_to_wasm("at46e", src, CompileOptions::default());
    let path = std::env::temp_dir().join(format!("velo_at46e_{}.wasm", std::process::id()));
    std::fs::write(&path, compiled.wasm_bytes.as_ref().expect("compiles")).unwrap();
    let out = Command::new(find_wasmtime().expect("wasmtime"))
        .args(["run", "-W", "max-memory-size=1048576"])
        .arg(&path)
        .output()
        .unwrap();
    let _ = std::fs::remove_file(&path);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "11999994\n24000000\n");
}
