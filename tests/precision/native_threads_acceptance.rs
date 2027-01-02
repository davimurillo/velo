//! Acceptance tests for native calls on several threads (`VELO-SPEC-049`). The unoptimized runtime
//! uses threads whenever it is allowed, and fills the memory of a worker with garbage when its
//! batch ends, so a result that was not copied shows.

use std::path::PathBuf;
use std::process::{Command, Output};
use std::{env, fs};

fn velo() -> Command {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    Command::new(root.parent().unwrap().join("target/debug/velo"))
}

struct Program {
    dir: PathBuf,
}

impl Program {
    fn new(name: &str, source: &str) -> Self {
        let dir = env::temp_dir().join(format!("velo_threads_{name}_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("p.velo"), source).unwrap();
        Program { dir }
    }

    fn velo(&self, args: &[&str]) -> Output {
        velo().args(args).current_dir(&self.dir).output().unwrap()
    }

    /// Output and exit code, which must be the same in WASM and with any number of threads.
    fn run(&self) -> (String, i32, String) {
        let built = self.velo(&["build", "p.velo", "--target", "native", "-o", "p"]);
        assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        let run = |threads: &str| {
            let mut c = Command::new(self.dir.join("p"));
            let o = c.env("VELO_THREADS", threads).output().unwrap();
            (text(&o.stdout), o.status.code().unwrap(), text(&o.stderr))
        };
        let one = run("1");
        for threads in ["2", "3", "8", "8", "32"] {
            assert_eq!(run(threads), one, "{threads} threads");
        }
        let wasm = self.velo(&["run", "p.velo"]);
        assert_eq!(text(&wasm.stdout), one.0);
        assert_eq!(wasm.status.success(), one.1 == 0);
        one
    }

    /// How many times the native code asks for a batch.
    fn batches(&self) -> usize {
        let args = ["build", "p.velo", "--target", "native", "-o", "p", "--emit-llvm"];
        let ir = String::from_utf8(self.velo(&args).stdout).unwrap();
        assert!(ir.contains("define"), "{ir}");
        ir.matches("call ptr @velo_abi_v0_10_batch_start(").count()
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

const WORK: &str = r#"
struct Row { name: String, tags: Vec<String>, total: Int64 }

fn spin(n: Int64) -> Int64 {
    let mut a = n
    for i in 0..2000 {
        a = (a * 31 + i) % 10007
    }
    return a
}

fn row(n: Int64) -> Row {
    let mut tags = ["t" + n.to_string()]
    for i in 0..n % 4 {
        let last = tags[i] + "." + i.to_string()
        tags.push(last)
    }
    return Row { name: "row-" + n.to_string(), tags: tags, total: spin(n) }
}

fn check(n: Int64) -> Int64 {
    assert(n < 50)
    return spin(n)
}
"#;

/// AT-50a: results come back complete and in order, whatever they contain.
#[test]
fn at50a_results_are_the_same_with_any_number_of_threads() {
    let p = Program::new(
        "order",
        &format!(
            r#"{WORK}
fn main() -> Result<Unit, Error> effects [io.stdout] {{
    let mut v = Vec::<Int64>::new()
    for i in 0..300 {{
        v.push(i)
    }}
    let prefix = "p" + v.len().to_string()
    let rows = v.map(|n| row(n)).filter(|r| r.total % 3 != 0)
    for r in rows {{
        print(r.name + " " + r.tags[r.tags.len() - 1] + " " + r.total.to_string())
    }}
    for s in v.map(|n| prefix + "-" + spin(n).to_string()) {{
        print(s)
    }}
    print(v.map(|n| spin(n)).fold(0, |a, b| (a * 7 + b) % 1000003))
    return Ok(())
}}
"#
        ),
    );
    let (out, status, _) = p.run();
    assert_eq!(status, 0);
    assert!(out.lines().count() > 400);
    assert_eq!(p.batches(), 4);
}

/// AT-50b: an error happens when its turn comes, with the same message, and never before.
#[test]
fn at50b_errors_happen_in_order() {
    let p = Program::new(
        "errors",
        &format!(
            r#"{WORK}
fn main() -> Result<Unit, Error> effects [io.stdout] {{
    let v = [1, 2, 3, 70, 4, 80]
    print(v.filter(|n| n < 50).map(|n| check(n)).len())
    print("before")
    print(v.map(|n| check(n)).len())
    print("after")
    return Ok(())
}}
"#
        ),
    );
    let (out, status, err) = p.run();
    assert_eq!(out, "4\nbefore\n");
    assert_ne!(status, 0);
    assert!(!err.is_empty());
}

/// AT-50c: with `fail_fast`, what the tasks after the failed one did is discarded, even if they
/// would have stopped the program.
#[test]
fn at50c_task_groups_keep_their_rules() {
    let p = Program::new(
        "tasks",
        &format!(
            r#"{WORK}
fn main() -> Result<Unit, Error> effects [io.stdout, concurrency.task] {{
    let mut ok = TaskGroup::<String>::new()
    for i in 0..30 {{
        ok.spawn(|tok| {{
            tok.check()?
            return Ok(row(i).name)
        }})
    }}
    for name in ok.run().results()? {{
        print(name)
    }}
    let mut bad = TaskGroup::<Int64>::new()
    for i in 0..30 {{
        bad.spawn(|tok| {{
            if spin(i) >= 0 && i == 3 {{
                return Err(Error::from_code(77))
            }}
            return Ok(check(i * 10))
        }})
    }}
    let report = bad.run()
    print(report.completed_count())
    print(report.cancelled_count())
    print(report.primary_error().unwrap().code())
    return Ok(())
}}
"#
        ),
    );
    let (out, status, err) = p.run();
    assert_eq!(status, 0, "{err}");
    assert!(out.starts_with("row-0\nrow-1\n"));
    assert!(out.ends_with("row-29\n3\n26\n77\n"), "{out}");
    assert_eq!(p.batches(), 2);
}

/// AT-50d: a function that changes what it captured has to run in order, on one thread.
#[test]
fn at50d_functions_with_state_stay_on_one_thread() {
    let p = Program::new(
        "state",
        r#"fn add(v: &mut Vec<Int64>, n: Int64) -> Int64 {
    v.push(n)
    return v.len()
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let mut seen = Vec::<Int64>::new()
    for n in [5, 6, 7, 8].map(|n| add(&mut seen, n)) {
        print(n)
    }
    return Ok(())
}
"#,
    );
    assert_eq!(p.run().0, "1\n2\n3\n4\n");
    assert_eq!(p.batches(), 0);
}
