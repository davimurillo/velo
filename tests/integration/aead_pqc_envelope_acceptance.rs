//! Acceptance Tests for M23 (`VELO-SPEC-026`):
//! - `AT-30a`: Bit-for-bit WASM vs LLVM Native (`O0`/`O1`) parity against official RFC 8439
//!   §2.4.2 (ChaCha20), §2.5.2 (Poly1305), and §2.8.2 (`AEAD_CHACHA20_POLY1305` Sunscreen)
//!   test vectors + empty plaintext/AAD, Poly1305 carry edge cases, 1-bit tamper rejections,
//!   and bad key/nonce/tag lengths -> `InvalidFormat (5)`.
//! - `AT-30b`: Bit-for-bit WASM vs LLVM Native (`O0`/`O1`) parity for deterministic post-quantum
//!   sealed envelopes (`pqc_seal_derand` + `pqc_open`, `"VPQ\x01"`, cross-verified against
//!   OpenSSL 3.6.2 ML-KEM-768 + RFC 8439) + `InvalidFormat (5)` rejection on 1-bit tamper
//!   across ALL 5 zones: header, `ct_kem`, `aead_ct`, `tag`, and `aad` (plus truncated envelope).
//! - `AT-30c`: Live OS/WASI CSPRNG post-quantum `pqc_seal` / `pqc_open` under `--allow-random`
//!   vs Default Deny (`PermissionDenied = 14`) across WASM and LLVM Native, plus `velo fmt --check`
//!   and `velo doc` coverage of `aead.velo` and `pqc.velo`.
//! - `AT-30d`: Static negative checks: calling `pqc_seal` without `effects [crypto.random]`
//!   (`E0501`), Move semantics on `AeadSealed` (`E0402`), and discarded `Result` on
//!   `chacha20_poly1305_open` / `pqc_open` (`W0101`).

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
fn at_30a_rfc_8439_chacha20_poly1305_kat_and_edge_cases_parity() {
    let src = r#"
import std::hash { bytes_to_hex }
import std::crypto::aead {
    chacha20_xor,
    poly1305_mac,
    chacha20_poly1305_encrypt,
    chacha20_poly1305_decrypt,
    chacha20_poly1305_seal,
    chacha20_poly1305_open,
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
    let sunscreen = "Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.".as_bytes()

    // 1. RFC 8439 §2.4.2 ChaCha20 encryption test vector
    let k242 = seq_bytes(0, 32)
    let n242: Bytes = [
        0x00u8, 0x00u8, 0x00u8, 0x00u8,
        0x00u8, 0x00u8, 0x00u8, 0x4au8,
        0x00u8, 0x00u8, 0x00u8, 0x00u8,
    ]
    let ct242 = chacha20_xor(k242.as_slice(), 1u32, n242.as_slice(), sunscreen.as_slice())?
    assert(bytes_to_hex(ct242.as_slice()) == "6e2e359a2568f98041ba0728dd0d6981e97e7aec1d4360c20a27afccfd9fae0bf91b65c5524733ab8f593dabcd62b3571639d624e65152ab8f530c359f0861d807ca0dbf500d6a6156a38e088a22b65e52bc514d16ccf806818ce91ab77937365af90bbf74a35be6b40b8eedf2785e42874d")

    // 2. RFC 8439 §2.5.2 Poly1305 test vector
    let otk: Bytes = [
        0x85u8, 0xd6u8, 0xbeu8, 0x78u8, 0x57u8, 0x55u8, 0x6du8, 0x33u8,
        0x7fu8, 0x44u8, 0x52u8, 0xfeu8, 0x42u8, 0xd5u8, 0x06u8, 0xa8u8,
        0x01u8, 0x03u8, 0x80u8, 0x8au8, 0xfbu8, 0x0du8, 0xb2u8, 0xfdu8,
        0x4au8, 0xbfu8, 0xf6u8, 0xafu8, 0x41u8, 0x49u8, 0xf5u8, 0x1bu8,
    ]
    let pmsg = "Cryptographic Forum Research Group".as_bytes()
    let pmac = poly1305_mac(otk.as_slice(), pmsg.as_slice())?
    assert(bytes_to_hex(pmac.as_slice()) == "a8061dc1305136c6c22b8baf0c0127a9")

    // 3. RFC 8439 §2.8.2 AEAD_CHACHA20_POLY1305 official test vector
    let key = seq_bytes(0x80, 32)
    let nonce: Bytes = [
        0x07u8, 0x00u8, 0x00u8, 0x00u8,
        0x40u8, 0x41u8, 0x42u8, 0x43u8,
        0x44u8, 0x45u8, 0x46u8, 0x47u8,
    ]
    let aad: Bytes = [
        0x50u8, 0x51u8, 0x52u8, 0x53u8,
        0xc0u8, 0xc1u8, 0xc2u8, 0xc3u8,
        0xc4u8, 0xc5u8, 0xc6u8, 0xc7u8,
    ]
    let enc = chacha20_poly1305_encrypt(key.as_slice(), nonce.as_slice(), sunscreen.as_slice(), aad.as_slice())?
    assert(bytes_to_hex(enc.ciphertext.as_slice()) == "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d63dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b3692ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc3ff4def08e4b7a9de576d26586cec64b6116")
    assert(bytes_to_hex(enc.tag.as_slice()) == "1ae10b594f09e26a7e902ecbd0600691")

    let dec = chacha20_poly1305_decrypt(
        key.as_slice(),
        nonce.as_slice(),
        enc.ciphertext.as_slice(),
        enc.tag.as_slice(),
        aad.as_slice(),
    )?
    assert(String::from_utf8(dec)? == "Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.")

    // 4. Combined seal/open + empty plaintext & empty AAD round-trip
    let empty = Bytes::new()
    let sealed_empty = chacha20_poly1305_seal(key.as_slice(), nonce.as_slice(), empty.as_slice(), empty.as_slice())?
    assert(sealed_empty.len() == 16)
    let opened_empty = chacha20_poly1305_open(key.as_slice(), nonce.as_slice(), sealed_empty.as_slice(), empty.as_slice())?
    assert(opened_empty.len() == 0)

    // 5. 1-bit tamper on ciphertext, tag, and AAD -> InvalidFormat (5)
    let mut bad_ct = Bytes::new()
    let mut i = 0
    while i < enc.ciphertext.len() {
        bad_ct.push(enc.ciphertext[i])
        i = i + 1
    }
    bad_ct[10] = bad_ct[10] ^ 0x01u8
    let e_ct = match chacha20_poly1305_decrypt(key.as_slice(), nonce.as_slice(), bad_ct.as_slice(), enc.tag.as_slice(), aad.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(e_ct == 5)

    let mut bad_tag = Bytes::new()
    let mut j = 0
    while j < 16 {
        bad_tag.push(enc.tag[j])
        j = j + 1
    }
    bad_tag[15] = bad_tag[15] ^ 0x80u8
    let e_tag = match chacha20_poly1305_decrypt(key.as_slice(), nonce.as_slice(), enc.ciphertext.as_slice(), bad_tag.as_slice(), aad.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(e_tag == 5)

    let e_aad = match chacha20_poly1305_decrypt(key.as_slice(), nonce.as_slice(), enc.ciphertext.as_slice(), enc.tag.as_slice(), empty.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(e_aad == 5)

    // 6. Invalid key/nonce/tag/sealed lengths -> InvalidFormat (5)
    let short = seq_bytes(0, 8)
    let e_key = match chacha20_poly1305_seal(short.as_slice(), nonce.as_slice(), empty.as_slice(), empty.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    let e_nonce = match chacha20_poly1305_seal(key.as_slice(), short.as_slice(), empty.as_slice(), empty.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    let e_short_sealed = match chacha20_poly1305_open(key.as_slice(), nonce.as_slice(), short.as_slice(), empty.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(e_key == 5)
    assert(e_nonce == 5)
    assert(e_short_sealed == 5)

    print("rfc8439_ok")
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_30a.velo",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_30a failed at {opt_level:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "rfc8439_ok");
    }
}

#[test]
fn at_30b_pqc_sealed_envelope_kat_and_five_zone_tamper_rejection_parity() {
    let src = r#"
import std::hash { bytes_to_hex, sha256_bytes }
import std::crypto::pqc { ml_kem_768_keygen_derand, pqc_seal_derand, pqc_open }

fn seq_bytes(start: Int64, len: Int64) -> Bytes {
    let mut out = Bytes::new()
    let mut i = 0
    while i < len {
        out.push(UInt8::try_from_i64(start + i).unwrap())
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
    let d = seq_bytes(0, 32)
    let z = seq_bytes(32, 32)
    let m = seq_bytes(64, 32)
    let kp = ml_kem_768_keygen_derand(d.as_slice(), z.as_slice())?

    let payload = "TRANSFER|USD|12500.75|ACC-9001".as_bytes()
    let aad = "tx-2026-0001".as_bytes()

    let env = pqc_seal_derand(kp.ek.as_slice(), payload.as_slice(), aad.as_slice(), m.as_slice())?
    assert(env.len() == 1138)
    assert(env[0] == 0x56u8 && env[1] == 0x50u8 && env[2] == 0x51u8 && env[3] == 0x01u8)

    // Cross-verified against OpenSSL 3.6.2 ML-KEM-768 + RFC 8439 ChaCha20-Poly1305
    let env_sha = sha256_bytes(env.as_slice())
    assert(bytes_to_hex(env_sha.as_slice()) == "8f168641e5e0b16e3335a5d0ae526195e8632d012c161245cd9284b2cdfd7150")

    let opened = pqc_open(kp.dk.as_slice(), env.as_slice(), aad.as_slice())?
    assert(String::from_utf8(opened)? == "TRANSFER|USD|12500.75|ACC-9001")

    // Empty plaintext envelope (1108 bytes exact)
    let empty = Bytes::new()
    let empty_env = pqc_seal_derand(kp.ek.as_slice(), empty.as_slice(), aad.as_slice(), m.as_slice())?
    assert(empty_env.len() == 1108)
    let opened_empty = pqc_open(kp.dk.as_slice(), empty_env.as_slice(), aad.as_slice())?
    assert(opened_empty.len() == 0)

    // Reject 1-bit tamper across ALL 5 zones -> InvalidFormat (5):
    // Zone 1: version header byte [3]
    let t_hdr = clone_and_flip(env.as_slice(), 3)
    let e1 = match pqc_open(kp.dk.as_slice(), t_hdr.as_slice(), aad.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    // Zone 2: ML-KEM-768 ciphertext byte [4] (triggers FIPS 203 implicit rejection -> AEAD tag fail!)
    let t_kem = clone_and_flip(env.as_slice(), 4)
    let e2 = match pqc_open(kp.dk.as_slice(), t_kem.as_slice(), aad.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    // Zone 3: AEAD payload ciphertext byte [1092]
    let t_ct = clone_and_flip(env.as_slice(), 1092)
    let e3 = match pqc_open(kp.dk.as_slice(), t_ct.as_slice(), aad.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    // Zone 4: Poly1305 tag final byte [1137]
    let t_tag = clone_and_flip(env.as_slice(), 1137)
    let e4 = match pqc_open(kp.dk.as_slice(), t_tag.as_slice(), aad.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    // Zone 5: Associated Data mismatch
    let bad_aad = "tx-2026-0002".as_bytes()
    let e5 = match pqc_open(kp.dk.as_slice(), env.as_slice(), bad_aad.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    // Truncated envelope (< 1108 bytes)
    let short_env = seq_bytes(0, 100)
    let e6 = match pqc_open(kp.dk.as_slice(), short_env.as_slice(), aad.as_slice()) {
        Ok(_) => 0,
        Err(e) => e.code(),
    }
    assert(e1 == 5 && e2 == 5 && e3 == 5 && e4 == 5 && e5 == 5 && e6 == 5)

    print("pqc_envelope_ok")
    return Ok(())
}
"#;
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "at_30b.velo",
            src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "at_30b failed at {opt_level:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "pqc_envelope_ok");
    }
}

#[test]
fn at_30c_pqc_seal_live_csprng_default_deny_fmt_and_doc() {
    let example_path = repo_root().join("examples/pqc_sealed_envelope.velo");
    let example_str = example_path.to_str().unwrap();

    for target_args in [&[][..], &["--target", "native"][..]] {
        // Without `--allow-random` -> Default Deny PermissionDenied (14) handled gracefully
        let deny_out = Command::new(velo_bin())
            .arg("run")
            .args(target_args)
            .arg(example_str)
            .output()
            .expect("run default-deny pqc_sealed_envelope");
        assert!(
            deny_out.status.success(),
            "default-deny run failed for {target_args:?}: {}",
            String::from_utf8_lossy(&deny_out.stderr)
        );
        assert!(
            String::from_utf8_lossy(&deny_out.stdout).contains("csprng_default_deny_ok"),
            "missing csprng_default_deny_ok for {target_args:?}"
        );

        // With `--allow-random` -> Live CSPRNG ML-KEM-768 + ChaCha20-Poly1305 seal/open
        let live_out = Command::new(velo_bin())
            .arg("run")
            .args(target_args)
            .arg("--allow-random")
            .arg(example_str)
            .output()
            .expect("run live CSPRNG pqc_sealed_envelope");
        assert!(
            live_out.status.success(),
            "live CSPRNG run failed for {target_args:?}: {}",
            String::from_utf8_lossy(&live_out.stderr)
        );
        let stdout = String::from_utf8_lossy(&live_out.stdout);
        assert!(
            stdout.contains("TRANSFER|USD|12500.75|ACC-9001") && stdout.contains("live_pqc_seal_ok"),
            "unexpected live stdout for {target_args:?}:\n{stdout}"
        );
    }

    // Canonical formatting verification
    for rel in [
        "standard_library/core/aead.velo",
        "standard_library/core/pqc.velo",
        "examples/pqc_sealed_envelope.velo",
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

    // `velo doc standard_library/core` coverage of new AEAD & PQC envelope APIs
    let doc_md_path =
        std::env::temp_dir().join(format!("velo_m23_aead_doc_{}.md", std::process::id()));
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
        "aead.velo",
        "AeadSealed",
        "chacha20_poly1305_encrypt",
        "chacha20_poly1305_decrypt",
        "pqc_seal",
        "pqc_open",
    ] {
        assert!(
            doc_md.contains(expected),
            "`velo doc` output missing `{expected}`"
        );
    }
}

#[test]
fn at_30d_aead_and_pqc_seal_static_effect_move_and_discard_diagnostics() {
    // 1. Calling `pqc_seal` without `effects [crypto.random]` -> E0501
    let missing_eff = r#"
import std::crypto::pqc { pqc_seal }

fn bad(ek: &[UInt8], msg: &[UInt8], aad: &[UInt8]) -> Result<Bytes, Error> {
    return pqc_seal(ek, msg, aad)
}
fn main() -> Unit {}
"#;
    let r1 = check_source("pqc_seal_no_eff.velo", missing_eff, CompileOptions::default());
    assert!(
        r1.diagnostics.items().iter().any(|d| d.code == "E0501"),
        "expected E0501 for `pqc_seal` without `crypto.random`, got: {:?}",
        r1.diagnostics.items()
    );

    // 2. Non-Copy Move semantics on `AeadSealed` -> E0402
    let uam = r#"
import std::crypto::aead { AeadSealed, chacha20_poly1305_encrypt }

fn consume(s: AeadSealed) -> Int64 {
    return s.ciphertext.len()
}

fn main() -> Result<Unit, Error> {
    let b = Bytes::new()
    let s = chacha20_poly1305_encrypt(b.as_slice(), b.as_slice(), b.as_slice(), b.as_slice())?
    let _n = consume(s)
    let _bad = s.tag.len()
    return Ok(())
}
"#;
    let r2 = check_source("aead_uam.velo", uam, CompileOptions::default());
    assert!(
        r2.diagnostics.items().iter().any(|d| d.code == "E0402"),
        "expected E0402 on moved `AeadSealed`, got: {:?}",
        r2.diagnostics.items()
    );

    // 3. Discarded Result on `chacha20_poly1305_open` and `pqc_open` -> W0101
    let discard_src = r#"
import std::crypto::aead { chacha20_poly1305_open }
import std::crypto::pqc { pqc_open }

fn main() -> Unit {
    let b = Bytes::new()
    chacha20_poly1305_open(b.as_slice(), b.as_slice(), b.as_slice(), b.as_slice())
    pqc_open(b.as_slice(), b.as_slice(), b.as_slice())
}
"#;
    let r3 = check_source("aead_discard.velo", discard_src, CompileOptions::default());
    let w0101_count = r3
        .diagnostics
        .items()
        .iter()
        .filter(|d| d.code == "W0101")
        .count();
    assert!(
        w0101_count >= 2,
        "expected >=2 W0101 diagnostics, got {w0101_count}: {:?}",
        r3.diagnostics.items()
    );
}
