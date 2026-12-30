//! Acceptance Tests for M24 (`VELO-SPEC-027`):
//! - `AT-31a`: Bit-for-bit WASM vs LLVM Native (`O0`/`O1`) parity against official NIST FIPS 204
//!   / OpenSSL 3.6.2 `ML-DSA-65` KAT (`pk` 1,952 B, `sk` 4,032 B, `sig` 3,309 B, domain context
//!   `"velo-tx-v1"`, exact SHA-256 digests + `ml_dsa_65_verify` == `true`).
//! - `AT-31b`: Cryptographic rejection (`Ok(false)`) on 1-bit tamper in message, context, `c_tilde`,
//!   `z`, hints `h`, and wrong public key + `Err(InvalidFormat = 5)` on invalid sizes and `ctx > 255`
//!   across WASM and LLVM Native (`O0`/`O1`).
//! - `AT-31c`: Live OS/WASI CSPRNG keygen + hedged `ml_dsa_65_sign` + `ml_dsa_65_verify` under
//!   `--allow-random` vs Default Deny (`PermissionDenied = 14`) across WASM & Native, plus
//!   `velo fmt --check` and `velo doc` coverage of `pqc_dsa.velo`.
//! - `AT-31d`: Static negative diagnostics: omitting `effects [crypto.random]` on `ml_dsa_65_keygen`
//!   / `ml_dsa_65_sign` (`E0501`), Move semantics on `MlDsa65KeyPair` (`E0402`), and discarded
//!   `Result` on `ml_dsa_65_verify` (`W0101`).

use std::path::PathBuf;
use std::process::Command;
use velo_acceptance_tests::assert_wasm_and_native_parity;
use velo_driver::{CompileOptions, check_source};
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
fn at_31a_nist_fips_204_ml_dsa_65_openssl_kat_parity() {
    let src = r#"
import std::hash { bytes_to_hex, sha256_bytes }
import std::crypto::pqc_dsa {
    ml_dsa_65_keygen_derand,
    ml_dsa_65_sign_deterministic,
    ml_dsa_65_verify,
}

fn seq_bytes(start: Int64, len: Int64) -> Bytes {
    let mut out = Bytes::new()
    let mut i = 0
    while i < len {
        out.push(UInt8::try_from_i64(start + i).unwrap())
        i = i + 1
    }
    return out
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let xi = seq_bytes(0, 32)
    let msg = "VELO|PAY|USD|999999.95|POST-QUANTUM-SIGNED".as_bytes()
    let ctx = "velo-tx-v1".as_bytes()

    let kp = ml_dsa_65_keygen_derand(xi.as_slice())?
    assert(kp.pk.len() == 1952)
    assert(kp.sk.len() == 4032)

    let pk_sha = sha256_bytes(kp.pk.as_slice())
    let sk_sha = sha256_bytes(kp.sk.as_slice())
    assert(bytes_to_hex(pk_sha.as_slice()) == "d666806e11cee19a7c989f7445f90dd419cf4d2d51db8c0fdb4c0f0a542238c9")
    assert(bytes_to_hex(sk_sha.as_slice()) == "9f1e24f47795fe50040384e3d6183988047170fa2d866406b70fe0a3f8216063")

    let sig = ml_dsa_65_sign_deterministic(kp.sk.as_slice(), msg.as_slice(), ctx.as_slice())?
    assert(sig.len() == 3309)
    let sig_sha = sha256_bytes(sig.as_slice())
    assert(bytes_to_hex(sig_sha.as_slice()) == "abccd5109e39927fed8cf49eeb5238b21b5df9efe765713ce480e38d788eecea")

    let ok = ml_dsa_65_verify(kp.pk.as_slice(), msg.as_slice(), sig.as_slice(), ctx.as_slice())?
    assert(ok)

    print(bytes_to_hex(sig_sha.as_slice()))
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_31a.velo",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_31a failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "abccd5109e39927fed8cf49eeb5238b21b5df9efe765713ce480e38d788eecea"
        );
    }
}

#[test]
fn at_31b_ml_dsa_65_tamper_and_malformed_input_rejections_parity() {
    let src = r#"
import std::crypto::pqc_dsa {
    ml_dsa_65_keygen_derand,
    ml_dsa_65_sign_deterministic,
    ml_dsa_65_sign_derand,
    ml_dsa_65_verify,
}

fn fill_bytes(val: UInt8, len: Int64) -> Bytes {
    let mut out = Bytes::new()
    let mut i = 0
    while i < len {
        out.push(val)
        i = i + 1
    }
    return out
}

fn clone_and_flip(src: &[UInt8], idx: Int64) -> Bytes {
    let mut out = Bytes::new()
    let mut i = 0
    while i < src.len() {
        out.push(src[i])
        i = i + 1
    }
    out[idx] = out[idx] ^ 0x01u8
    return out
}

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let xi1 = fill_bytes(0x11u8, 32)
    let xi2 = fill_bytes(0x22u8, 32)
    let kp1 = ml_dsa_65_keygen_derand(xi1.as_slice())?
    let kp2 = ml_dsa_65_keygen_derand(xi2.as_slice())?

    let msg = "AUDIT-RECORD-001".as_bytes()
    let ctx = "prod-ledger".as_bytes()
    let sig = ml_dsa_65_sign_deterministic(kp1.sk.as_slice(), msg.as_slice(), ctx.as_slice())?
    assert(ml_dsa_65_verify(kp1.pk.as_slice(), msg.as_slice(), sig.as_slice(), ctx.as_slice())?)

    // 1. Tamper message -> Ok(false)
    let bad_msg = "AUDIT-RECORD-002".as_bytes()
    assert(!ml_dsa_65_verify(kp1.pk.as_slice(), bad_msg.as_slice(), sig.as_slice(), ctx.as_slice())?)

    // 2. Tamper context -> Ok(false)
    let bad_ctx = "staging-ledger".as_bytes()
    assert(!ml_dsa_65_verify(kp1.pk.as_slice(), msg.as_slice(), sig.as_slice(), bad_ctx.as_slice())?)

    // 3. Tamper c_tilde [0], z [100], and hint tail [3308] -> Ok(false)
    let bad_ctilde = clone_and_flip(sig.as_slice(), 0)
    let bad_z = clone_and_flip(sig.as_slice(), 100)
    let bad_h = clone_and_flip(sig.as_slice(), 3308)
    assert(!ml_dsa_65_verify(kp1.pk.as_slice(), msg.as_slice(), bad_ctilde.as_slice(), ctx.as_slice())?)
    assert(!ml_dsa_65_verify(kp1.pk.as_slice(), msg.as_slice(), bad_z.as_slice(), ctx.as_slice())?)
    assert(!ml_dsa_65_verify(kp1.pk.as_slice(), msg.as_slice(), bad_h.as_slice(), ctx.as_slice())?)

    // 4. Wrong public key -> Ok(false)
    assert(!ml_dsa_65_verify(kp2.pk.as_slice(), msg.as_slice(), sig.as_slice(), ctx.as_slice())?)

    // 5. Malformed lengths and ctx > 255 -> Err(InvalidFormat = 5)
    let short = fill_bytes(0u8, 16)
    let long_ctx = fill_bytes(0x41u8, 256)
    let e_xi = match ml_dsa_65_keygen_derand(short.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    let e_sk = match ml_dsa_65_sign_deterministic(short.as_slice(), msg.as_slice(), ctx.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    let e_rnd = match ml_dsa_65_sign_derand(kp1.sk.as_slice(), msg.as_slice(), ctx.as_slice(), short.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    let e_pk = match ml_dsa_65_verify(short.as_slice(), msg.as_slice(), sig.as_slice(), ctx.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    let e_sig = match ml_dsa_65_verify(kp1.pk.as_slice(), msg.as_slice(), short.as_slice(), ctx.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    let e_ctx = match ml_dsa_65_verify(kp1.pk.as_slice(), msg.as_slice(), sig.as_slice(), long_ctx.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(e_xi == 5 && e_sk == 5 && e_rnd == 5 && e_pk == 5 && e_sig == 5 && e_ctx == 5)

    print("dsa_rejections_ok")
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_31b.velo",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_31b failed at {opt_level:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "dsa_rejections_ok");
    }
}

#[test]
fn at_31c_ml_dsa_65_live_csprng_default_deny_fmt_and_doc() {
    let example_path = repo_root().join("examples/pqc_ml_dsa_65.velo");
    let example_str = example_path.to_str().unwrap();

    for target_args in [&[][..], &["--target", "native"][..]] {
        let deny_out = Command::new(velo_bin())
            .arg("run")
            .args(target_args)
            .arg(example_str)
            .output()
            .expect("run default-deny pqc_ml_dsa_65");
        assert!(
            deny_out.status.success(),
            "default-deny run failed for {target_args:?}: {}",
            String::from_utf8_lossy(&deny_out.stderr)
        );
        assert!(
            String::from_utf8_lossy(&deny_out.stdout).contains("csprng_default_deny_ok"),
            "missing csprng_default_deny_ok for {target_args:?}"
        );

        let live_out = Command::new(velo_bin())
            .arg("run")
            .args(target_args)
            .arg("--allow-random")
            .arg(example_str)
            .output()
            .expect("run live CSPRNG pqc_ml_dsa_65");
        assert!(
            live_out.status.success(),
            "live CSPRNG run failed for {target_args:?}: {}",
            String::from_utf8_lossy(&live_out.stderr)
        );
        let stdout = String::from_utf8_lossy(&live_out.stdout);
        assert!(
            stdout.contains("abccd5109e39927fed8cf49eeb5238b21b5df9efe765713ce480e38d788eecea")
                && stdout.contains("live_ml_dsa_65_ok"),
            "unexpected live stdout for {target_args:?}:\n{stdout}"
        );
    }

    for rel in [
        "standard_library/core/pqc_dsa.velo",
        "examples/pqc_ml_dsa_65.velo",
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

    let doc_md_path =
        std::env::temp_dir().join(format!("velo_m24_dsa_doc_{}.md", std::process::id()));
    let doc_out = Command::new(velo_bin())
        .args([
            "doc",
            repo_root().join("standard_library/core").to_str().unwrap(),
            "-o",
            doc_md_path.to_str().unwrap(),
        ])
        .output()
        .expect("run velo doc");
    assert!(doc_out.status.success());
    let doc_md = std::fs::read_to_string(&doc_md_path).expect("read doc markdown");
    let _ = std::fs::remove_file(&doc_md_path);
    for expected in [
        "pqc_dsa.velo",
        "MlDsa65KeyPair",
        "ml_dsa_65_keygen",
        "ml_dsa_65_sign",
        "ml_dsa_65_verify",
    ] {
        assert!(
            doc_md.contains(expected),
            "`velo doc` output missing `{expected}`"
        );
    }
}

#[test]
fn at_31d_ml_dsa_65_static_effect_move_and_discard_diagnostics() {
    // 1. Missing `effects [crypto.random]` on `ml_dsa_65_keygen` / `ml_dsa_65_sign` -> E0501
    let missing_eff = r#"
import std::crypto::pqc_dsa { ml_dsa_65_keygen, ml_dsa_65_sign }

fn bad() -> Result<Unit, Error> {
    let kp = ml_dsa_65_keygen()?
    let b = Bytes::new()
    let _sig = ml_dsa_65_sign(kp.sk.as_slice(), b.as_slice(), b.as_slice())?
    return Ok(())
}
fn main() -> Unit {}
"#;
    let r1 = check_source("dsa_no_eff.velo", missing_eff, CompileOptions::default());
    let e0501_count = r1
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0501")
        .count();
    assert!(
        e0501_count >= 2,
        "expected >=2 E0501 diagnostics, got {e0501_count}: {:?}",
        r1.diagnostics.items()
    );

    // 2. Non-Copy Move semantics on `MlDsa65KeyPair` -> E0402
    let uam = r#"
import std::crypto::pqc_dsa { MlDsa65KeyPair, ml_dsa_65_keygen }

fn consume(kp: MlDsa65KeyPair) -> Int64 {
    return kp.pk.len()
}

fn main() -> Result<Unit, Error> effects [crypto.random] {
    let kp = ml_dsa_65_keygen()?
    let _n = consume(kp)
    let _bad = kp.sk.len()
    return Ok(())
}
"#;
    let r2 = check_source("dsa_uam.velo", uam, CompileOptions::default());
    assert!(
        r2.diagnostics.items().iter().any(|d| d.code == "E0402"),
        "expected E0402 on moved `MlDsa65KeyPair`, got: {:?}",
        r2.diagnostics.items()
    );

    // 3. Discarded Result on `ml_dsa_65_verify` -> W0101
    let discard_src = r#"
import std::crypto::pqc_dsa { ml_dsa_65_verify }

fn main() -> Unit {
    let b = Bytes::new()
    ml_dsa_65_verify(b.as_slice(), b.as_slice(), b.as_slice(), b.as_slice())
}
"#;
    let r3 = check_source("dsa_discard.velo", discard_src, CompileOptions::default());
    assert!(
        r3.diagnostics.items().iter().any(|d| d.code == "W0101"),
        "expected W0101 for discarded `ml_dsa_65_verify`, got: {:?}",
        r3.diagnostics.items()
    );
}
