//! Acceptance Tests for M22 (`VELO-SPEC-025`):
//! - `AT-29a`: Bit-for-bit WASM vs LLVM Native (`O0`/`O1`) parity against all 12 official
//!   NIST FIPS 202 test vectors for `std::sha3::{sha3_256, sha3_512, sha3_256_hex, sha3_512_hex,
//!   shake128, shake256}` (empty, `"abc"`, multi-block `"a"*200`, negative `out_len` -> `5`).
//! - `AT-29b`: Bit-for-bit WASM vs LLVM Native (`O0`/`O1`) parity against official NIST FIPS 203
//!   / OpenSSL 3.6.2 `ML-KEM-768` Known-Answer Test (`ek` 1184B, `dk` 2400B, `ct` 1088B, `ss` 32B)
//!   plus constant-time implicit rejection on 1-bit ciphertext tampering (`SHAKE256(z || ct', 32)`).
//! - `AT-29c`: Live OS/WASI CSPRNG `ML-KEM-768` key exchange (`--allow-random`) vs Default Deny
//!   (`PermissionDenied = 14`) across WASM and LLVM Native, FIPS 203 §7.2/§7.3 malformed key
//!   rejections (`InvalidFormat = 5`), and `velo fmt --check` on new stdlib + example files.
//! - `AT-29d`: Static negative checks: calling `ml_kem_768_keygen` / `ml_kem_768_encaps` without
//!   `effects [crypto.random]` (`E0501`), Move semantics on `MlKem768KeyPair` / `MlKem768Encap`
//!   (`E0402`), and discarded `Result` (`W0101`).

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
fn at_29a_nist_fips_202_sha3_and_shake_parity() {
    let src = r#"
import std::hash { bytes_to_hex }
import std::sha3 { sha3_256, sha3_512, sha3_256_hex, sha3_512_hex, shake128, shake256 }

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let empty = Bytes::new()
    let abc = "abc".as_bytes()
    let mut a200 = Bytes::new()
    let mut i = 0
    while i < 200 {
        a200.push(0x61u8)
        i = i + 1
    }

    // SHA3-256 (empty, "abc", multi-block 200 bytes > rate 136)
    assert(sha3_256(empty.as_slice()).len() == 32)
    assert(sha3_256_hex(empty.as_slice()) == "a7ffc6f8bf1ed76651c14756a061d662f580ff4de43b49fa82d80a4b80f8434a")
    assert(sha3_256_hex(abc.as_slice()) == "3a985da74fe225b2045c172d6bd390bd855f086e3e9d525b46bfe24511431532")
    assert(sha3_256_hex(a200.as_slice()) == "cce34485baf2bf2aca99b94833892a4f52896d3d153f7b840cc4f9fe695f1387")

    // SHA3-512 (empty, "abc", multi-block 200 bytes > rate 72)
    assert(sha3_512(empty.as_slice()).len() == 64)
    assert(sha3_512_hex(empty.as_slice()) == "a69f73cca23a9ac5c8b567dc185a756e97c982164fe25859e0d1dcc1475c80a615b2123af1f5f94c11e3e9402c3ac558f500199d95b6d3e301758586281dcd26")
    assert(sha3_512_hex(abc.as_slice()) == "b751850b1a57168a5693cd924b6b096e08f621827444f70d884f5d0240d2712e10e116e9192af3c91a7ec57647e3934057340b4cf408d5a56592f8274eec53f0")
    assert(sha3_512_hex(a200.as_slice()) == "eae6c85c6904f11075de9f9d5e1064371d000510fa3d2d79d40cf9be34892fb01859d0a0234e138bcb0ad5c84f6c0dca226a414b0c9a2897cb695f5185fe36ec")

    // SHAKE128 (empty, "abc", multi-block 200 bytes > rate 168)
    let s128_e = shake128(empty.as_slice(), 32)?
    let s128_abc = shake128(abc.as_slice(), 32)?
    let s128_200 = shake128(a200.as_slice(), 32)?
    assert(bytes_to_hex(s128_e.as_slice()) == "7f9c2ba4e88f827d616045507605853ed73b8093f6efbc88eb1a6eacfa66ef26")
    assert(bytes_to_hex(s128_abc.as_slice()) == "5881092dd818bf5cf8a3ddb793fbcba74097d5c526a6d35f97b83351940f2cc8")
    assert(bytes_to_hex(s128_200.as_slice()) == "70ac9b97e891be583e08929ce4cce50d346b05f9597356d6af94d4643d2af3b6")

    // SHAKE256 (empty, "abc", multi-block 200 bytes > rate 136)
    let s256_e = shake256(empty.as_slice(), 32)?
    let s256_abc = shake256(abc.as_slice(), 32)?
    let s256_200 = shake256(a200.as_slice(), 32)?
    assert(bytes_to_hex(s256_e.as_slice()) == "46b9dd2b0ba88d13233b3feb743eeb243fcd52ea62b81b82b50c27646ed5762f")
    assert(bytes_to_hex(s256_abc.as_slice()) == "483366601360a8771c6863080cc4114d8db44530f8f1e1ee4f94ea37e78b5739")
    assert(bytes_to_hex(s256_200.as_slice()) == "e49647491c9d12d125a2f75826c96f6307d2fabebcbb9fb1616d76b09499380e")

    // Multi-block squeeze (840 bytes = 5 full SHAKE128 blocks) + negative length error
    let big_xof = shake128(abc.as_slice(), 840)?
    assert(big_xof.len() == 840)
    let neg_code = match shake256(abc.as_slice(), -1) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(neg_code == 5)

    print("fips202_ok")
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_29a.velo",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_29a failed at {opt_level:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "fips202_ok");
    }
}

#[test]
fn at_29b_nist_fips_203_ml_kem_768_kat_and_implicit_rejection_parity() {
    let src = r#"
import std::hash { bytes_to_hex, sha256_bytes }
import std::sha3 { shake256 }
import std::crypto { ct_eq }
import std::crypto::pqc {
    ml_kem_768_keygen_derand,
    ml_kem_768_encaps_derand,
    ml_kem_768_decaps,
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
    let d = seq_bytes(0, 32)
    let z = seq_bytes(32, 32)
    let m = seq_bytes(64, 32)

    let kp = ml_kem_768_keygen_derand(d.as_slice(), z.as_slice())?
    assert(kp.ek.len() == 1184)
    assert(kp.dk.len() == 2400)

    let ek_sha = sha256_bytes(kp.ek.as_slice())
    let dk_sha = sha256_bytes(kp.dk.as_slice())
    assert(bytes_to_hex(ek_sha.as_slice()) == "0b7934c83125c788995e2ba6bd761e33046b3e40571be53e023309a29f398cc9")
    assert(bytes_to_hex(dk_sha.as_slice()) == "dac268bde6a8dd238e9887117d6b664e7a7a9350ad6b7c08a948e504809572a5")

    let enc = ml_kem_768_encaps_derand(kp.ek.as_slice(), m.as_slice())?
    assert(enc.ciphertext.len() == 1088)
    assert(enc.shared_secret.len() == 32)
    let ct_sha = sha256_bytes(enc.ciphertext.as_slice())
    assert(bytes_to_hex(ct_sha.as_slice()) == "dbf4e9aa48b078ad46ec1c9c47bda8c2d2fec9d0e7a21bd48d2238a2abedb856")
    assert(bytes_to_hex(enc.shared_secret.as_slice()) == "9cddd089ffe70e3996e76f7c8d06746df34d07e8657bc0fcf2bb0e1c3084aea1")

    let dec = ml_kem_768_decaps(kp.dk.as_slice(), enc.ciphertext.as_slice())?
    assert(ct_eq(enc.shared_secret.as_slice(), dec.as_slice()))

    // Flip 1 bit of ciphertext -> must silently return SHAKE256(z || tampered_ct, 32) != ss
    let mut tampered = Bytes::new()
    let mut i = 0
    while i < enc.ciphertext.len() {
        tampered.push(enc.ciphertext[i])
        i = i + 1
    }
    tampered[0] = tampered[0] ^ 0x01u8

    let rej = ml_kem_768_decaps(kp.dk.as_slice(), tampered.as_slice())?
    assert(!ct_eq(enc.shared_secret.as_slice(), rej.as_slice()))

    let mut j_in = Bytes::new()
    let mut zi = 0
    while zi < 32 {
        j_in.push(z[zi])
        zi = zi + 1
    }
    let mut ci = 0
    while ci < 1088 {
        j_in.push(tampered[ci])
        ci = ci + 1
    }
    let expected_rej = shake256(j_in.as_slice(), 32)?
    assert(ct_eq(rej.as_slice(), expected_rej.as_slice()))
    assert(bytes_to_hex(rej.as_slice()) == "dcfc80c6db46ff7028e3a4398651c063ae7a42c107a6dc8cb07141861698ab92")

    print(bytes_to_hex(dec.as_slice()))
    print(bytes_to_hex(rej.as_slice()))
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_29b.velo",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_29b failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "9cddd089ffe70e3996e76f7c8d06746df34d07e8657bc0fcf2bb0e1c3084aea1\n\
             dcfc80c6db46ff7028e3a4398651c063ae7a42c107a6dc8cb07141861698ab92"
        );
    }
}

#[test]
fn at_29c_ml_kem_768_live_csprng_validation_and_fmt_check() {
    // 1. Input validation checks (FIPS 203 §7.2 modulus check, §7.3 hash check, bad lengths)
    let validation_src = r#"
import std::crypto::pqc {
    ml_kem_768_keygen_derand,
    ml_kem_768_encaps_derand,
    ml_kem_768_decaps,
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

fn main() -> Result<Unit, Error> effects [io.stdout] {
    let d = fill_bytes(0x11u8, 32)
    let z = fill_bytes(0x22u8, 32)
    let m = fill_bytes(0x33u8, 32)
    let short = fill_bytes(0x00u8, 16)

    // Bad seed lengths -> InvalidFormat (5)
    let e_d = match ml_kem_768_keygen_derand(short.as_slice(), z.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(e_d == 5)

    let kp = ml_kem_768_keygen_derand(d.as_slice(), z.as_slice())?
    let enc = ml_kem_768_encaps_derand(kp.ek.as_slice(), m.as_slice())?

    // FIPS 203 §7.2: `ek` with 12-bit coefficient == 3329 (0x0D01) must fail with InvalidFormat (5)
    let mut bad_ek = Bytes::new()
    let mut i = 0
    while i < kp.ek.len() {
        bad_ek.push(kp.ek[i])
        i = i + 1
    }
    bad_ek[0] = 0x01u8
    bad_ek[1] = 0x0Du8
    let e_ek_mod = match ml_kem_768_encaps_derand(bad_ek.as_slice(), m.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(e_ek_mod == 5)

    // FIPS 203 §7.3: `dk` with tampered embedded `H(ek)` at byte 2336 must fail with InvalidFormat (5)
    let mut bad_dk = Bytes::new()
    let mut j = 0
    while j < kp.dk.len() {
        bad_dk.push(kp.dk[j])
        j = j + 1
    }
    bad_dk[2336] = bad_dk[2336] ^ 0xFFu8
    let e_dk_hash = match ml_kem_768_decaps(bad_dk.as_slice(), enc.ciphertext.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(e_dk_hash == 5)

    // Bad ek / dk / ct lengths -> InvalidFormat (5)
    let e_ek_len = match ml_kem_768_encaps_derand(short.as_slice(), m.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    let e_ct_len = match ml_kem_768_decaps(kp.dk.as_slice(), short.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(e_ek_len == 5)
    assert(e_ct_len == 5)

    print("validation_ok")
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_29c_val.velo",
            validation_src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_29c validation failed at {opt_level:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "validation_ok");
    }

    // 2. Live OS/WASI CSPRNG round-trip (`--allow-random`) vs Default Deny across WASM & Native
    let example_path = repo_root().join("examples/pqc_ml_kem_768.velo");
    let example_str = example_path.to_str().unwrap();

    for target_args in [&[][..], &["--target", "native"][..]] {
        let mut deny_cmd = Command::new(velo_bin());
        deny_cmd.arg("run").args(target_args).arg(example_str);
        let deny_out = deny_cmd.output().expect("run example default deny");
        assert!(
            deny_out.status.success(),
            "default-deny run failed for {target_args:?}: {}",
            String::from_utf8_lossy(&deny_out.stderr)
        );
        let deny_stdout = String::from_utf8_lossy(&deny_out.stdout);
        assert!(
            deny_stdout.contains("csprng_default_deny_ok"),
            "expected Default Deny marker for {target_args:?}, got:\n{deny_stdout}"
        );

        let mut live_cmd = Command::new(velo_bin());
        live_cmd
            .arg("run")
            .args(target_args)
            .arg("--allow-random")
            .arg(example_str);
        let live_out = live_cmd.output().expect("run example live CSPRNG");
        assert!(
            live_out.status.success(),
            "live CSPRNG run failed for {target_args:?}: {}",
            String::from_utf8_lossy(&live_out.stderr)
        );
        let live_stdout = String::from_utf8_lossy(&live_out.stdout);
        assert!(
            live_stdout.contains("live_pqc_ok"),
            "expected live PQC marker for {target_args:?}, got:\n{live_stdout}"
        );
    }

    // 3. Canonical formatting check on new stdlib modules and example + `velo doc` coverage
    for rel in [
        "standard_library/core/sha3.velo",
        "standard_library/core/pqc.velo",
        "examples/pqc_ml_kem_768.velo",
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
        std::env::temp_dir().join(format!("velo_m22_pqc_doc_{}.md", std::process::id()));
    let doc_out = Command::new(velo_bin())
        .args([
            "doc",
            repo_root().join("standard_library/core").to_str().unwrap(),
            "-o",
            doc_md_path.to_str().unwrap(),
        ])
        .output()
        .expect("run velo doc");
    assert!(
        doc_out.status.success(),
        "`velo doc standard_library/core` failed: {}",
        String::from_utf8_lossy(&doc_out.stderr)
    );
    let doc_md = std::fs::read_to_string(&doc_md_path).expect("read doc markdown");
    let _ = std::fs::remove_file(&doc_md_path);
    for expected in [
        "sha3.velo",
        "pqc.velo",
        "sha3_256",
        "shake256",
        "MlKem768KeyPair",
        "ml_kem_768_decaps",
    ] {
        assert!(
            doc_md.contains(expected),
            "`velo doc` output missing `{expected}`"
        );
    }
}

#[test]
fn at_29d_pqc_static_effect_move_and_discard_result_diagnostics() {
    // 1. Calling `ml_kem_768_keygen` / `ml_kem_768_encaps` without `effects [crypto.random]` -> E0501
    let missing_effect = r#"
import std::crypto::pqc { ml_kem_768_keygen, ml_kem_768_encaps }

fn bad() -> Result<Unit, Error> {
    let kp = ml_kem_768_keygen()?
    let _enc = ml_kem_768_encaps(kp.ek.as_slice())?
    return Ok(())
}
fn main() -> Unit {}
"#;
    let r1 = check_source("pqc_missing_eff.velo", missing_effect, CompileOptions::default());
    let e0501_count = r1
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0501")
        .count();
    assert!(
        e0501_count >= 2,
        "expected >=2 E0501 diagnostics for missing `crypto.random`, got {e0501_count}: {:?}",
        r1.diagnostics.items()
    );

    // 2. Non-Copy Move semantics on `MlKem768KeyPair` and `MlKem768Encap` -> E0402
    let use_after_move = r#"
import std::crypto::pqc { MlKem768KeyPair, MlKem768Encap, ml_kem_768_keygen, ml_kem_768_encaps }

fn take_kp(kp: MlKem768KeyPair) -> Int64 {
    return kp.ek.len()
}

fn take_enc(enc: MlKem768Encap) -> Int64 {
    return enc.ciphertext.len()
}

fn main() -> Result<Unit, Error> effects [crypto.random] {
    let kp = ml_kem_768_keygen()?
    let enc = ml_kem_768_encaps(kp.ek.as_slice())?
    let _n1 = take_kp(kp)
    let _bad1 = kp.dk.len()
    let _n2 = take_enc(enc)
    let _bad2 = enc.shared_secret.len()
    return Ok(())
}
"#;
    let r2 = check_source("pqc_uam.velo", use_after_move, CompileOptions::default());
    let e0402_count = r2
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "E0402")
        .count();
    assert!(
        e0402_count >= 2,
        "expected >=2 E0402 diagnostics on moved PQC secrets, got {e0402_count}: {:?}",
        r2.diagnostics.items()
    );

    // 3. Discarded Result from `ml_kem_768_decaps` / `shake256` -> W0101
    let discard_res = r#"
import std::sha3 { shake256 }
import std::crypto::pqc { ml_kem_768_decaps }

fn main() -> Unit {
    let b = Bytes::new()
    shake256(b.as_slice(), 32)
    ml_kem_768_decaps(b.as_slice(), b.as_slice())
}
"#;
    let r3 = check_source("pqc_discard.velo", discard_res, CompileOptions::default());
    let w0101_count = r3
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "W0101")
        .count();
    assert!(
        w0101_count >= 2,
        "expected >=2 W0101 diagnostics for discarded PQC/SHAKE Result, got {w0101_count}: {:?}",
        r3.diagnostics.items()
    );
}
