//! Acceptance Tests for M17 (`VELO-ADR-008`, `VELO-SPEC-020`):
//! - `AT-24a`: Bit-for-bit WASM vs LLVM Native parity (`O0`/`O1`) for all 8 fixed-width integer
//!   types (`Int8..Int64`, `UInt8..UInt64`), bitwise ops, shifts, wrapping ops, rotates,
//!   lossless `from_*`, checked `try_from_*`, explicit `wrapping_to_*`, unsigned `print`,
//!   nested generics `Vec<Vec<UInt8>>`, and `HashMap<UInt32, UInt8>`.
//! - `AT-24b`: Bit-for-bit WASM vs LLVM parity for `Bytes`, `String::as_bytes`, `String::byte_at`,
//!   strict RFC 3629 `String::from_utf8` (valid ASCII + multibyte + invalid UTF-8 -> `InvalidUtf8 (17)`),
//!   and pure-VELO `std::hash` FIPS 180-4 SHA-256 against the 3 official NIST vectors + `velo fmt --check`.
//! - `AT-24c`: Deterministic runtime traps (`AbiStatus::Overflow = 1` on `UInt8`/`Int8`/`Int32`/`UInt64`
//!   overflow & shift `>= bit_width`; `AbiStatus::DivisionByZero = 2` on integer `/ 0`).
//! - `AT-24d`: Static negative diagnostics (`E0302` mixed widths/lossy `from_*`/non-`UInt32` shift,
//!   `E0308` out-of-range integer literals, `E0301` unary `-` on `UInt*` & bitwise on `Decimal`/`Float64`,
//!   `W0101` discarded `try_from_*` / `String::from_utf8`).

use std::path::PathBuf;
use std::process::Command;
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, check_source};
use velo_optimizer::OptLevel;
use velo_rt_abi::AbiStatus;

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
fn at_24a_fixed_width_ints_bitwise_rotates_conversions_and_hashmap_parity() {
    let src = r#"
fn main() -> Result<Unit, Error> effects [io.stdout] {
    // All 8 fixed-width types + signed minimums & unsigned maximums
    let i8_min: Int8 = -128
    let i8_max: Int8 = 127
    let i16_min: Int16 = -32768
    let i32_min: Int32 = -2147483648
    let u8_max: UInt8 = 0xFFu8
    let u16_max: UInt16 = 0xFFFFu16
    let u32_val: UInt32 = 0xDEAD_BEEFu32
    let u64_max: UInt64 = 0xFFFF_FFFF_FFFF_FFFFu64

    assert(i8_min < i8_max)
    assert(i16_min < 0i16)
    assert(i32_min < 0i32)
    assert(u8_max > 0u8)
    assert(u16_max == 65535u16)
    assert(u64_max > 9223372036854775807u64)

    // Bitwise ops & precedence: `&` binds tighter than `==`
    let flags: UInt32 = 0b1010_0101u32
    assert(flags & 0b0000_0100u32 != 0u32)
    assert((flags | 0b0101_1010u32) == 0xFFu32)
    assert((flags ^ 0xFFu32) == 0b0101_1010u32)
    assert((~0x0Fu8) == 0xF0u8)

    // Arithmetic vs logical right shift
    let neg_i8: Int8 = -16
    assert((neg_i8 >> 2) == -4i8)
    let pos_u8: UInt8 = 0xF0u8
    assert((pos_u8 >> 4) == 0x0Fu8)
    assert((pos_u8 << 1) == 0xE0u8)

    // Explicit wrapping arithmetic & rotations across widths
    assert(250u8.wrapping_add(10u8) == 4u8)
    assert(5u8.wrapping_sub(10u8) == 251u8)
    assert(20u8.wrapping_mul(20u8) == 144u8)
    assert(127i8.wrapping_add(1i8) == -128i8)
    assert(0x81u8.rotate_left(1) == 0x03u8)
    assert(0x81u8.rotate_right(1) == 0xC0u8)
    assert(0x1234u16.rotate_left(4) == 0x2341u16)
    assert(0x1234_5678u32.rotate_right(8) == 0x7812_3456u32)
    assert(0x1234_5678u32.rotate_right(0) == 0x1234_5678u32)
    assert(0x0123_4567_89AB_CDEFu64.rotate_left(8) == 0x2345_6789_ABCD_EF01u64)

    // Safe explicit conversions: lossless `from_*`, checked `try_from_*`, explicit `wrapping_to_*`
    let w1 = UInt32::from_u8(u8_max)
    let w2 = Int64::from_u32(w1)
    let w3 = Int64::from_i8(i8_min)
    assert(w2 == 255)
    assert(w3 == -128)

    let ok_u8 = UInt8::try_from_i64(255)?
    assert(ok_u8 == 255u8)
    let err_u8_hi = UInt8::try_from_i64(256)
    let err_u8_neg = UInt8::try_from_i64(-1)
    let err_i64_max = Int64::try_from_u64(u64_max)
    let ok_i8_min = Int8::try_from_i64(-128)?
    assert(ok_i8_min == -128i8)
    assert(err_u8_hi.is_err())
    assert(err_u8_neg.is_err())
    assert(err_i64_max.is_err())
    let hi_code = match err_u8_hi {
        Ok(_) => -1,
        Err(e) => e.code(),
    }
    assert(hi_code == 1)

    assert(u32_val.wrapping_to_u8() == 0xEFu8)
    assert((-1i8).wrapping_to_u8() == 255u8)

    // Nested generics `Vec<Vec<UInt8>>` + `HashMap<UInt32, UInt8>`
    let mut grid: Vec<Vec<UInt8>> = Vec::<Vec<UInt8>>::new()
    let row: Vec<UInt8> = [1u8, 2u8, 255u8]
    grid.push(row)
    assert(grid[0][2] == 255u8)

    let mut lut = HashMap::<UInt32, UInt8>::new()
    lut.insert(0x100u32, 42u8)
    lut.insert(0x200u32, 200u8)
    assert(lut.get(0x100u32).unwrap() == 42u8)
    assert(lut.get(0x200u32).unwrap() == 200u8)
    assert(lut.keys()[1] == 0x200u32)

    // Print signed & unsigned extremes identically in WASM and LLVM
    print(i8_min)
    print(u8_max)
    print(u32_val)
    print(u64_max)
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_24a.velo",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_24a failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "-128\n255\n3735928559\n18446744073709551615"
        );
    }
}

#[test]
fn at_24b_bytes_utf8_validation_and_pure_velo_sha256_nist_vectors() {
    let src = r#"
import std::hash { sha256_hex, sha256_bytes, bytes_to_hex }

fn main() -> Result<Unit, Error> effects [io.stdout] {
    // String::as_bytes, byte_at, and valid UTF-8 roundtrip (ASCII + multibyte UTF-8 "Perú €")
    let sample = "Perú €"
    let raw: Bytes = sample.as_bytes()
    assert(raw.len() == 9)
    assert(sample.byte_at(0).unwrap() == 0x50u8)
    assert(sample.byte_at(9).is_none())
    assert(sample.byte_at(-1).is_none())

    let restored = String::from_utf8(raw)?
    assert(restored == "Perú €")

    // Invalid UTF-8 sequences rejected with AbiStatus::InvalidUtf8 (17):
    // 1. Standalone invalid byte 0xFF
    let inv1: Bytes = [0xFFu8]
    let inv1_code = match String::from_utf8(inv1) {
        Ok(_) => -1,
        Err(e) => e.code(),
    }
    assert(inv1_code == 17)
    // 2. Overlong 2-byte encoding of '/' (0xC0 0xAF)
    let inv2: Bytes = [0xC0u8, 0xAFu8]
    assert(String::from_utf8(inv2).is_err())
    // 3. UTF-16 surrogate half U+D800 (0xED 0xA0 0x80)
    let inv3: Bytes = [0xEDu8, 0xA0u8, 0x80u8]
    assert(String::from_utf8(inv3).is_err())
    // 4. Truncated 3-byte sequence
    let inv4: Bytes = [0xE2u8, 0x82u8]
    assert(String::from_utf8(inv4).is_err())

    // Official FIPS 180-4 / NIST SHA-256 test vectors computed 100% in pure VELO!
    let empty_s = ""
    let abc_s = "abc"
    let multi_s = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"

    let h_empty = sha256_hex(&empty_s)
    let h_abc = sha256_hex(&abc_s)
    let h_multi = sha256_hex(&multi_s)

    assert(h_empty == "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
    assert(h_abc == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    assert(h_multi == "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1")

    let abc_raw = abc_s.as_bytes()
    let digest_bytes = sha256_bytes(abc_raw.as_slice())
    assert(digest_bytes.len() == 32)
    assert(digest_bytes[0] == 0xBAu8)
    assert(bytes_to_hex(digest_bytes.as_slice()) == h_abc)

    print(h_empty)
    print(h_abc)
    print(h_multi)
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_24b.velo",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_24b failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\n\
             ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\n\
             248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    // Verify canonical formatting on the new std::hash module and reference example
    for rel in [
        "examples/bytes_and_sha256.velo",
        "standard_library/core/hash.velo",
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
fn at_24c_checked_overflow_shift_oob_and_div_zero_trap_deterministically() {
    let cases: [(&str, &str, AbiStatus); 5] = [
        (
            "u8_add_overflow.velo",
            "fn main() -> Unit {\n    let a: UInt8 = 200\n    let b: UInt8 = 100\n    let _c = a + b\n}\n",
            AbiStatus::Overflow,
        ),
        (
            "i8_neg_min_overflow.velo",
            "fn main() -> Unit {\n    let a: Int8 = -128\n    let _b = -a\n}\n",
            AbiStatus::Overflow,
        ),
        (
            "u32_sub_underflow.velo",
            "fn main() -> Unit {\n    let a: UInt32 = 1\n    let b: UInt32 = 2\n    let _c = a - b\n}\n",
            AbiStatus::Overflow,
        ),
        (
            "u32_shift_ge_32_overflow.velo",
            "fn main() -> Unit {\n    let a: UInt32 = 1\n    let s: UInt32 = 32\n    let _c = a << s\n}\n",
            AbiStatus::Overflow,
        ),
        (
            "u32_div_zero.velo",
            "fn main() -> Unit {\n    let a: UInt32 = 10\n    let z: UInt32 = 0\n    let _c = a / z\n}\n",
            AbiStatus::DivisionByZero,
        ),
    ];

    for (name, src, expected_status) in cases {
        for opt_level in [OptLevel::O0, OptLevel::O1] {
            let out = assert_wasm_and_native_parity(
                name,
                src,
                CompileOptions {
                    opt_level,
                    ..CompileOptions::default()
                },
            );
            assert!(
                !out.status.success(),
                "{name} should trap with {expected_status:?} at {opt_level:?}"
            );
            assert_eq!(
                out.status.code(),
                Some(expected_status as i32),
                "{name} exited with {:?}, expected {} ({expected_status:?})",
                out.status.code(),
                expected_status as i32
            );
        }
    }
}

#[test]
fn at_24d_rejects_implicit_mixing_lossy_from_oob_literals_and_invalid_bitwise() {
    let bad_src = r#"
fn main() -> Unit {
    let a: UInt8 = 10
    let b: UInt32 = 20
    let _mix = a + b
    let _lossy = UInt8::from_u32(b)
    let _oob: UInt8 = 256
    let _neg_u = -a
    let d = 1.5
    let _bit_dec = d & 1.0
    let f = 1.5f64
    let _bit_f64 = ~f
    let _bad_shift = b << 2i64
    UInt8::try_from_u32(b)
    String::from_utf8(Bytes::new())
}
"#;
    let res = check_source("at_24d_bad.velo", bad_src, CompileOptions::default());
    let codes: Vec<&str> = res.diagnostics.items().iter().map(|d| d.code).collect();
    assert!(
        codes.iter().filter(|&&c| c == "E0302").count() >= 3,
        "expected >=3 E0302 (mixed widths, lossy from_*, non-UInt32 shift), got: {codes:?}"
    );
    assert!(
        codes.contains(&"E0308"),
        "expected E0308 for out-of-range UInt8 literal 256, got: {codes:?}"
    );
    assert!(
        codes.iter().filter(|&&c| c == "E0301").count() >= 3,
        "expected >=3 E0301 (unary - on UInt8, bitwise on Decimal/Float64), got: {codes:?}"
    );
    assert!(
        codes.iter().filter(|&&c| c == "W0101").count() >= 2,
        "expected >=2 W0101 for unused try_from_u32 and String::from_utf8 Results, got: {codes:?}"
    );
}
