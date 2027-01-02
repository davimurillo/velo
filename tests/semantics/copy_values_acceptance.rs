//! Acceptance tests for independent copies of `Copy` structs and tuples (`VELO-SPEC-046`):
//! changing a copy never changes the original, and a `&mut` still reaches it. Every program runs
//! in WASM, in native code, and in WASM compiled by the self-hosted `veloc`.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, RunCapabilities, run_native_with_caps, run_wasm_with_caps};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// Builds `veloc` once, then checks every `(name, source, expected stdout)`.
fn check(tag: &str, programs: &[(&str, &str, &str)]) {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("velo_copy_{tag}_{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let veloc = dir.join("veloc");
    let built = Command::new(root.join("target/debug/velo"))
        .args(["build", "--target", "native"])
        .arg(root.join("veloc/src/main.velo"))
        .arg("-o")
        .arg(&veloc)
        .output()
        .expect("build veloc");
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );

    for (name, source, expected) in programs {
        let out = assert_wasm_and_native_parity(name, source, CompileOptions::default());
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            *expected,
            "{name} (velo)"
        );

        let src = dir.join(format!("{name}.velo"));
        let wasm = dir.join(format!("{name}.wasm"));
        fs::write(&src, source).unwrap();
        let caps = RunCapabilities {
            allow_fs: vec![dir.clone()],
            // `veloc` reads its arguments only with the environment granted.
            env_vars: vec![("VELOC_TEST".to_string(), "1".to_string())],
            program_args: ["build", src.to_str().unwrap(), "-o", wasm.to_str().unwrap()]
                .map(String::from)
                .to_vec(),
            ..RunCapabilities::default()
        };
        let compiled = run_native_with_caps(&veloc, &caps).expect("run veloc");
        assert!(
            compiled.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&compiled.stdout)
        );
        let out = run_wasm_with_caps(&wasm, &RunCapabilities::default()).expect("run program");
        assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            *expected,
            "{name} (veloc)"
        );
    }
    let _ = fs::remove_dir_all(&dir);
}

/// AT-47a: a copy taken from any place is independent of it.
#[test]
fn at47a_changing_a_copy_never_changes_the_original() {
    check(
        "values",
        &[
            (
                "payloads",
                r#"struct P { d: Decimal, n: Int64 }
enum E { A(P), B }

fn make() -> Result<P, Error> {
    return Ok(P { d: 1.5, n: 1 })
}

fn question(r: Result<P, Error>) -> Result<P, Error> effects [io.stdout] {
    let mut t = r?
    t.n = 9
    print(r.unwrap().n)
    return Ok(t)
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let r = make()
    let mut a = r.unwrap()
    a.d = 9.5
    a.n = 7
    print(r.unwrap().d)
    print(r.unwrap().n)
    print(question(r).unwrap().n)

    let o = Some(a)
    let mut b = o.unwrap()
    b.n = 20
    let mut c = o.unwrap_or(b)
    c.n = 30
    print(o.unwrap().n)

    let e = E::A(a)
    match e {
        E::A(p) => {
            let mut t = p
            t.n = 40
        }
        E::B => print(0),
    }
    match e {
        E::A(p) => print(p.n),
        E::B => print(0),
    }

    let x = Box::new(a)
    let mut y = *x
    y.n = 50
    print(x.as_ref().n)
    return Ok(())
}
"#,
                "1.5\n1\n1\n9\n7\n7\n7\n",
            ),
            (
                "places",
                r#"struct P { d: Decimal, n: Int64 }
struct Q { p: P, t: (Int64, P) }

impl P {
    fn with(self, n: Int64) -> P {
        let mut s = self
        s.n = n
        return s
    }
}

fn field(q: &Q) -> P {
    return q.p
}

fn change(p: P) -> Int64 {
    let mut q = p
    q.n = q.n + 1
    return q.n
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut a = P { d: 1.5, n: 1 }
    let mut q = Q { p: a, t: (5, a) }
    let mut v = Vec::<P>::new()
    v.push(a)
    let mut m = HashMap::<String, P>::new()
    m.insert("k", a)
    let f = |x: Int64| {
        let mut c = a
        c.n = c.n + x
        c.n
    }
    a.n = 2
    print(q.p.n + q.t.1.n + v[0].n + m.get("k").unwrap().n)
    print(f(1))
    print(f(1))

    let mut r = q
    r.p.n = 10
    let mut s = field(&q)
    s.n = 11
    let mut t = q.t.1
    t.n = 12
    print(q.p.n + q.t.1.n)

    for x in v {
        let mut y = x
        y.n = 13
    }
    let w = v.map(|p: P| {
        let mut z = p
        z.n = 14
        z
    })
    print(v[0].n)
    print(w[0].n)

    print(change(a))
    print(a.with(15).n)
    let mut b = if a.n == 2 { a } else { s }
    b.n = 16
    a = b
    b.n = 17
    print(a.n)
    return Ok(())
}
"#,
                "4\n2\n2\n2\n1\n14\n3\n15\n16\n",
            ),
        ],
    );
}

/// AT-47b: a mutable reference is never copied, wherever it travels.
#[test]
fn at47b_mutable_references_still_reach_the_original() {
    check(
        "refs",
        &[(
            "references",
            r#"struct P { d: Decimal, n: Int64 }
struct Q { p: P, k: Int64 }

fn bump(p: &mut P) -> Unit {
    p.n = p.n + 1
}

fn pick(p: &mut P) -> &mut P {
    return p
}

fn inner(q: &mut Q) -> &mut P {
    return &mut q.p
}

fn wrap(p: &mut P) -> Option<&mut P> {
    return Some(p)
}

fn id<T>(x: T) -> T {
    return x
}

fn direct(a: &mut P, b: &mut P) -> Unit {
    let r = if a.n == 0 { a } else { b }
    bump(pick(r))
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut a = P { d: 1.5, n: 0 }
    let mut b = P { d: 1.5, n: 100 }
    direct(&mut a, &mut b)
    print(a.n)

    match wrap(&mut a) {
        Some(r) => bump(r),
        None => print(0),
    }
    print(a.n)

    let o = Some(&mut a)
    bump(o.unwrap())
    print(a.n)

    let t = (&mut a, 1)
    bump(t.0)
    print(a.n)

    for x in [&mut a, &mut b] {
        bump(x)
    }
    print(a.n + b.n)

    bump(id(&mut a))
    let f = |p: &mut P| bump(p)
    f(&mut a)
    print(a.n)

    let mut q = Q { p: a, k: 1 }
    bump(inner(&mut q))
    bump(&mut q.p)
    print(q.p.n)
    print(a.n)

    let mut x = Box::new(a)
    bump(x.as_mut())
    print(x.as_ref().n)
    return Ok(())
}
"#,
            "1\n2\n3\n4\n106\n7\n9\n7\n8\n",
        )],
    );
}
