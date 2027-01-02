//! Acceptance tests for memory release in native code (`VELO-SPEC-048`). Unoptimized builds release
//! as soon as they can and fill released memory with garbage, so a value released too early shows.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::CompileOptions;

fn velo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("target/debug/velo")
}

/// Runs a native program and returns its output and the most memory it was seen using, in KiB.
fn run_measured(name: &str, source: &str) -> (String, u64) {
    let dir = std::env::temp_dir().join(format!("velo_region_{name}_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let (src, exe) = (dir.join("p.velo"), dir.join("p"));
    fs::write(&src, source).unwrap();
    let built = Command::new(velo())
        .args(["build", "--target", "native"])
        .args([&src, &PathBuf::from("-o"), &exe])
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let mut child = Command::new(&exe).stdout(Stdio::piped()).spawn().unwrap();
    let mut peak = 0;
    while child.try_wait().unwrap().is_none() {
        let ps = Command::new("ps").args(["-o", "rss=", "-p", &child.id().to_string()]).output();
        let rss = String::from_utf8_lossy(&ps.unwrap().stdout).trim().parse().unwrap_or(0);
        peak = peak.max(rss);
        std::thread::sleep(Duration::from_millis(5));
    }
    let out = child.wait_with_output().unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{name}");
    (String::from_utf8_lossy(&out.stdout).into_owned(), peak)
}

/// AT-49a: long loops run in constant memory. These programs used 4.9 GB and 98 MB.
#[test]
fn at49a_long_loops_use_constant_memory() {
    let copies = r#"fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut v = Vec::<Int64>::new()
    for i in 0..1000 {
        v.push(i)
    }
    let mut t = 0
    for i in 0..200000 {
        let mut c = v.clone()
        c.push(i)
        t = t + c.len()
    }
    print(t)
    return Ok(())
}
"#;
    let texts = r#"fn label(i: Int64) -> Result<String, Error> {
    return Ok("id-" + i.to_string())
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut t = 0
    for i in 0..3000000 {
        t = t + label(i).unwrap().len()
    }
    print(t)
    return Ok(())
}
"#;
    for (name, source, expected) in
        [("copies", copies, "200200000\n"), ("texts", texts, "28888890\n")]
    {
        let (out, peak) = run_measured(name, source);
        assert_eq!(out, expected, "{name}");
        assert!(peak < 20 * 1024, "{name}: {peak} KiB");
    }
}

/// AT-49b: what is still in use survives: nested lists, texts inside structures, views of a text,
/// and lists that started to grow before the loop.
#[test]
fn at49b_values_in_use_survive_the_release() {
    let source = r#"struct Row { name: String, tags: Vec<String>, note: Option<String>, pair: (Int64, String) }

fn row(i: Int64) -> Row {
    return Row { name: "r" + i.to_string(), tags: ["a" + i.to_string()], note: None, pair: (i, "p" + i.to_string()) }
}

fn title(r: &Row) -> String {
    return r.name + ":" + r.pair.1
}

fn first_word(s: String) -> Option<String> {
    let parts = s.to_upper().split(" ")
    return Some(parts[0])
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut numbers = [1, 2, 3]
    let mut table = Vec::<Vec<String>>::new()
    let mut last = row(0)
    let mut best = "none".to_upper()
    let kept = "kept".to_upper()
    for i in 0..400 {
        numbers.push(i)
        if i % 40 == 0 {
            table.push(Vec::<String>::new())
        }
        table[i / 40].push("c" + i.to_string())
        last.tags.push("t" + i.to_string())
        if i % 100 == 7 {
            last.note = first_word("word" + i.to_string() + " rest")
            let other = row(i)
            best = title(&last) + "/" + title(&other)
        }
        for j in 0..3 {
            last.pair = (j, "q" + (i * j).to_string())
        }
    }
    print(numbers.len())
    print(numbers[402])
    print(table.len())
    print(table[9][39] + table[0][0])
    print(last.name + last.tags[0] + last.tags[400])
    print(last.note.unwrap())
    print(last.pair.1)
    print(best)
    print(kept)
    return Ok(())
}
"#;
    let out = assert_wasm_and_native_parity("survivors", source, CompileOptions::default());
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "403\n399\n10\nc399c0\nr0a0t399\nWORD307\nq798\nr0:q612/r307:p307\nKEPT\n"
    );
}

/// AT-49c: a program that C code can call from any thread does not use the region.
#[test]
fn at49c_exported_functions_disable_the_region() {
    let src = std::env::temp_dir().join(format!("velo_region_ir_{}.velo", std::process::id()));
    let emit = |source: &str| {
        fs::write(&src, source).unwrap();
        let args = ["build", "--target", "native", "--emit-llvm"];
        let out = Command::new(velo()).args(args).arg(&src).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let ir = String::from_utf8_lossy(&out.stdout).into_owned();
        ["init", "slide"].map(|f| ir.contains(&format!("call void @velo_abi_v0_10_region_{f}")))
    };
    let body = r#"fn main() -> Result<Unit, Error> effects [io.stdout] {
    for i in 0..10 {
        print("n" + i.to_string())
    }
    return Ok(())
}
"#;
    assert_eq!(emit(body), [true, true]);
    let exported = format!("pub extern \"C\" fn twice(x: Int64) -> Int64 {{\n    return x * 2\n}}\n\n{body}");
    assert_eq!(emit(&exported), [false, false]);
    let _ = fs::remove_file(&src);
}

/// AT-49d: the same program always compiles to the same bytes.
#[test]
fn at49d_compilation_is_reproducible() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let src = root.parent().unwrap().join("benchmarks/decimal_ledger/bench.velo");
    let wasm = std::env::temp_dir().join(format!("velo_same_{}.wasm", std::process::id()));
    let outputs: Vec<_> = (0..4)
        .map(|_| {
            let build = |args: &[&str]| {
                let out = Command::new(velo()).arg("build").arg(&src).args(args).output().unwrap();
                assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
                out.stdout
            };
            build(&["-o", wasm.to_str().unwrap()]);
            (fs::read(&wasm).unwrap(), build(&["--target", "native", "--emit-llvm"]))
        })
        .collect();
    let _ = fs::remove_file(&wasm);
    assert!(outputs.iter().all(|o| *o == outputs[0]));
}
