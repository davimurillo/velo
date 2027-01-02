//! Acceptance tests for the exclusive ownership of collections (`VELO-SPEC-047`): two variables
//! never share a `Vec`, `HashMap`, `HashSet` or `Box`, `.clone()` gives an independent copy, and
//! elements can be changed in place. Programs run in WASM, in native code and compiled by `veloc`;
//! rejected programs must be rejected by both compilers.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, RunCapabilities, run_native_with_caps, run_wasm_with_caps};

const PRELUDE: &str = r#"struct S { v: Vec<Int64>, w: Vec<Int64>, n: Int64 }
struct D { a: Vec<Int64>, b: Vec<Int64> }
struct H { s: S, o: Option<Vec<Int64>> }
fn two(a: Vec<Int64>, b: Vec<Int64>) -> Int64 {
    let mut x = a
    x.push(1)
    return x.len() * 10 + b.len()
}
fn eat(a: Vec<Int64>) -> Int64 {
    return a.len()
}
fn look(a: &Vec<Int64>) -> Int64 {
    return a.len()
}
fn mk() -> S {
    return S { v: [1], w: [2, 3], n: 1 }
}
fn grow(a: &mut Vec<Int64>) -> Unit {
    a.push(1)
}
fn take(s: S) -> Vec<Int64> {
    return s.v
}
"#;

fn velo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().join("target/debug/velo")
}

fn main_with(body: &str) -> String {
    let body: String = body.lines().map(|l| format!("    {l}\n")).collect();
    format!(
        "{PRELUDE}fn main() -> Result<Unit, Error> effects [io.stdout] {{\n{body}    return Ok(())\n}}\n"
    )
}

/// A temporary folder with `veloc` built in it.
struct Veloc {
    dir: PathBuf,
}

impl Veloc {
    fn new(tag: &str) -> Veloc {
        let dir = std::env::temp_dir().join(format!("velo_excl_{tag}_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let built = Command::new(velo())
            .args(["build", "--target", "native"])
            .arg(root.join("veloc/src/main.velo"))
            .arg("-o")
            .arg(dir.join("veloc"))
            .output()
            .expect("build veloc");
        assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
        Veloc { dir }
    }

    /// Builds `source` with `veloc`.
    fn build(&self, name: &str, source: &str) -> (Output, PathBuf) {
        let src = self.dir.join(format!("{name}.velo"));
        let wasm = self.dir.join(format!("{name}.wasm"));
        fs::write(&src, source).unwrap();
        let caps = RunCapabilities {
            allow_fs: vec![self.dir.clone()],
            // `veloc` reads its arguments only with the environment granted.
            env_vars: vec![("VELOC_TEST".to_string(), "1".to_string())],
            program_args: ["build", src.to_str().unwrap(), "-o", wasm.to_str().unwrap()]
                .map(String::from)
                .to_vec(),
            ..RunCapabilities::default()
        };
        (run_native_with_caps(&self.dir.join("veloc"), &caps).expect("run veloc"), wasm)
    }

    fn accepts(&self, name: &str, source: &str, expected: &str) {
        let out = assert_wasm_and_native_parity(name, source, CompileOptions::default());
        assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{name} (velo)");
        let (built, wasm) = self.build(name, source);
        assert!(built.status.success(), "{name}: {}", String::from_utf8_lossy(&built.stdout));
        let out = run_wasm_with_caps(&wasm, &RunCapabilities::default()).expect("run program");
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{name} (veloc)");
    }

    fn rejects(&self, name: &str, source: &str, code: &str) {
        let (built, _) = self.build(name, source);
        let text = String::from_utf8_lossy(&built.stdout).to_string();
        assert!(!built.status.success() && text.contains(code), "{name} (veloc): {text}");
        let checked = Command::new(velo())
            .arg("check")
            .arg(self.dir.join(format!("{name}.velo")))
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&checked.stderr).to_string();
        assert!(!checked.status.success() && text.contains(code), "{name} (velo): {text}");
    }
}

impl Drop for Veloc {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// AT-48a: a program that would make two variables share a collection does not compile.
#[test]
fn at48a_sharing_a_collection_is_an_error() {
    let veloc = Veloc::new("bad");
    for (name, code, body) in [
        ("two", "E0402", r#"let s = mk()
print(two(s.v, s.v))"#),
        ("lit", "E0402", r#"let s = mk()
let mut d = D { a: s.v, b: s.v }
d.a.push(1)
print(d.b.len())"#),
        ("tup", "E0402", r#"let s = mk()
let mut d = (s.v, s.v)
d.0.push(1)
print(d.1.len())"#),
        ("veclit", "E0402", r#"let s = mk()
let mut d = [s.v, s.v]
d[0].push(1)
print(d[1].len())"#),
        ("loop", "E0402", r#"let s = mk()
let mut out = Vec::<Vec<Int64>>::new()
for i in 0..2 {
    out.push(s.v)
}
print(out.len())"#),
        ("after", "E0402", r#"let s = mk()
let mut a = s.v
a.push(2)
print(s.v.len())"#),
        ("whole", "E0402", r#"let s = mk()
let mut a = s.v
a.push(2)
let t = s
print(t.n)"#),
        ("branch", "E0402", r#"let s = mk()
if s.n == 1 {
    let mut a = s.v
    a.push(1)
}
print(s.v.len())"#),
        ("view_change", "E0403", r#"let mut s = mk()
let a = s.v
s.v.push(4)
print(a.len())"#),
        ("view_whole", "E0403", r#"let mut s = mk()
let a = s.v
grow(&mut s.v)
print(a.len())"#),
        ("elem", "E0402", r#"let mut g = [[1], [2]]
let mut r = g[0]
r.push(1)
print(g[0].len())"#),
        ("for", "E0402", r#"let g = [[1], [2]]
let mut keep = Vec::<Vec<Int64>>::new()
for r in g {
    keep.push(r)
}
print(g.len() + keep.len())"#),
        ("clos", "E0402", r#"let g = [1]
let f = |x: Int64| g
let mut a = f(1)
a.push(1)
print(f(1).len())"#),
        ("opt", "E0402", r#"let h = H { s: mk(), o: Some([1]) }
let mut q = h.o.unwrap()
q.push(1)
print(h.o.unwrap().len())"#),
        ("nested", "E0402", r#"let h = H { s: mk(), o: None }
let mut q = h.s.v
q.push(1)
print(h.s.v.len())"#),
        ("part", "E0402", r#"let h = H { s: mk(), o: None }
let mut q = h.s
q.v.push(1)
print(h.s.v.len())"#),
        ("alias2", "E0402", r#"let s = mk()
let a = s.v
let mut b = s.v
b.push(1)
print(a.len())"#),
        ("idxset", "E0403", r#"let mut g = [[1], [2]]
let r = g[0]
g[0] = [7, 8, 9]
print(r.len())"#),
        ("ref", "E0403", r#"let mut g = [[1], [2]]
let r = g[0]
let m = &mut g
m[0].push(5)
print(r.len())"#),
        ("map", "E0402", r#"let mut m = HashMap::<Int64, Vec<Int64>>::new()
m.insert(1, [1])
let mut a = m.get(1).unwrap()
a.push(1)
print(m.get(1).unwrap().len())"#),
        ("mapval", "E0402", r#"let mut m = HashMap::<Int64, Vec<Int64>>::new()
m.insert(1, [1])
for x in m.values() {
    let mut y = x
    y.push(1)
}
print(m.get(1).unwrap().len())"#),
        ("mapfn", "E0402", r#"let gs = [mk()]
let mut ls = gs.map(take)
ls[0].push(1)
print(gs[0].v.len())"#),
    ] {
        veloc.rejects(name, &main_with(body), code);
    }
}

/// AT-48b: reading, moving out and refilling still compile.
#[test]
fn at48b_programs_that_do_not_share_still_compile() {
    let veloc = Veloc::new("good");
    for (name, body, expected) in [
        ("two", r#"let s = mk()
print(two(s.v, s.w))"#, "22\n"),
        ("lit", r#"let s = mk()
let mut d = D { a: s.v, b: s.w }
d.a.push(1)
print(d.b.len())"#, "2\n"),
        ("move", r#"let s = mk()
let mut a = s.v
a.push(2)
print(s.w.len() + s.n + a.len())"#, "5\n"),
        ("refill", r#"let mut s = mk()
let mut a = s.v
a.push(2)
s.v = [9, 9, 9]
print(s.v.len() + a.len())"#, "5\n"),
        ("loop", r#"let mut s = mk()
let mut out = Vec::<Vec<Int64>>::new()
for i in 0..2 {
    out.push(s.v)
    s.v = [i]
}
print(out.len())"#, "2\n"),
        ("read", r#"let s = mk()
let a = s.v
let b = s.v
print(a.len() + b.len() + look(&s.v) + s.v[0])"#, "4\n"),
        ("branch", r#"let s = mk()
if s.n == 1 {
    let mut a = s.v
    a.push(1)
    print(a.len())
} else {
    print(s.v.len())
}"#, "2\n"),
        ("for", r#"let g = [[1], [2]]
let mut t = 0
for r in g {
    t = t + r.len()
}
print(t + g.len())"#, "4\n"),
        ("match", r#"let h = H { s: mk(), o: Some([1, 2]) }
match h.o {
    Some(x) => print(x.len())
    None => print(0)
}
print(h.o.unwrap().len())"#, "2\n2\n"),
        ("clone", r#"let s = mk()
let mut a = s.v.clone()
a.push(1)
print(s.v.len() * 10 + a.len())"#, "12\n"),
        ("fn", r#"let mut a = take(mk())
a.push(1)
print(a.len())"#, "2\n"),
        ("if", r#"let s = mk()
let r = if s.n == 1 { s.v } else { s.w }
print(r.len())"#, "1\n"),
        ("ifmove", r#"let s = mk()
let mut r = if s.n == 1 { s.v } else { s.w }
r.push(1)
print(r.len())"#, "2\n"),
        ("seq", r#"let mut s = mk()
let a = s.v.len()
s.v.push(a)
grow(&mut s.w)
print(s.v.len() + s.w.len())"#, "5\n"),
        ("str", r#"let p = ("a", 1)
let mut q = p.0
q = q + "b"
print(q + p.0)"#, "aba\n"),
        ("filter", r#"let g = [[1], [2, 3]]
let big = g.filter(|r| r.len() > 1)
print(big.len() + g.len())"#, "3\n"),
        ("map", r#"let g = [[1], [2, 3]]
let ls = g.map(|r| r.len())
print(ls[1] + g.len())"#, "4\n"),
        ("mapfn", r#"let g = [[1], [2, 3]]
let ls = g.map(eat)
print(ls[1] + g.len())"#, "4\n"),
        ("setother", r#"let mut s = mk()
let a = s.v
s.w.push(4)
s.n = 5
print(a.len() + s.w.len())"#, "4\n"),
        ("box", r#"let b = Box::new([1, 2])
let mut c = b.into_inner()
c.push(1)
print(c.len())"#, "3\n"),
    ] {
        veloc.accepts(name, &main_with(body), expected);
    }
}

/// AT-48c: `.clone()` copies every kind of value, and elements are changed in place.
#[test]
fn at48c_clone_and_changes_in_place() {
    let veloc = Veloc::new("clone");
    veloc.accepts("elements", r#"struct S { v: Vec<Int64>, name: String }
struct G { rows: Vec<Vec<Int64>>, s: S }
enum N { Leaf(Int64), Kids(Vec<N>), Nil }
struct T { left: Option<Box<T>>, n: Int64 }
impl S {
    fn add(&mut self, x: Int64) -> Unit {
        self.v.push(x)
    }
}
fn grow(v: &mut Vec<Int64>) -> Unit {
    v.push(100)
}
fn sum(n: &N) -> Int64 {
    return match n.clone() {
        N::Leaf(x) => x,
        N::Kids(ks) => {
            let mut t = 0
            for k in ks {
                t = t + sum(&k)
            }
            t
        }
        N::Nil => 0,
    }
}
fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut g = [[1, 2], [3]]
    let mut h = g.clone()
    h[0].push(9)
    let mut row = g[1].clone()
    row.push(7)
    print(g[0].len() + g[1].len())
    print(h[0].len())
    grow(&mut g[1])
    print(g[1].len())
    print(g[1][1])
    let mut ss = Vec::<S>::new()
    ss.push(S { v: [1], name: "a" })
    ss[0].add(5)
    ss[0].v.push(6)
    grow(&mut ss[0].v)
    print(ss[0].v.len())
    let mut k = G { rows: [[1]], s: ss[0].clone() }
    k.rows[0].push(2)
    k.rows[k.rows.len() - 1].push(3)
    k.s.add(1)
    print(k.rows[0].len())
    print(k.s.v.len())
    print(ss[0].v.len())
    let mut m = HashMap::<String, Vec<Int64>>::new()
    m.insert("a", [1, 2])
    m.insert("b", [3])
    let mut m2 = m.clone()
    m2.insert("c", [1])
    let mut ma = m2.get("a").unwrap().clone()
    ma.push(4)
    print(m.len())
    print(m.get("a").unwrap().len())
    let o = Some([1, 2, 3])
    let mut p = o.clone().unwrap()
    p.push(1)
    print(o.unwrap().len())
    let tree = N::Kids([N::Leaf(4), N::Kids([N::Leaf(5), N::Nil])])
    print(sum(&tree))
    let t = T { left: Some(Box::new(T { left: None, n: 3 })), n: 1 }
    let u = t.clone()
    print(u.left.unwrap().as_ref().n + t.n)
    let w = "x"
    let z = w.clone()
    print(w + z)
    let e = Vec::<Int64>::new()
    let mut f = e.clone()
    for i in 0..10 {
        f.push(i)
    }
    print(f.len())
    let mut deep = [[[1]]]
    deep[0][0].push(2)
    print(deep[0][0].len())
    return Ok(())
}
"#, "3\n3\n2\n100\n4\n3\n5\n4\n2\n2\n3\n9\n4\nxx\n10\n2\n");
    veloc.accepts("kinds", r#"struct S { v: Vec<Int64>, name: String }
enum N { Leaf(Int64), Kids(Vec<N>), Two(S, Int64), Nil }
fn ok(v: Vec<Int64>) -> Result<Vec<Int64>, Error> {
    return Ok(v)
}
fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut hs = HashSet::<String>::new()
    hs.insert("a")
    let mut h2 = hs.clone()
    h2.insert("b")
    print(hs.len() * 10 + h2.len())
    let r = ok([1, 2])
    let mut q = r.clone().unwrap()
    q.push(3)
    print(r.unwrap().len() * 10 + q.len())
    let t = ([1, 2], "x", 4.50)
    let mut u = t.clone()
    u.0.push(5)
    print(t.0.len() * 10 + u.0.len())
    print(u.2)
    let mut bs = Vec::<UInt8>::new()
    for i in 0..40 {
        bs.push(7u8)
    }
    let mut cs = bs.clone()
    cs.push(1u8)
    print(bs.len() * 100 + cs.len())
    print(cs[40])
    let n = N::Two(S { v: [1], name: "k" }, 3)
    match n.clone() {
        N::Two(s, k) => {
            let mut z = s
            z.v.push(k)
            print(z.v.len())
        }
        _ => print(0),
    }
    match n {
        N::Two(s, k) => print(s.v.len() + k),
        _ => print(0),
    }
    let mut bx = Box::new([1, 2])
    let mut by = bx.clone()
    by.as_mut().push(3)
    print(bx.as_ref().len() * 10 + by.as_ref().len())
    let mut m = HashMap::<Int64, Vec<Int64>>::new()
    for i in 0..50 {
        m.insert(i, [i, i])
    }
    let mut m2 = m.clone()
    m2.remove(3)
    m2.insert(4, [1])
    print(m.len() * 100 + m2.len())
    print(m.get(4).unwrap().len())
    return Ok(())
}
"#, "12\n23\n23\n4.50\n4041\n1\n2\n4\n23\n5049\n2\n");
    veloc.accepts("texts", r#"struct P { s: String, n: Int64 }
struct Q { p: P, t: (String, Int64) }
fn set(p: &mut P) -> Unit {
    p.n = p.n + 100
}
fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut ps = [P { s: "a", n: 1 }, P { s: "b", n: 2 }]
    let mut a = ps[0]
    a.n = 50
    print(ps[0].n)
    set(&mut ps[0])
    print(ps[0].n + a.n)
    let mut q = Q { p: P { s: "x", n: 3 }, t: ("y", 4) }
    let mut b = q.p.clone()
    b.n = 9
    print(q.p.n)
    for r in ps {
        let mut z = r
        z.n = 0
    }
    print(ps[1].n)
    let m = Some(P { s: "m", n: 5 })
    match m.clone() {
        Some(x) => {
            let mut y = x
            y.n = 8
            print(y.n)
        }
        None => print(0),
    }
    print(m.unwrap().n)
    return Ok(())
}
"#, "1\n151\n3\n2\n8\n5\n");
}

/// AT-48d: what an immutable variable holds cannot be changed through an index or a `&`.
#[test]
fn at48d_immutable_values_stay_immutable() {
    let veloc = Veloc::new("immutable");
    for (name, body) in [
        ("immutable_element", r#"let g = [[1]]
g[0].push(2)"#),
        ("reference_to_immutable", r#"let s = mk()
let mut r = &s
r.v.push(2)"#),
        ("field_through_reference", r#"let s = mk()
let mut r = &s
r.n = 2"#),
        ("element_through_reference", r#"let g = [[1]]
let mut r = &g
r[0].push(2)"#),
    ] {
        veloc.rejects(name, &main_with(body), "E0401");
    }
}

/// AT-48e: a variable moved in several places of nested loops is reported, not checked forever.
#[test]
fn at48e_moves_in_nested_loops_are_reported() {
    let file = std::env::temp_dir().join(format!("velo_moves_{}.velo", std::process::id()));
    fs::write(&file, r#"fn eat(s: String) -> Int64 {
    return s.len()
}
fn main() -> Result<Unit, Error> effects [io.stdout] {
    let a = "x"
    let mut i = 0
    while i % 7 != 3 {
        while i % 7 != 3 {
            print(eat(a))
        }
        if i % 2 == 0 {
            print(eat(a))
            while i % 7 != 3 {
                if i % 2 == 0 {
                }
            }
        } else {
            if i % 2 == 0 {
                if i % 2 == 0 {
                }
                if i % 2 == 0 {
                }
            }
        }
    }
    return Ok(())
}
"#)
    .unwrap();
    let mut child = Command::new(velo())
        .arg("check")
        .arg(&file)
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if start.elapsed() > Duration::from_secs(20) {
            child.kill().unwrap();
            panic!("the check does not finish");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = fs::remove_file(&file);
    assert!(!status.success());
}
