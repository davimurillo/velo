//! Acceptance tests for memory, files and peripherals without extra copies (`VELO-SPEC-050`).

use std::path::PathBuf;
use std::process::{Command, Output};
use std::{env, fs};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str, source: &str) -> Self {
        let dir = env::temp_dir().join(format!("velo_io_{name}_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("p.velo"), source).unwrap();
        Dir(dir)
    }

    fn velo(&self, args: &[&str]) -> Output {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let mut c = Command::new(root.parent().unwrap().join("target/debug/velo"));
        c.args(args).current_dir(&self.0).output().unwrap()
    }

    /// Output in native code, which must be the same in WASM.
    fn run(&self) -> String {
        let text = |o: Output| {
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            String::from_utf8(o.stdout).unwrap()
        };
        let wasm = text(self.velo(&["run", "p.velo", "--allow-fs", "."]));
        text(self.velo(&["build", "p.velo", "--target", "native", "-o", "p"]));
        let native = text(Command::new(self.0.join("p")).current_dir(&self.0).output().unwrap());
        assert_eq!(wasm, native);
        native
    }

    fn error(&self) -> String {
        let o = self.velo(&["check", "p.velo"]);
        assert!(!o.status.success());
        String::from_utf8_lossy(&o.stderr).into_owned() + &String::from_utf8_lossy(&o.stdout)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// AT-51a: files and output in parts, larger than the internal block.
#[test]
fn at_51a_files_in_parts() {
    let d = Dir::new("parts", FILES);
    let out = d.run();
    let (head, rest) = out.split_at(out.find("salida 0\n").unwrap());
    assert_eq!(head, "5003\n48902\nfinal\n53905\n");
    let want: String = (0..3000).map(|k| format!("salida {k}\n")).collect();
    assert_eq!(rest, want);
    let file = fs::read_to_string(d.0.join("t.txt")).unwrap();
    assert!(file.starts_with("linea 0\nlinea 1\n") && file.ends_with("linea 4999\nñandú\r\n\nfinal"));
}

/// AT-51b: a text keeps the memory of its bytes only if nothing else can change them.
#[test]
fn at_51b_texts_do_not_change() {
    let out = Dir::new("texts", TEXTS).run();
    let a = "A".repeat(50);
    let want = format!("aa\naaa{}\n3003\n5000\n{}\n6\nefghijklmnop||\n4\na|b|-c|\n3\n", "b".repeat(200), a.repeat(2));
    assert_eq!(out, want);
}

/// AT-51c: a long loop does not use up the stack.
#[test]
fn at_51c_stack_in_loops() {
    assert_eq!(Dir::new("stack", LOOP).run(), "3000000\n");
}

/// AT-51d: every access through a pointer happens, since it may be a device.
#[test]
fn at_51d_pointer_accesses_are_kept() {
    let d = Dir::new("device", DEVICE);
    let o = d.velo(&["build", "p.velo", "--target", "native", "-o", "p", "--emit-llvm", "--profile", "systems"]);
    let ir = String::from_utf8(o.stdout).unwrap();
    assert_eq!(ir.matches("store volatile").count(), 3, "{ir}");
    assert_eq!(ir.matches("load volatile").count(), 2);
}

/// AT-51e: a closed file can not be used, and permissions apply to files in parts.
#[test]
fn at_51e_closed_and_denied() {
    let used = "import std::fs\nfn f() -> Result<Unit, Error> effects [fs.write] {\n    let mut w = fs::create(\"z\")?\n    w.close()?\n    return w.write(\"x\")\n}\nfn main() effects [fs.write] { let r = f() }\n";
    assert!(Dir::new("closed", used).error().contains("E0402"));
    let undeclared = used.replace("Error> effects [fs.write]", "Error>");
    assert!(Dir::new("undeclared", &undeclared).error().contains("E0501"));
    let d = Dir::new("denied", "import std::fs\nfn main() effects [io.stdout, fs.read, fs.write] {\n    print(fs::open_read(\"p.velo\").is_ok())\n    print(fs::append(\"q\").is_ok())\n}\n");
    assert_eq!(d.velo(&["run", "p.velo"]).stdout, b"false\nfalse\n");
    assert!(!d.0.join("q").exists());
}

/// AT-51f: reading line by line releases the lines that are no longer used.
#[test]
fn at_51f_lines_are_released() {
    let d = Dir::new("lines", LINES);
    fs::write(d.0.join("in.txt"), "abc\n".repeat(1000)).unwrap();
    assert_eq!(d.run(), "1000\n");
    let o = d.velo(&["build", "p.velo", "--target", "native", "-o", "p", "--emit-llvm"]);
    let ir = String::from_utf8(o.stdout).unwrap();
    let start = ir.find("@count(").or_else(|| ir.find("count(")).unwrap();
    assert!(ir[start..].split("\n}").next().unwrap().contains("%rmark_0"));
}

const LINES: &str = r#"import std::fs
fn count() -> Result<Int64, Error> effects [fs.read] {
    let mut r = fs::open_read("in.txt")?
    let mut n = 0
    let mut more = true
    while more {
        match r.read_line()? {
            Some(l) => { n = n + 1 }
            None => { more = false }
        }
    }
    r.close()?
    return Ok(n)
}
fn main() effects [io.stdout, fs.read] { print(count().unwrap()) }
"#;

const FILES: &str = r#"import std::fs
import std::io

fn run() -> Result<Int64, Error> effects [fs.read, fs.write, io.stdout] {
    let mut w = fs::create("t.txt")?
    let mut i = 0
    while i < 5000 {
        w.write_line("linea " + i.to_string())?
        i = i + 1
    }
    w.write("ñandú\r\n\nfin")?
    w.close()?
    let mut ap = fs::append("t.txt")?
    ap.write("al")?
    ap.close()?
    let mut r = fs::open_read("t.txt")?
    let mut n = 0
    let mut total = 0
    let mut last = ""
    let mut open = true
    while open {
        match r.read_line()? {
            Some(l) => {
                n = n + 1
                total = total + l.len()
                last = l
            }
            None => { open = false }
        }
    }
    r.close()?
    print(n)
    print(total)
    print(last)
    let mut r2 = fs::open_read("t.txt")?
    let mut buf = fs::buffer(1000)
    let mut bytes = 0
    let mut got = r2.read(buf.as_mut_slice())?
    while got > 0 {
        bytes = bytes + got
        got = r2.read(buf.as_mut_slice())?
    }
    r2.close()?
    print(bytes)
    let mut o = io::output()
    let mut k = 0
    while k < 3000 {
        o.write_line("salida " + k.to_string())?
        k = k + 1
    }
    o.close()?
    return Ok(0)
}

fn main() effects [fs.read, fs.write, io.stdout] {
    let r = run()
    if r.is_err() { print("error") }
}
"#;

const TEXTS: &str = r#"fn bytes(n: Int64) -> Bytes {
    let mut v: Bytes = Vec::new()
    let mut i = 0
    while i < n { v.push(97u8); i = i + 1 }
    return v
}
fn text(b: Bytes, k: Int64) -> String {
    let mut c = b
    let mut i = 0
    while i < k { c.push(98u8); i = i + 1 }
    return String::from_utf8(c).unwrap()
}
fn grow(v: Bytes) -> Bytes {
    let mut w = v
    let mut i = 0
    while i < 3000 { w.push(99u8); i = i + 1 }
    return w
}
fn both() -> Result<String, Error> {
    let z = bytes(5000)
    return String::from_utf8(z)
}
fn main() effects [io.stdout] {
    // shared element: must be a copy
    let mut v: Vec<Bytes> = Vec::new()
    v.push(bytes(2))
    let s = String::from_utf8(v[0]).unwrap()
    v[0].push(66u8)
    print(s)
    print(text(bytes(3), 200))
    print(grow(bytes(3)).len())
    print(both().unwrap().len())
    // kept across iterations, with a buffer that grows past the mark
    let mut cur: Bytes = Vec::new()
    let mut keep = ""
    let mut i = 0
    while i < 300 {
        let mut j = 0
        while j < 50 { cur.push(65u8); j = j + 1 }
        let t = String::from_utf8(cur).unwrap()
        cur = Vec::new()
        if i % 100 == 7 { keep = keep + t }
        if i == 107 { keep = t }
        i = i + 1
    }
    print(keep)
    let parts = ",a,,bcd,efghijklmnop,".split(",")
    print(parts.len())
    print(parts[4] + "|" + parts[5] + "|")
    let q = "a--b---c--".split("--")
    print(q.len())
    print(q[0] + "|" + q[1] + "|" + q[2] + "|" + q[3])
    let clos = bytes(2)
    let f = |x: Int64| -> Int64 { return x + clos.len() }
    print(f(1))
}
"#;

const LOOP: &str = r#"fn main() effects [io.stdout] {
    let mut i = 0
    let mut n = 0
    while i < 3000000 {
        let mut b: Bytes = Vec::new()
        b.push(65u8)
        n = n + String::from_utf8(b).unwrap().len()
        i = i + 1
    }
    print(n)
}
"#;

const DEVICE: &str = r#"fn poke(p: *mut Int64) -> Int64 effects [sys.unsafe] {
    unsafe {
        p.write(1)
        p.write(0)
        p.write(1)
        let a = p.read()
        let b = p.read()
        return a - b
    }
}
fn main() -> Unit effects [io.stdout, sys.unsafe] {
    let mut xs = [10, 20]
    let p: *mut Int64 = xs.as_mut_ptr()
    print(poke(p))
}
"#;
