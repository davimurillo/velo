# Changelog — VELO Universal Programming Language

> 🌐 **Language / Idioma:** **English** | [Español (`CHANGELOG.es.md`)](CHANGELOG.es.md)

---

## `v0.2.0-dev` (In Progress on `feature/VELO-02`)

### M9 — Multi-File Modules, `standard_library/core`, and `velo.lock` (`VELO-SPEC-012`)
- Added `import` declarations: selective (`import std::math { abs_dec }`), qualified (`import billing::tax`), and aliased (`import std::finance as fin`).
- Implemented multi-file `ModuleLoader` and collision-free AST linker preserving original `FileId`/`Span` locations across files.
- Added static module diagnostics: missing module (`E0204`), cycle detection (`E0205`), and strict `pub` visibility enforcement (`E0206`), plus cross-module *Default Deny* effect checking (`E0501`).
- Added pure-VELO `standard_library/core` modules: `std::math` and `std::finance`.
- Added local `path` dependencies in `velo.toml`, deterministic `velo.lock` generation and SHA-256 verification (`velo lock [--check]`), and multi-file support in `velo check/build/run/test`.
- Verified with `AT-16a..c`, `examples/stdlib_finance.velo`, and WASM/LLVM bit-for-bit parity (77/77 workspace tests passing).

### M8 — Algebraic Enums (ADTs), First-Class `Option<T>`, and Exhaustive `match` (`VELO-SPEC-011`)
- Added algebraic `enum` declarations with unit and multi-field payloads, `impl Enum`, and mutual struct/enum infinite-recursion checks (`E0311`).
- Added first-class `Option<T>` (`Some`, `None`, `.is_some()`, `.is_none()`, `.unwrap()` with additive `AbiStatus::UnwrapNone = 10`, `.unwrap_or()`).
- Added `match` expressions over `enum`, `Option<T>`, `Result<T, E>`, `Bool`, `Int*`, and `String` with mandatory exhaustiveness checking (`E0310`) and unreachable arm warnings (`W0102`).
- Added exact UTF-8 byte equality (`==` / `!=`) on `String` (borrowing operands without moving) in both WASM (`str_eq`) and LLVM (`velo_abi_v0_2_str_eq`).
- Updated `find_native_runtime_lib` to always pick the newest `libvelo_rt_ffi.a`.
- Verified with `AT-15a..d` and `examples/enums_and_match.velo`.

### M7 — Nominal `struct`, `impl`, Tuples, Dual License, and `VELO_ABI_V0_2` (`VELO-ADR-006`, `VELO-SPEC-010`)
- Unified repository and workspace licensing under dual **`MIT OR Apache-2.0`** (`VELO-ADR-006`).
- Evolved ABI additively to **`VELO_ABI_V0_2` (`0x0000_0200`)** preserving `AbiStatus 0..=8` and adding `IndexOutOfBounds = 9`.
- Implemented nominal `struct`s, struct literals with shorthand and strict left-to-right field evaluation, nested field access/mutation, multiline `.method()` chaining, `impl` blocks (`Self`, associated functions, `self`, `&self`, `&mut self`), and typed tuples (`.0`, chained `.0.1`).
- Implemented flat inline value semantics and `&mut` in-place mutation across both WASM/WASI (`mem_copy`/`mem_clone`) and LLVM Native (`%VeloStruct_*` + generic `{ i32, i32, T }` `Result`), plus structural Copy/Move ownership checking and `E0309`/`E0311`/`E0312`.
- Verified with `AT-14a..d` and `examples/structs_and_impl.velo`.

---

## `v0.1.0` (Verified Baseline on `main`)

- **WebAssembly Browser Interop:** Exported top-level `pub fn` functions in `.wasm` binaries and added the interactive browser calculator [`examples/web/`](examples/web/index.html) (`invoice.velo` → 5.7 KB `invoice.wasm`, working both over HTTP and directly via `file://`).
- **M6 (`VELO-SPEC-009`):** `velo new`, `velo init`, native `velo test` runner, canonical idempotent `velo fmt [--check]`, and VPM `velo.toml` + FIPS 180-4 SHA-256.
- **M5 (`VELO-SPEC-008`):** Transitive *Default Deny* effect analyzer (`E0501`, `E0502`), profiles (`easy`, `pro`, `systems`), and official LLVM IR native backend (`--target native`, `--emit-llvm`) with bit-for-bit WASM parity.
- **M4 (`VELO-SPEC-008`):** CFG Ownership & Borrowing Checker with NLL (`E0402–E0404`) and real CFG `?` early-return propagation.
- **M0–M3 (`VELO-ADR-001..005`, `VELO-SPEC-001..007`):** Zero-dependency Rust bootstrap compiler, `#![no_std]` 128-bit base-10 decimal financial engine, `VELO IR` + mandatory verifier, exact constant folding, zero-dependency WASM/WASI backend, and cross-language benchmarks.
