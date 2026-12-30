//! Acceptance Tests for M25 (`VELO-SPEC-028`, `VELO v0.5.0` Release & Live OpenSSL Interop):
//! - `AT-32a`: Bit-for-bit WASM vs LLVM Native parity (`O0`/`O1`) of `examples/pqc_financial_vault.velo`
//!   in both Default-Deny mode and with full `--allow-fs` + `--allow-random` persistence (verifying
//!   ciphertext confidentiality on disk: starts with `VPQ\x01`, zero plaintext leakage).
//! - `AT-32b`: Live cryptographic wire-interoperability between compiled VELO and system `openssl`
//!   3.6.2 (`openssl pkeyutl -decap` recovering exact 32-byte `ML-KEM-768` shared secret from a
//!   VELO-generated ciphertext, and `openssl pkeyutl -verify` verifying a VELO-generated `ML-DSA-65`
//!   signature with domain context `"velo-interop-v1"`), plus `velo --version` / `velo doctor`
//!   reporting `velo 0.5.0` and `ABI v0.4.0 (0x00000400)`.
//! - `AT-32c`: `velo fmt --check` on `examples/pqc_financial_vault.velo` and
//!   `benchmarks/pqc_suite/bench.velo`, plus `velo doc standard_library/core` covering all 13
//!   standard library modules.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use velo_acceptance_tests::{
    assert_wasm_and_native_parity, assert_wasm_and_native_parity_with_caps,
};
use velo_driver::{CompileOptions, RunCapabilities};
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
fn at_32a_pqc_financial_vault_parity_and_encrypted_disk_persistence() {
    let vault_src = fs::read_to_string(repo_root().join("examples/pqc_financial_vault.velo"))
        .expect("read pqc_financial_vault.velo");

    // 1. Default-Deny deterministic parity across WASM & LLVM Native (O0 & O1)
    for opt_level in [OptLevel::O0, OptLevel::O1] {
        let out = assert_wasm_and_native_parity(
            "pqc_financial_vault.velo",
            &vault_src,
            CompileOptions {
                opt_level,
                ..CompileOptions::default()
            },
        );
        assert!(out.status.success(), "vault default-deny failed at {opt_level:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout).trim(),
            "21621.01\nSETTLE|USD|21621.01|INST=7207.00\nvault_deterministic_pqc_ok"
        );
    }

    // 2. Real encrypted disk persistence under `--allow-fs` + `--allow-random` across WASM & Native
    let sandbox = std::env::temp_dir().join(format!("velo_m25_vault_{}", std::process::id()));
    let _ = fs::remove_dir_all(&sandbox);
    fs::create_dir_all(&sandbox).expect("create sandbox");

    for (tag, target_args) in [("wasm", &[][..]), ("native", &["--target", "native"][..])] {
        let vault_file = sandbox.join(format!("settlement_{tag}.vpq"));
        let run_out = Command::new(velo_bin())
            .arg("run")
            .args(target_args)
            .args([
                "--allow-fs",
                sandbox.to_str().unwrap(),
                "--env",
                "VELO_VAULT=1",
                "--allow-random",
                repo_root()
                    .join("examples/pqc_financial_vault.velo")
                    .to_str()
                    .unwrap(),
                "--",
                vault_file.to_str().unwrap(),
            ])
            .output()
            .expect("run vault live");
        assert!(
            run_out.status.success(),
            "vault live run ({tag}) failed:\nstderr: {}",
            String::from_utf8_lossy(&run_out.stderr)
        );
        let stdout = String::from_utf8_lossy(&run_out.stdout);
        assert_eq!(
            stdout.trim(),
            "21621.01\nSETTLE|USD|21621.01|INST=7207.00\nvault_live_pqc_ok"
        );

        let raw = fs::read(&vault_file).expect("read persisted encrypted vault file");
        assert!(raw.len() > 4400, "unexpected sealed vault size: {}", raw.len());
        assert_eq!(&raw[0..4], b"VPQ\x01", "missing VPQ\\x01 header");
        assert!(
            !raw.windows(10).any(|w| w == b"SETTLE|USD"),
            "plaintext leaked inside encrypted vault file!"
        );
    }

    let _ = fs::remove_dir_all(&sandbox);
}

#[test]
fn at_32b_live_openssl_3_6_wire_interop_and_v0_5_0_cli_metadata() {
    // Verify CLI `--version` and `doctor` report `velo 0.5.0` with `ABI v0.4.0 (0x00000400)`
    let ver = Command::new(velo_bin())
        .arg("--version")
        .output()
        .expect("run velo --version");
    assert!(ver.status.success());
    let ver_s = String::from_utf8_lossy(&ver.stdout);
    assert!(
        ver_s.contains(&format!("velo {}", env!("CARGO_PKG_VERSION"))) && ver_s.contains("ABI v0.4.0") && ver_s.contains("0x00000400"),
        "unexpected --version output: {ver_s}"
    );

    let doc_out = Command::new(velo_bin())
        .arg("doctor")
        .output()
        .expect("run velo doctor");
    assert!(doc_out.status.success());
    let doc_s = String::from_utf8_lossy(&doc_out.stdout);
    assert!(
        doc_s.contains(&format!("velo {}", env!("CARGO_PKG_VERSION"))) && doc_s.contains("v0.4.0 (0x00000400)"),
        "unexpected doctor output: {doc_s}"
    );

    // Check if host `openssl` supports ML-KEM-768 and ML-DSA-65 (OpenSSL >= 3.5; local is 3.6.2)
    let ossl_check = Command::new("openssl")
        .args(["list", "-key-managers"])
        .output();
    let has_pqc_openssl = ossl_check
        .as_ref()
        .map(|o| {
            let s = String::from_utf8_lossy(&o.stdout);
            s.contains("ML-KEM-768") && s.contains("ML-DSA-65")
        })
        .unwrap_or(false);
    assert!(
        has_pqc_openssl,
        "expected OpenSSL with ML-KEM-768 and ML-DSA-65 for live interop verification"
    );

    let sandbox = std::env::temp_dir().join(format!("velo_m25_ossl_{}", std::process::id()));
    let _ = fs::remove_dir_all(&sandbox);
    fs::create_dir_all(&sandbox).expect("create sandbox");

    // 1. Generate OpenSSL ML-KEM-768 keypair from known seed (00..3f) and ML-DSA-65 from (00..1f)
    let kem_seed_hex: String = (0u8..64u8).map(|b| format!("{b:02x}")).collect();
    let dsa_seed_hex: String = (0u8..32u8).map(|b| format!("{b:02x}")).collect();

    let kem_sk_pem = sandbox.join("kem_sk.pem");
    let dsa_sk_pem = sandbox.join("dsa_sk.pem");
    let dsa_pk_pem = sandbox.join("dsa_pk.pem");

    assert!(
        Command::new("openssl")
            .args([
                "genpkey",
                "-algorithm",
                "ML-KEM-768",
                "-pkeyopt",
                &format!("hexseed:{kem_seed_hex}"),
                "-out",
                kem_sk_pem.to_str().unwrap(),
            ])
            .status()
            .expect("openssl genpkey ML-KEM-768")
            .success()
    );
    assert!(
        Command::new("openssl")
            .args([
                "genpkey",
                "-algorithm",
                "ML-DSA-65",
                "-pkeyopt",
                &format!("hexseed:{dsa_seed_hex}"),
                "-out",
                dsa_sk_pem.to_str().unwrap(),
            ])
            .status()
            .expect("openssl genpkey ML-DSA-65")
            .success()
    );
    assert!(
        Command::new("openssl")
            .args([
                "pkey",
                "-in",
                dsa_sk_pem.to_str().unwrap(),
                "-pubout",
                "-out",
                dsa_pk_pem.to_str().unwrap(),
            ])
            .status()
            .expect("openssl pubout ML-DSA-65")
            .success()
    );

    // 2. Run a pure-VELO program (in BOTH WASM and LLVM Native!) that:
    //    - Encapsulates a LIVE random ML-KEM-768 ciphertext to the OpenSSL public key -> writes ct & ss
    //    - Signs a message with LIVE random hedged ML-DSA-65 -> writes msg & sig
    let interop_src = r#"
import std::fs { write_bytes }
import std::env { args }
import std::crypto::pqc { ml_kem_768_keygen_derand, ml_kem_768_encaps }
import std::crypto::pqc_dsa { ml_dsa_65_keygen_derand, ml_dsa_65_sign }

fn seq_bytes(start: Int64, len: Int64) -> Bytes {
    let mut out = Bytes::new()
    let mut i = 0
    while i < len {
        out.push(UInt8::try_from_i64(start + i).unwrap())
        i = i + 1
    }
    return out
}

fn main() -> Result<Unit, Error> effects [io.stdout, fs.write, env.read, crypto.random] {
    let argv = args()?
    let d = seq_bytes(0, 32)
    let z = seq_bytes(32, 32)
    let kem_kp = ml_kem_768_keygen_derand(d.as_slice(), z.as_slice())?
    let enc = ml_kem_768_encaps(kem_kp.ek.as_slice())?
    write_bytes(argv[0], enc.ciphertext.as_slice())?
    write_bytes(argv[1], enc.shared_secret.as_slice())?

    let dsa_kp = ml_dsa_65_keygen_derand(d.as_slice())?
    let msg = "VELO-v0.5-LIVE-OPENSSL-3.6-INTEROP".as_bytes()
    let ctx = "velo-interop-v1".as_bytes()
    let sig = ml_dsa_65_sign(dsa_kp.sk.as_slice(), msg.as_slice(), ctx.as_slice())?
    write_bytes(argv[2], msg.as_slice())?
    write_bytes(argv[3], sig.as_slice())?
    print("velo_interop_emitted")
    return Ok(())
}
"#;
    let interop_velo = sandbox.join("interop_emit.velo");
    fs::write(&interop_velo, interop_src).expect("write interop_emit.velo");

    for (tag, target_args) in [("wasm", &[][..]), ("native", &["--target", "native"][..])] {
        let ct_path = sandbox.join(format!("velo_ct_{tag}.bin"));
        let ss_path = sandbox.join(format!("velo_ss_{tag}.bin"));
        let msg_path = sandbox.join(format!("velo_msg_{tag}.bin"));
        let sig_path = sandbox.join(format!("velo_sig_{tag}.bin"));
        let ossl_ss_path = sandbox.join(format!("ossl_ss_{tag}.bin"));

        let run_out = Command::new(velo_bin())
            .arg("run")
            .args(target_args)
            .args([
                "--allow-fs",
                sandbox.to_str().unwrap(),
                "--env",
                "VELO_INTEROP=1",
                "--allow-random",
                interop_velo.to_str().unwrap(),
                "--",
                ct_path.to_str().unwrap(),
                ss_path.to_str().unwrap(),
                msg_path.to_str().unwrap(),
                sig_path.to_str().unwrap(),
            ])
            .output()
            .expect("run velo interop emitter");
        assert!(
            run_out.status.success(),
            "velo interop emitter ({tag}) failed: {}",
            String::from_utf8_lossy(&run_out.stderr)
        );

        // OpenSSL decapsulates VELO's LIVE randomized ML-KEM-768 ciphertext!
        let decap_out = Command::new("openssl")
            .args([
                "pkeyutl",
                "-decap",
                "-inkey",
                kem_sk_pem.to_str().unwrap(),
                "-in",
                ct_path.to_str().unwrap(),
                "-out",
                ossl_ss_path.to_str().unwrap(),
            ])
            .output()
            .expect("openssl pkeyutl -decap");
        assert!(
            decap_out.status.success(),
            "OpenSSL decap failed ({tag}): {}",
            String::from_utf8_lossy(&decap_out.stderr)
        );
        let velo_ss = fs::read(&ss_path).expect("read velo ss");
        let ossl_ss = fs::read(&ossl_ss_path).expect("read openssl ss");
        assert_eq!(velo_ss.len(), 32);
        assert_eq!(
            velo_ss, ossl_ss,
            "OpenSSL ML-KEM-768 decapsulation mismatch against VELO ({tag})!"
        );

        // OpenSSL verifies VELO's LIVE hedged ML-DSA-65 signature!
        let verify_out = Command::new("openssl")
            .args([
                "pkeyutl",
                "-verify",
                "-pubin",
                "-inkey",
                dsa_pk_pem.to_str().unwrap(),
                "-rawin",
                "-in",
                msg_path.to_str().unwrap(),
                "-sigfile",
                sig_path.to_str().unwrap(),
                "-pkeyopt",
                "context-string:velo-interop-v1",
            ])
            .output()
            .expect("openssl pkeyutl -verify");
        assert!(
            verify_out.status.success(),
            "OpenSSL ML-DSA-65 verify failed ({tag}):\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&verify_out.stdout),
            String::from_utf8_lossy(&verify_out.stderr)
        );
    }

    // Also verify deterministic parity with `--allow-fs` caps on vault in-place
    let det_vault_path = sandbox.join("det_vault.vpq");
    let vault_src = fs::read_to_string(repo_root().join("examples/pqc_financial_vault.velo"))
        .expect("read vault");
    let caps = RunCapabilities {
        allow_fs: vec![sandbox.clone()],
        env_vars: vec![("VELO_VAULT".to_string(), "1".to_string())],
        program_args: vec![det_vault_path.to_string_lossy().to_string()],
        ..RunCapabilities::default()
    };
    let det_out = assert_wasm_and_native_parity_with_caps(
        "det_vault.velo",
        &vault_src,
        CompileOptions::default(),
        &caps,
    );
    assert!(det_out.status.success());

    let _ = fs::remove_dir_all(&sandbox);
}

#[test]
fn at_32c_fmt_check_v0_5_files_and_velo_doc_all_thirteen_std_modules() {
    for rel in [
        "examples/pqc_financial_vault.velo",
        "benchmarks/pqc_suite/bench.velo",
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
        std::env::temp_dir().join(format!("velo_m25_all_std_doc_{}.md", std::process::id()));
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
    let md = fs::read_to_string(&doc_md_path).expect("read doc markdown");
    let _ = fs::remove_file(&doc_md_path);

    for expected in [
        "math.velo",
        "finance.velo",
        "text.velo",
        "hash.velo",
        "sha3.velo",
        "fs.velo",
        "io.velo",
        "env.velo",
        "process.velo",
        "crypto.velo",
        "aead.velo",
        "pqc.velo",
        "pqc_dsa.velo",
        "sha3_256",
        "chacha20_poly1305_seal",
        "ml_kem_768_decaps",
        "pqc_seal",
        "ml_dsa_65_verify",
    ] {
        assert!(md.contains(expected), "`velo doc` missing `{expected}`");
    }
}
