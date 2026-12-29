//! Acceptance Tests for M20 (`VELO-SPEC-023`):
//! - `AT-27a`: Bit-for-bit WASM vs LLVM Native parity (`O0`/`O1`) under `--profile systems`
//!   for `unsafe { ... }` blocks (statement & expression) and raw pointers `*const T`/`*mut T`
//!   (`Ptr::null`, `Ptr::null_mut`, `.is_null()`, `.as_const()`, `.as_ptr()`, `.as_mut_ptr()`,
//!   `.offset()`, `.add()`, `.sub()`, `.read()`, `.write()`) over `Int64`, `UInt8`, `Decimal`,
//!   and `Copy` structs.
//! - `AT-27b`: Bit-for-bit WASM vs LLVM Native parity (`O0`/`O1`) for deterministic `Arena`
//!   (`Arena::new`, aligned `alloc_bytes` 1/4/8/16, `OutOfMemory (15)`, invalid align/cap
//!   `InvalidFormat (5)`, `reset()`, `reset_zeroize()` verified with raw pointer read, `alloc_raw`).
//! - `AT-27c`: Bit-for-bit WASM vs LLVM Native parity (`O0`/`O1`) for `std::crypto::{zeroize,
//!   ct_eq, ct_select_u8, ct_select_i16, ct_select_u32}` + `velo fmt --check` on
//!   `standard_library/core/crypto.velo` and `examples/systems_arena_and_crypto.velo`.
//! - `AT-27d`: Static negative diagnostics: `unsafe` without `effects [sys.unsafe]` (`E0501`),
//!   `unsafe` under `--profile easy` & `--profile pro` (`E0502`), raw pointer ops outside
//!   `unsafe` (`E0503`), `const_ptr.write` (`E0401`), `arena.reset()` while slice alive (`E0403`),
//!   returning dangling slice from local `Arena` (`E0404`), `Arena` use-after-move (`E0402`),
//!   and `*const &Int64` (`E0312`).

use std::path::PathBuf;
use std::process::Command;
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, Profile, check_source};
use velo_optimizer::OptLevel;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn velo_bin() -> PathBuf {
    let dbg = repo_root().join("target/debug/velo");
    if dbg.exists() {
        dbg
    } else {
        repo_root().join("target/release/velo")
    }
}

#[test]
fn at_27a_systems_unsafe_blocks_and_raw_pointers_parity() {
    let src = r#"
struct Vec2 {
    x: Int64,
    y: Int64,
}

fn main() -> Result<Unit, Error> effects [io.stdout, sys.unsafe] {
    // 1. Null raw pointers
    let nc = Ptr::null::<Int64>()
    let nm = Ptr::null_mut::<UInt8>()
    assert(nc.is_null())
    assert(nm.is_null())
    assert(nm.as_const().is_null())

    // 2. Raw pointer read/write/offset/add/sub on Vec<Int64>
    let mut xs: Vec<Int64> = [100, 200, 300, 400]
    let base: *mut Int64 = xs.as_mut_ptr()
    assert(!base.is_null())
    let total = unsafe {
        let p2 = base.add(2)
        assert(p2.read() == 300)
        p2.write(333)
        let p1 = p2.sub(1)
        p1.write(222)
        let p3 = base.offset(3)
        base.read() + p1.read() + p2.read() + p3.read()
    }
    assert(total == 1055)
    assert(xs[1] == 222)
    assert(xs[2] == 333)

    // 3. Raw pointer on Vec<Decimal> preserves exact base-10 arithmetic
    let mut decs: Vec<Decimal> = [0.1, 0.2]
    let dp: *mut Decimal = decs.as_mut_ptr()
    let dsum = unsafe {
        let a = dp.read()
        let b = dp.add(1).read()
        dp.write(a + b)
        dp.read()
    }
    assert(dsum == 0.3)
    assert(decs[0] == 0.3)

    // 4. Raw pointer on Bytes (`Vec<UInt8>`) and Box<CopyStruct>
    let mut raw: Bytes = [1u8, 2u8, 3u8]
    let bp: *mut UInt8 = raw.as_mut_ptr()
    unsafe {
        bp.add(1).write(99u8)
    }
    assert(raw[1] == 99u8)

    let mut b = Box::new(Vec2 { x: 10, y: 20 })
    let sp: *mut Vec2 = b.as_mut_ptr()
    let got_v = unsafe {
        sp.write(Vec2 { x: 50, y: 70 })
        sp.as_const().read()
    }
    assert(got_v.x == 50)
    assert(got_v.y == 70)

    print(total)
    print(dsum)
    print(raw[1])
    print(got_v.x + got_v.y)
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_27a.velo",
            src,
            CompileOptions {
                profile: Profile::Systems,
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_27a failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "1055\n0.3\n99\n120"
        );
    }
}

#[test]
fn at_27b_deterministic_arena_alignment_oom_and_reset_zeroize_parity() {
    let src = r#"
fn main() -> Result<Unit, Error> effects [io.stdout, sys.unsafe] {
    // Negative capacity rejected with InvalidFormat (5)
    let neg_err = match Arena::new(-1) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(neg_err == 5)

    let mut arena = Arena::new(64)?
    assert(arena.capacity() == 64)
    assert(arena.used() == 0)
    assert(arena.remaining() == 64)

    // Invalid non-power-of-two alignment -> InvalidFormat (5)
    let bad_align = match arena.alloc_bytes(8, 3) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(bad_align == 5)

    // Allocate 5 bytes (align 4) -> used = 5
    let mut s1 = arena.alloc_bytes(5, 4)?
    assert(s1.len() == 5)
    assert(s1[0] == 0u8)
    s1[0] = 0xAAu8
    s1[4] = 0xBBu8
    assert(s1[0] == 0xAAu8)
    assert(arena.used() == 5)

    // Allocate 16 bytes (align 8) -> aligned offset 5 -> 8, end = 24
    let mut s2 = arena.alloc_bytes(16, 8)?
    assert(s2.len() == 16)
    s2[0] = 0xCCu8
    s2[15] = 0xDDu8
    assert(s2[15] == 0xDDu8)
    assert(arena.used() == 24)
    assert(arena.remaining() == 40)

    // OutOfMemory (15) when exceeding remaining capacity
    let oom = match arena.alloc_bytes(48, 8) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(oom == 15)

    // O(1) reset reclaims full capacity
    arena.reset()
    assert(arena.used() == 0)
    assert(arena.remaining() == 64)

    // Verify `reset_zeroize()` actually wipes memory in-place using `alloc_raw()` + `unsafe`
    let rp: *mut UInt8 = arena.alloc_raw(16, 16)?
    unsafe {
        rp.write(0x77u8)
        rp.add(15).write(0x99u8)
        assert(rp.read() == 0x77u8)
        assert(rp.add(15).read() == 0x99u8)
    }
    arena.reset_zeroize()
    assert(arena.used() == 0)
    let after_wipe = unsafe {
        rp.read() | rp.add(15).read()
    }
    assert(after_wipe == 0u8)

    print(arena.capacity())
    print(oom)
    print(after_wipe)
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_27b.velo",
            src,
            CompileOptions {
                profile: Profile::Systems,
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_27b failed at {opt_level:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "64\n15\n0");
    }
}

#[test]
fn at_27c_crypto_zeroize_ct_eq_ct_select_parity_and_fmt_check() {
    let src = r#"
import std::crypto { zeroize, ct_eq, ct_select_u8, ct_select_i16, ct_select_u32 }

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // 1. `ct_eq`: equal, differing first/middle/last byte, different lengths, empty
    let a: Bytes = [0x10u8, 0x20u8, 0x30u8, 0x40u8]
    let b: Bytes = [0x10u8, 0x20u8, 0x30u8, 0x40u8]
    let diff_first: Bytes = [0x11u8, 0x20u8, 0x30u8, 0x40u8]
    let diff_last: Bytes = [0x10u8, 0x20u8, 0x30u8, 0x41u8]
    let shorter: Bytes = [0x10u8, 0x20u8, 0x30u8]
    let empty1 = Bytes::new()
    let empty2 = Bytes::new()

    assert(ct_eq(a.as_slice(), b.as_slice()))
    assert(!ct_eq(a.as_slice(), diff_first.as_slice()))
    assert(!ct_eq(a.as_slice(), diff_last.as_slice()))
    assert(!ct_eq(a.as_slice(), shorter.as_slice()))
    assert(ct_eq(empty1.as_slice(), empty2.as_slice()))

    // 2. Branchless `ct_select_u8`, `ct_select_i16`, `ct_select_u32` (including signed extremes)
    assert(ct_select_u8(true, 0xFFu8, 0x01u8) == 0xFFu8)
    assert(ct_select_u8(false, 0xFFu8, 0x01u8) == 0x01u8)
    let neg_min: Int16 = -32768
    let pos_max: Int16 = 32767
    assert(ct_select_i16(true, neg_min, pos_max) == neg_min)
    assert(ct_select_i16(false, neg_min, pos_max) == pos_max)
    assert(ct_select_u32(true, 0xDEAD_BEEFu32, 0x1234_5678u32) == 0xDEAD_BEEFu32)
    assert(ct_select_u32(false, 0xDEAD_BEEFu32, 0x1234_5678u32) == 0x1234_5678u32)

    // 3. Volatile `zeroize` on secret buffer
    let mut key: Bytes = [0xAAu8, 0xBBu8, 0xCCu8, 0xDDu8, 0xEEu8]
    zeroize(key.as_mut_slice())
    let mut any_nonzero = 0u8
    for byte in &key {
        any_nonzero = any_nonzero | byte
    }
    assert(any_nonzero == 0u8)

    print(any_nonzero)
    print(ct_select_i16(true, neg_min, pos_max))
    print(ct_select_u32(true, 0xDEAD_BEEFu32, 0u32))
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_27c.velo",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_27c failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "0\n-32768\n3735928559"
        );
    }

    // Verify canonical formatting on updated `std::crypto` and new M20 reference example
    for rel in [
        "standard_library/core/crypto.velo",
        "examples/systems_arena_and_crypto.velo",
    ] {
        let fmt_out = Command::new(velo_bin())
            .args(["fmt", "--check", repo_root().join(rel).to_str().unwrap()])
            .output()
            .expect("run velo fmt --check");
        assert!(
            fmt_out.status.success(),
            "`velo fmt --check {rel}` failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&fmt_out.stdout),
            String::from_utf8_lossy(&fmt_out.stderr)
        );
    }
}

#[test]
fn at_27d_rejects_unsafe_without_effect_or_systems_profile_and_arena_misuse() {
    // 1. `unsafe { ... }` without `effects [sys.unsafe]` -> E0501 (even under `--profile systems`)
    let no_effect = r#"
fn bad() -> Unit {
    unsafe {
        let _p = Ptr::null::<Int64>()
    }
}
fn main() -> Unit {}
"#;
    let r1 = check_source(
        "no_effect.velo",
        no_effect,
        CompileOptions {
            profile: Profile::Systems,
            ..CompileOptions::default()
        },
    );
    assert!(
        r1.diagnostics.items().iter().any(|d| d.code == "E0501"),
        "expected E0501 for unsafe block without `effects [sys.unsafe]`, got: {:?}",
        r1.diagnostics.items()
    );

    // 2. `unsafe { ... }` with `effects [sys.unsafe]` under `--profile easy` & `--profile pro` -> E0502
    let wrong_profile = r#"
fn bad() -> Unit effects [sys.unsafe] {
    unsafe {
        let _p = Ptr::null::<Int64>()
    }
}
fn main() -> Unit {}
"#;
    for prof in [Profile::Easy, Profile::Pro] {
        let rp = check_source(
            "wrong_profile.velo",
            wrong_profile,
            CompileOptions {
                profile: prof,
                ..CompileOptions::default()
            },
        );
        assert!(
            rp.diagnostics.items().iter().any(|d| d.code == "E0502"),
            "expected E0502 for `sys.unsafe` under {prof:?}, got: {:?}",
            rp.diagnostics.items()
        );
    }

    // 3. Raw pointer read/write/offset/add/sub outside `unsafe { ... }` -> E0503,
    //    and `.write()` on `*const T` -> E0401
    let outside_unsafe = r#"
fn main() -> Unit effects [sys.unsafe] {
    let mut v: Vec<Int64> = [1, 2]
    let cp: *const Int64 = v.as_ptr()
    let mp: *mut Int64 = v.as_mut_ptr()
    let _a = cp.read()
    mp.write(9)
    let _b = cp.offset(1)
    let _c = mp.add(1)
    let _d = mp.sub(1)
    unsafe {
        cp.write(5)
    }
}
"#;
    let r3 = check_source(
        "outside_unsafe.velo",
        outside_unsafe,
        CompileOptions {
            profile: Profile::Systems,
            ..CompileOptions::default()
        },
    );
    let e0503_count = r3
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0503")
        .count();
    assert!(
        e0503_count >= 5,
        "expected >=5 E0503 diagnostics for raw ptr ops outside unsafe, got {e0503_count}: {:?}",
        r3.diagnostics.items()
    );
    assert!(
        r3.diagnostics.items().iter().any(|d| d.code == "E0401"),
        "expected E0401 for `.write()` on `*const T`, got: {:?}",
        r3.diagnostics.items()
    );

    // 4. Arena CFG/NLL borrow safety (`E0403` on reset while slice live, `E0404` on dangling return,
    //    `E0402` on use-after-move) + `*const &Int64` (`E0312`)
    let arena_conflict = r#"
fn main() -> Result<Unit, Error> {
    let mut a = Arena::new(64)?
    let mut buf = a.alloc_bytes(16, 8)?
    a.reset()
    buf[0] = 1u8
    return Ok(())
}
"#;
    let r4 = check_source("arena_conflict.velo", arena_conflict, CompileOptions::default());
    assert!(
        r4.diagnostics.items().iter().any(|d| d.code == "E0403"),
        "expected E0403 on `a.reset()` while Arena slice is live, got: {:?}",
        r4.diagnostics.items()
    );

    let arena_dangle = r#"
fn bad_arena_slice() -> Result<&mut [UInt8], Error> {
    let mut a = Arena::new(64)?
    return a.alloc_bytes(16, 8)
}
fn main() -> Unit {}
"#;
    let r5 = check_source("arena_dangle.velo", arena_dangle, CompileOptions::default());
    assert!(
        r5.diagnostics.items().iter().any(|d| d.code == "E0404"),
        "expected E0404 when returning Arena slice borrowing local Arena, got: {:?}",
        r5.diagnostics.items()
    );

    let arena_move = r#"
fn consume(a: Arena) -> Int64 {
    return a.capacity()
}
fn main() -> Result<Unit, Error> {
    let a = Arena::new(32)?
    let _c = consume(a)
    let _u = a.used()
    return Ok(())
}
"#;
    let r6 = check_source("arena_move.velo", arena_move, CompileOptions::default());
    assert!(
        r6.diagnostics.items().iter().any(|d| d.code == "E0402"),
        "expected E0402 on use-after-move of Arena, got: {:?}",
        r6.diagnostics.items()
    );

    let raw_ptr_to_ref = r#"
fn bad(p: *const &Int64) -> Bool {
    return p.is_null()
}
fn main() -> Unit {}
"#;
    let r7 = check_source("raw_ptr_ref.velo", raw_ptr_to_ref, CompileOptions::default());
    assert!(
        r7.diagnostics.items().iter().any(|d| d.code == "E0312"),
        "expected E0312 for `*const &Int64`, got: {:?}",
        r7.diagnostics.items()
    );
}
