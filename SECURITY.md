<p align="center">
  <img src="docs/assets/velo-logo.jpg" alt="VELO Programming Language Logo" width="180" />
</p>

# Security Policy — VELO (*Versatile Engineering Language & Operations*)

> 🌐 **Language / Idioma:** **English** | [Español (`SECURITY.es.md`)](SECURITY.es.md)

VELO follows a **Default-Deny, zero-hidden-magic** security philosophy. In accordance with VELO's transparency principles, this document explicitly states **what VELO currently verifies**, **what is outside its guarantees**, and how to report vulnerabilities responsibly.

---

## 1. Reporting a Vulnerability

Please report security vulnerabilities **privately** using GitHub Security Advisories (do **not** open public issues for exploitable bugs). Include:

- Affected component (`velo` CLI, compiler pass, `velo-rt-*` runtime crate, or `standard_library/core` module) and `velo --version` output.
- Host OS, CPU architecture, and target backend (`wasm32-wasi` or `native`).
- Minimal reproducible `.velo` source file or command demonstrating the issue.

---

## 2. Scope of Security Issues

The following are treated as security bugs:

- **Memory safety violations in safe VELO code** (outside `unsafe { ... }` / `extern "C"`): use-after-free, double-free, dangling references/slices escaping CFG/NLL checks, or out-of-bounds memory access bypassing runtime bounds traps (`AbiStatus::IndexOutOfBounds`).
- **Default-Deny effect or sandbox escapes:** calling `fs.*`, `env.*`, `process.exit`, `crypto.random`, `sys.unsafe`, or `ffi.unsafe` without declared effects (`E0501`/`E0502`), or bypassing `--allow-fs` path canonicalization / anti-traversal checks (`PermissionDenied = 14`).
- **Silent financial precision loss:** any path where `Decimal` / `Money<C>` silently converts through `Float64`, allows mixed currencies without explicit conversion, or wraps instead of trapping on overflow.
- **Cryptographic correctness bugs:** deviations from NIST FIPS 180-4, FIPS 202, FIPS 203 (`ML-KEM-768`), FIPS 204 (`ML-DSA-65`), or RFC 8439 (`ChaCha20-Poly1305`), malformed key/hint acceptance, or plaintext leakage on authentication failure.

---

## 3. Verified Guarantees (`v0.8.0`)

- **Compiler & core runtime integrity:** Zero third-party Rust crates across all 25 workspace crates; `#![forbid(unsafe_code)]` enforced across compiler crates and `#![no_std]` core runtime crates (`velo-rt-abi`, `velo-rt-core`, `velo-rt-decimal`, `velo-rt-memory`, `velo-rt-task`, `velo-rt-io`).
- **Safe subset memory safety:** Static CFG/NLL ownership and borrowing verification (`E0401`–`E0404`), mandatory bounds checks on `Vec`, `&[T]`, and `&mut [T]`, deterministic `Arena` lifetime provenance, and explicit opt-in `unsafe { ... }` restricted strictly to `--profile systems` + `effects [sys.unsafe]` (`E0501`–`E0503`).
- **Dual-layer Default Deny:** Static transitive effect verification at compile time PLUS explicit capability grants at execution time (`--allow-fs`, `--allow-env`, `--allow-random`, `--allow-clock`) enforced identically on WebAssembly/WASI and LLVM Native.
- **Pure-VELO Post-Quantum Cryptography:** `std::sha3` (FIPS 202), `std::crypto::aead` (RFC 8439), `std::crypto::pqc` (`ML-KEM-768` FIPS 203 + `VPQ\x01` sealed envelopes), and `std::crypto::pqc_dsa` (`ML-DSA-65` FIPS 204) use division-free branchless field arithmetic, `ct_eq` / `ct_select_*`, volatile `zeroize`, Move-only secret types, and are cross-verified with **live OpenSSL 3.6.2 wire-interoperability** in CI.

---

## 4. Explicit Limitations & Non-Guarantees (Read Before Production)

1. **No independent third-party cryptographic / FIPS 140-3 audit yet:**
   - Although VELO's pure-VELO PQC and AEAD modules pass NIST/RFC Known-Answer Tests, live OpenSSL 3.6.2 interop, and constant-time coding discipline (`ct_eq`, `ct_select_*`, volatile `zeroize`), **no independent external security audit or FIPS 140-3 hardware side-channel certification** has been performed yet.
   - For regulated banking, defense, or government deployments requiring certified cryptography, link an audited FIPS 140-3 native library via VELO's `extern "C"` FFI boundary (`--profile systems`, `effects [ffi.unsafe]`).
2. **`unsafe { ... }` and `extern "C"` FFI are trusted boundaries:**
   - Code inside `unsafe { ... }` or linked via `--link` native C/object files executes with host process privileges and is outside VELO's safe memory-safety guarantees.
3. **Deterministic hashing in `HashMap<K, V>` and `HashSet<T>`:**
   - VELO's built-in `HashMap` / `HashSet` intentionally uses deterministic 64-bit FNV-1a hashing to guarantee bit-for-bit reproducibility across WebAssembly and LLVM Native. Do **not** expose raw unkeyed `HashMap` tables to adversarial untrusted-key HashDoS workloads without input limits or a keyed hash map.
4. **Toolchain binaries & untrusted projects:**
   - `velo build` / `velo run` / `velo test` execute user code; use `velo check` or `velo lsp` (static analysis only, never executes user code) when inspecting untrusted repositories.
