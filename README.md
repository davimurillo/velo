<p align="center">
  <img src="docs/assets/velo-logo.jpg" alt="VELO Programming Language Logo" width="280" />
</p>

# VELO — Versatile Engineering Language & Operations

> 🌐 **Language / Idioma:** **English** | [Español (`README.es.md`)](README.es.md)
>
> **Status:** `v0.6.0` Released (Milestones `M0–M29` `VERIFIED`) · **License:** Dual `MIT OR Apache-2.0` ([`VELO-ADR-006`](SPECIFICATIONS/ADR/ADR-006-license-and-v0-2-abi.md))

**VELO** (*Versatile Engineering Language & Operations*) is an independent, general-purpose, memory-safe, deterministic programming language with a **native 128-bit base-10 financial decimal engine** built directly into its compiler, Intermediate Representation (`VELO IR`), and modular runtime (`VELO_ABI_V0_4`).

### What VELO Stands For

- **V — Versatile:** adaptable across multiple platforms, industries, and workloads (verified today via dual **WebAssembly/WASI** and **LLVM Native** backends, progressive `easy`/`pro`/`systems` profiles, and C/TypeScript/WASM interoperability; designed to expand toward mobile, embedded, and bare-metal targets).
- **E — Engineering:** engineered for exact precision, native performance, disciplined architecture, and explicit control (128-bit base-10 `Decimal`, zero implicit conversions, CFG+NLL ownership without mandatory GC, Default-Deny effects, `VELO SYSTEMS` `unsafe`/raw pointers/`Arena`, zero third-party compiler dependencies, and formal audited specifications).
- **L — Language:** a fully independent programming language with its own syntax, formal grammar, multi-pass compiler, `VELO IR`, modular versioned runtime (`VELO_ABI_V0_4`), pure-VELO standard library (`14` `std::*` modules), integrated toolchain (`velo`, `velo lsp`, `velo test` v2, VPM), and an active self-hosting compiler track (`veloc/` Stage 1 written 100% in VELO).
- **O — Operations:** purpose-built for mission-critical operational, enterprise, financial, industrial, and distributed systems (verified foundations today: exact financial/currency accounting, `fail_fast` structured concurrency with cleanup guarantees, Default-Deny capability sandboxing, pure-VELO post-quantum cryptography interoperable with OpenSSL 3.6.2, and deterministic mockable testing; specialized networking, database, distributed, and industrial automation engines are planned on top of this core).

---

## Verified Capabilities (`v0.6.0`)

- **Native Financial Decimal Engine (`#![no_std]`, zero `Float64`):**
  - Exact base-10 literals by default (`0.1 + 0.2 == 0.3` at compile time and runtime).
  - `Decimal` (38 significant base-10 digits), fixed `Decimal<P, S>`, all 6 rounding modes (`HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`), explicit division (`div_exact`, `div_round` — bare `/` is prohibited on decimals), strict overflow detection, and semantic financial types (`Money<C>`, `Rate<From, To>`, `Percentage`, and runtime-guarded `DynamicMoney`).
- **Domain Types & Exhaustive Pattern Matching (`M7`, `M8`):**
  - Nominal `struct`s, `impl` blocks (`Self`, associated functions, `self`, `&self`, `&mut self`), typed tuples (`.0`, chained `.0.1`), and inline flat value semantics without hidden aliasing.
  - Algebraic `enum`s (unit + multi-field payload ADTs), first-class `Option<T>` (`Some`, `None`, `.is_some()`, `.is_none()`, `.unwrap()` with `AbiStatus::UnwrapNone`, `.unwrap_or()`), exhaustive `match` (`E0310` on missing cases, `W0102` on unreachable arms), and exact UTF-8 byte equality (`==` / `!=`) on `String`.
- **Multi-File Modules, Standard Library & Reproducible VPM (`M9`):**
  - Explicit `import` syntax (selective `import std::math { abs_dec }`, qualified `import billing::tax`, and aliased `import std::finance as fin`).
  - Static missing-module (`E0204`), cycle detection (`E0205`), and strict `pub` privacy enforcement (`E0206`).
  - Pure-VELO `standard_library/core` (`14` modules): [`std::math`](standard_library/core/math.velo), [`std::finance`](standard_library/core/finance.velo), [`std::text`](standard_library/core/text.velo), [`std::hash`](standard_library/core/hash.velo) (FIPS 180-4 SHA-256), [`std::sha3`](standard_library/core/sha3.velo) (FIPS 202 SHA-3 & SHAKE), [`std::testing`](standard_library/core/testing.velo) (property-based testing with deterministic SplitMix64 `Rng` & automatic shrinking), [`std::fs`](standard_library/core/fs.velo), [`std::io`](standard_library/core/io.velo), [`std::env`](standard_library/core/env.velo), [`std::process`](standard_library/core/process.velo), [`std::crypto`](standard_library/core/crypto.velo), [`std::crypto::aead`](standard_library/core/aead.velo) (RFC 8439 ChaCha20-Poly1305), [`std::crypto::pqc`](standard_library/core/pqc.velo) (FIPS 203 `ML-KEM-768` + `VPQ\x01` sealed envelopes), and [`std::crypto::pqc_dsa`](standard_library/core/pqc_dsa.velo) (FIPS 204 `ML-DSA-65` signatures).
  - `velo.toml` manifest with SemVer + local `path` dependencies and deterministic `velo.lock` verified via FIPS 180-4 SHA-256 (`velo lock [--check]`).
- **Safe Collections, `for` Loops, Dynamic `String` & Memory Core (`M10`):**
  - Dynamic `Vec<T>` (`[a, b, c]`, `Vec::<T>::new()`, `.push()`, `.pop()`, `.get()`, `.len()`, `.is_empty()`) with mandatory bounds-checked `v[i]` / `v[i] = x` trapping deterministically with `AbiStatus::IndexOutOfBounds (9)`, plus Move ownership (`E0402`), mutability checks (`E0401`), and iterator-invalidation prevention (`E0403`).
  - `for i in start..end` (half-open range with `break`/`continue`) and `for item in col` collection iteration.
  - Dynamic `String` (`+` concatenation without moving operands, `.len()`, `.is_empty()`, `.contains()`), exact `Percentage`, runtime-checked `DynamicMoney` (`AbiStatus::CurrencyMismatch (6)`), and `#![no_std]` zero-`unsafe` `velo-rt-memory` (`BumpArena` + geometric growth).
- **Memory Safety & Default-Deny Effects:**
  - Immutable by default (`let` vs `let mut`), zero implicit numeric conversions (`E0302`), strict left-to-right evaluation order, mandatory `Result<T, E>` handling (`W0101` + `?` early-return propagation + explicit `discard(...)`).
  - CFG-based **Ownership & Borrowing Checker with NLL** (`E0402–E0404`) covering primitives, structs, enums, vectors, fields, and methods.
  - Transitive **Default-Deny Effect Analyzer** (`E0501–E0502`) across functions, methods, and modules, with profiles (`easy`, `pro`, `systems`).
- **Monomorphized Generics, Traits & Trait Bounds (`M12`, `VELO-ADR-007`, `VELO-SPEC-015`):**
  - Zero-overhead compile-time monomorphization for generic `struct`, `enum`, `fn`, and `impl` blocks with local type-argument inference (`E0324`), explicit turbofish (`::<T>`), and bounded instantiation depth (`E0325`).
  - Nominal `trait` declarations, `impl Trait for Type` (including built-in core types like `Decimal` and conditional generic impls `impl<T: Valued> Valued for Boxed<T>`), explicit `*expr` dereferencing for `Copy` references, and static contract checks (`E0320`–`E0323`).
  - Preserves structural Copy/Move ownership (`E0402`), exhaustive `match` (`E0310`), and Default-Deny effects (`E0501`) across every specialized instantiation.
- **First-Class Functions, Capturing Closures, Combinators & Safe Slices (`M13`, `VELO-SPEC-016`):**
  - Uniform `fn(P1, ...) -> R` function values (named functions and by-value capturing closures `|x| ...` / `|| ...`, including nested and returned closures) lowered to WASM 1.0 `funcref` tables (`call_indirect`) and LLVM `{ ptr, ptr }` (`%VeloFn`) with `VELO_ABI_V0_3`.
  - Functional collection combinators (`.filter()`, `.map()`, `.fold()`) over both `Vec<T>` and `&[T]` preserving left-to-right determinism, Move ownership (`E0402`), capture safety (`E0312` forbids capturing references/slices), and Default-Deny closure purity (`E0501`).
  - Zero-copy bounds-checked immutable slices (`&[T]`, `v[a..b]`, `s[a..b]`, `v.as_slice()`, `.get()`, `for x in s`) trapping deterministically with `AbiStatus::IndexOutOfBounds (9)` and checked by NLL borrow provenance (`E0403`/`E0404`).
- **Deterministic `HashMap<K, V>`, Text Primitives, Safe Parsing & `std::text` (`M14`, `VELO-SPEC-017`):**
  - Insertion-ordered open-addressing `HashMap<K, V>` using FNV-1a 64-bit hashing across `String`, `Int64`, `Bool`, and canonical `Decimal` keys (`1.0 == 1.00`), storing arbitrary value types `V` with static key validation (`E0313`), Move ownership (`E0401`–`E0403`), and deterministic `.keys()` / `.values()` across WASM and LLVM Native.
  - Deterministic `String` primitives (`.trim()`, `.starts_with()`, `.ends_with()`, `.to_upper()`, `.to_lower()`, `.split()`), strict explicit parsing (`Decimal::parse` / `Int64::parse -> Result<T, Error>` with `AbiStatus::InvalidFormat (5)` and `Overflow (1)`), and pure-VELO [`std::text`](standard_library/core/text.velo) (`parse_decimal`, `parse_i64`, `is_blank`, `normalize_code`, `join`, `split_csv_line`, `parse_decimal_csv`).
- **Structured Concurrency (`M15`, `VELO-SPEC-018`):**
  - Scoped `TaskGroup<T>` with default **`fail_fast`** policy (`TaskGroup::<T>::new()`) and explicit `collect_all` mode, cooperative `CancelToken` (`is_cancelled()`, `check()?` → `AbiStatus::TaskCancelled (11)`), mandatory cleanup teardown wait (`spawn_with_cleanup`), secondary sibling/cleanup error preservation (`TaskReport<T>`), explicit `Error::from_code` / `.code()`, and `#![no_std]` zero-`unsafe` `velo-rt-task`.
  - Default-Deny **`concurrency.task`** effect enforced directly and transitively (`E0501`) plus structured ownership safety (`g.run()` moves `g` → `E0402` on reuse).
- **Level-1 & Level-2 Universal Interoperability (`M11`, `M16`, `VELO-SPEC-014`, `VELO-SPEC-019`):**
  - Bidirectional `extern "C"` imports (`extern "C" { ... }`) and unmangled exports (`pub extern "C" fn ...`) supporting Level-1 scalars (`Int64`, `Float64`, `Bool`, `Unit`) and Level-2 exact 128-bit **`Decimal` (`VeloDecimal`)** + flat **`#[repr(C)]` structs** (with strict boundary validation `E0601`/`E0602` rejecting non-FFI-safe types, empty/generic `#[repr(C)]` structs, and invalid attributes).
  - Default-Deny `ffi.unsafe` effect enforced across callers (`E0501`) and restricted exclusively to `--profile systems` (`E0502`).
  - Deterministic C99/C++11 header emitter (`--emit-c-header` with `VeloDecimal` + topologically ordered `#[repr(C)]` `typedef struct` + portable `const T*` / `T* out` ABI), relocatable `.o` native object output + `--link <file.c|o|a>`, and zero-dependency WebAssembly ES Module + TypeScript declarations emitter (`--emit-web-bindings` → `.mjs` + `.d.ts` with `BigInt`-exact decimal and typed struct codecs over exported `__velo_alloc`).
- **Fixed-Width Integers, Bitwise Ops, `Bytes`/UTF-8 & Pure-VELO SHA-256 (`M17`, `VELO-ADR-008`, `VELO-SPEC-020`):**
  - Full dual-backend execution across all 8 fixed-width integer types (`Int8..Int64`, `UInt8..UInt64`) with checked overflow (`AbiStatus::Overflow (1)`), bitwise operators (`&`, `|`, `^`, `~`, `<<`, `>>` with `>>` disambiguated cleanly from nested generics like `Vec<Vec<UInt8>>`), explicit modular ops (`.wrapping_add/sub/mul`, `.rotate_left/right`), and zero-truncation explicit conversions (`from_*`, `try_from_* -> Result`, `.wrapping_to_*`).
  - Contiguous 1-byte-per-element `Bytes` (`Vec<UInt8>`), `String::as_bytes()`, O(1) `String::byte_at()`, strict RFC 3629 `String::from_utf8()` (`AbiStatus::InvalidUtf8 (17)`), and pure-VELO [`std::hash`](standard_library/core/hash.velo) (`sha256_bytes`, `sha256_hex`, `bytes_to_hex`) verified against official NIST FIPS 180-4 test vectors.
- **Controlled Heap (`Box<T>`), Safe Recursive ADTs, Mutable Slices `&mut [T]` & `HashSet<T>` (`M18`, `VELO-SPEC-021`):**
  - Owned single-pointer heap allocation `Box<T>` (`Box::new`, `.as_ref()`, `.as_mut()`, `.set()`, `.into_inner()`, `*b` on `Copy`, Move semantics `E0402`, `E0312` on `Box<&T>`) enabling safe recursive `enum` ASTs and `struct` linked lists while keeping `E0311` strict on direct inline recursion.
  - Zero-copy bounds-checked mutable slices `&mut [T]` (`v.as_mut_slice()`, `v.slice_mut(a, b)`, `ms[a..b]`, `ms[i] = val`, `ms.swap(i, j)`, `v.swap(i, j)`, `ms.as_slice()`) trapping deterministically with `AbiStatus::IndexOutOfBounds (9)` and enforced by CFG/NLL exclusivity (`E0401`/`E0402`/`E0403`/`E0404`).
  - Deterministic insertion-ordered `HashSet<T>` (`String`, all 8 integer types, `Bool`, canonical `Decimal` `1.0 == 1.00`, `E0313` on invalid elements) with `.insert()`, `.contains()`, `.remove()`, `.len()`, `.is_empty()`, `.to_vec()`, and `for` iteration.
- **Real OS/WASI I/O & Cryptographic Entropy under Default Deny (`M19`, `VELO-SPEC-022`):**
  - [`std::fs`](standard_library/core/fs.velo) (`read_bytes`, `read_to_string`, `write_bytes`, `write_string`, `exists`), [`std::io`](standard_library/core/io.velo) (`eprint`, `read_line`), [`std::env`](standard_library/core/env.velo) (`args`, `var`), [`std::process`](standard_library/core/process.velo) (`exit`), and [`std::crypto`](standard_library/core/crypto.velo) (`random_bytes` backed by WASI `random_get` / OS `arc4random_buf` & `/dev/urandom`, foundation for post-quantum `std::crypto::pqc`).
  - Enforced by compile-time Default-Deny effects (`fs.read`, `fs.write`, `io.stderr`, `io.stdin`, `env.read`, `process.exit`, `crypto.random` → `E0501`) AND runtime Default-Deny capability flags in `velo run` (`--allow-fs <dir>`, `--allow-env[=<KEY>]`, `--env <KEY=VAL>`, `--allow-random`, `-- <args>`) with strict anti-traversal checks (`PermissionDenied = 14`), modular WASI imports, and bit-for-bit WASM vs LLVM Native parity.
- **`VELO SYSTEMS` Profile Foundations & Cryptographic Security Primitives (`M20`, `VELO-SPEC-023`):**
  - Explicit auditable `unsafe { ... }` blocks (statement & expression) gated strictly to `effects [sys.unsafe]` (`E0501`) and `--profile systems` (`E0502`), plus raw pointers `*const T` / `*mut T` (`Ptr::null`, `as_ptr`, `as_mut_ptr`, `is_null`, `as_const`, and `unsafe`-only `read`/`write`/`offset`/`add`/`sub` → `E0503` outside `unsafe`).
  - Explicit deterministic **`Arena`** bump allocator (`Arena::new`, `.capacity()`, `.used()`, `.remaining()`, `.alloc_bytes(size, align) -> Result<&mut [UInt8], Error>`, `.alloc_raw(size, align)`, O(1) `.reset()` & `.reset_zeroize()`) protected by CFG/NLL borrow provenance (`E0403` on reset while live, `E0404` on dangling return, `AbiStatus::OutOfMemory = 15`).
  - Cryptographic memory & constant-time primitives in [`std::crypto`](standard_library/core/crypto.velo): volatile `zeroize(&mut [UInt8])` (resistant to LLVM `-O1`/`-O2` DSE), branchless `ct_eq(&[UInt8], &[UInt8])`, and `ct_select_u8` / `ct_select_i16` / `ct_select_u32` preparing the post-quantum `std::crypto::pqc` engine.
- **Self-Hosting Readiness Proof (`M21`, `VELO-SPEC-024`):**
  - Complete pure-VELO mini-compiler & exact-Decimal expression interpreter ([`examples/self_host_mini_compiler.velo`](examples/self_host_mini_compiler.velo)) reading source files via `std::fs` under Default Deny, fingerprinting with pure-VELO `std::hash::sha256_hex`, lexing raw UTF-8 `Bytes`, building recursive `Box<Expr>` ASTs with `impl Parser`, resolving symbols via `HashSet`/`HashMap`, evaluating exact 128-bit base-10 decimals, and wiping scratch memory with `Arena::reset_zeroize()`.
- **Pure-VELO Post-Quantum Cryptography Suite & Financial Vault (`M22–M25`, `VELO-SPEC-025`–`028` — `v0.5.0`):**
  - [`std::sha3`](standard_library/core/sha3.velo) (NIST **FIPS 202** `Keccak-f[1600]`, `sha3_256`, `sha3_512`, `shake128`, `shake256`), [`std::crypto::aead`](standard_library/core/aead.velo) (**RFC 8439 `AEAD_CHACHA20_POLY1305`** with branchless 26-bit limb Poly1305), [`std::crypto::pqc`](standard_library/core/pqc.velo) (NIST **FIPS 203 `ML-KEM-768`**: `ek` 1,184 B / `dk` 2,400 B / `ct` 1,088 B / `ss` 32 B + **`VPQ\x01`** sealed envelopes `pqc_seal`/`pqc_open`), and [`std::crypto::pqc_dsa`](standard_library/core/pqc_dsa.velo) (NIST **FIPS 204 `ML-DSA-65`** digital signatures: `pk` 1,952 B / `sk` 4,032 B / `sig` 3,309 B with Montgomery NTT over $q=8380417$, domain context separation, deterministic & hedged CSPRNG signing) — all written 100% in pure VELO with zero external crypto dependencies.
  - Features division-free branchless Barrett/Montgomery field arithmetic and compression/decompose, in-place NTT/InvNTT, FIPS 203 §7.2/§7.3 & FIPS 204 canonical validation (`InvalidFormat = 5`), constant-time implicit rejection & verification (`ct_eq` + `ct_select_*`), volatile `zeroize` on intermediate secrets, Move-only key types (`E0402`), and Default-Deny `effects [crypto.random]` (`--allow-random`) — cross-verified with **live OpenSSL 3.6.2 wire-interoperability** (`openssl pkeyutl -decap` / `-verify`) across both WASM/WASI and LLVM Native (`O0`/`O1`), showcased end-to-end in [`examples/pqc_financial_vault.velo`](examples/pqc_financial_vault.velo).
- **Self-Hosting Compiler `veloc` Stage 1 — Lexer, Parser, AST & Static/Decimal Checker in 100% Pure VELO (`M28–M29`, `VELO-SPEC-031`, `VELO-SPEC-032`):**
  - Multi-file VELO compiler package ([`veloc/velo.toml`](veloc/velo.toml) + all 8 modules [`veloc/src/{span,diag,token,lexer,ast,parser,checker,main}.velo`](veloc/src/main.velo)) implementing the full `VELO-SPEC-001` lexer (exact base-10 decimals preserved verbatim, `0x`/`0b`/`0o`, integer/float suffixes, nested `/* */` comments, `E0001..E0005`), arena-indexed typed `Ast`, full Pratt + recursive-descent parser (nested `>>` generics, struct shorthand, `.0.1` tuple chaining, `match`, closures, `unsafe`, `extern "C"`, `#[repr(C)]`, `E0101..E0103` multi-error recovery), and static/decimal semantic checker (`checker.velo`: name/scope resolution `E0201`, type checking `E0301`, zero implicit conversions `E0302`, arity `E0303`, direct decimal `/` ban `E0305`, currency domain enforcement `E0306`, default immutability `E0401`, Default-Deny effects `E0501`, and unused `Result` warnings `W0101` + `--deny unused-result`).
  - Deterministic RFC 8259 JSON CLI (`self-check`, `lex`, `parse [--ast]`, `check [--deny unused-result]`) resolving multi-file local imports + `std::*` and **self-checking all 8 `veloc/src/*.velo` modules and flagship examples** with 0 errors and bit-for-bit identical JSON between WASM/WASI (`42.99 ms` on `checker.velo`) and LLVM Native (`43.38 ms`).
- **Integrated Toolchain (`velo`), Official LSP (`M26`, `VELO-SPEC-029`) & `velo test` v2 (`M27`, `VELO-SPEC-030`):** `new`, `init`, `check`, `build`, `run`, **`test`** (property-based testing via pure-VELO [`std::testing`](standard_library/core/testing.velo) with deterministic SplitMix64 `Rng`, exact base-10 `Decimal` / `Int64` / `Bytes` automatic minimal counterexample shrinking, `--seed <u64>`, `--filter <substr>`, isolated per-test ephemeral `--mock-fs` / `--mock-fs-file`, deterministic `--mock-random`, and `--mock-all` across WASM and LLVM Native under strict Default Deny), `fmt [--check]`, **`doc [path] [-o <out.md>]`**, `lock [--check]`, **`lsp`** (zero-dependency LSP 3.17 server over `stdio` for VS Code, Neovim, Zed, and Helix — see [`editors/README.md`](editors/README.md)), and `doctor`.
- **Dual Official Backends with Bit-for-Bit Parity:**
  - `wasm32-wasi` *(default)*: standalone ~10.6 KB `.wasm` binaries executed in Wasmtime's *Default Deny* sandbox, with `pub fn` / `pub extern "C" fn` exports and `"env"` host imports ready for browser HTML/JS and Node.js (see [`examples/web/`](examples/web/index.html) and [`examples/interop/`](examples/interop/level2_exports.velo)).
  - `native` (`--target native`): LLVM IR statically linked with `velo-rt-ffi` (`VELO_ABI_V0_4` `0x0000_0400` over `#![no_std]` `velo-rt-decimal`).
- **Zero Third-Party Rust Crates** across all 25 workspace crates (`unsafe_code = "forbid"` in compiler & core runtime crates; `AT-01..AT-36` verified with 0 Clippy warnings).

---

## Documentation Index

| Document | English | Español |
|---|---|---|
| Getting Started & CLI Guide | [`docs/GETTING_STARTED.md`](docs/GETTING_STARTED.md) | [`docs/GETTING_STARTED.es.md`](docs/GETTING_STARTED.es.md) |
| Language Tour (`v0.6.0`) | [`docs/LANGUAGE_TOUR.md`](docs/LANGUAGE_TOUR.md) | [`docs/LANGUAGE_TOUR.es.md`](docs/LANGUAGE_TOUR.es.md) |
| Changelog (`v0.1.0` → `v0.6.0`) | [`CHANGELOG.md`](CHANGELOG.md) | [`CHANGELOG.es.md`](CHANGELOG.es.md) |
| Reproducible Benchmarks | [`benchmarks/RESULTS.md`](benchmarks/RESULTS.md) | [`benchmarks/RESULTS.es.md`](benchmarks/RESULTS.es.md) |
| Security Policy | [`SECURITY.md`](SECURITY.md) | [`SECURITY.es.md`](SECURITY.es.md) |
| Editor & IDE Setup (`velo lsp`) | [`editors/README.md`](editors/README.md) | [`editors/README.es.md`](editors/README.es.md) |
| Audited Specification Registry | [`SPECIFICATIONS/REGISTRY.md`](SPECIFICATIONS/REGISTRY.md) | [`SPECIFICATIONS/REGISTRY.md`](SPECIFICATIONS/REGISTRY.md) |

---

## Quick Start

```zsh
# Build the VELO compiler CLI and native FFI runtime library
cargo build --bin velo && cargo build -p velo-rt-ffi
./target/debug/velo doctor

# Run verified reference examples (Default-Deny WASM/WASI sandbox)
./target/debug/velo run examples/hello.velo
./target/debug/velo run examples/decimal_exact.velo
./target/debug/velo run examples/structs_and_impl.velo
./target/debug/velo run examples/enums_and_match.velo
./target/debug/velo run examples/stdlib_finance.velo
./target/debug/velo run examples/collections_and_for.velo
./target/debug/velo run examples/generics_and_traits.velo
./target/debug/velo run examples/closures_and_slices.velo
./target/debug/velo run examples/hashmap_and_text.velo
./target/debug/velo run examples/structured_concurrency.velo
./target/debug/velo run examples/bytes_and_sha256.velo
./target/debug/velo run examples/box_slices_and_hashset.velo
./target/debug/velo run --allow-fs /tmp --env VELO_APP=vault --allow-random \
  examples/os_io_and_csprng.velo -- /tmp/velo_m19_demo.txt
./target/debug/velo run --profile systems examples/systems_arena_and_crypto.velo
./target/debug/velo run examples/self_host_mini_compiler.velo
./target/debug/velo run --allow-random examples/pqc_ml_kem_768.velo
./target/debug/velo run --allow-random examples/pqc_sealed_envelope.velo
./target/debug/velo run --allow-random examples/pqc_ml_dsa_65.velo
./target/debug/velo run --allow-fs /tmp --env VELO_VAULT=1 --allow-random \
  examples/pqc_financial_vault.velo -- /tmp/velo_vault.vpq
./target/debug/velo run examples/property_testing_financial.velo
./target/debug/velo test --mock-all --seed 2026 examples/property_testing_financial.velo
./target/debug/velo run veloc/src/main.velo
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- parse --ast veloc/src/parser.velo
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- check veloc/src/main.velo
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- check veloc/src/checker.velo

# Run the exact same programs natively via LLVM
./target/debug/velo run --target native examples/structs_and_impl.velo
./target/debug/velo run --target native examples/enums_and_match.velo
./target/debug/velo run --target native examples/stdlib_finance.velo
./target/debug/velo run --target native examples/collections_and_for.velo
./target/debug/velo run --target native examples/generics_and_traits.velo
./target/debug/velo run --target native examples/closures_and_slices.velo
./target/debug/velo run --target native examples/hashmap_and_text.velo
./target/debug/velo run --target native examples/structured_concurrency.velo
./target/debug/velo run --target native examples/bytes_and_sha256.velo
./target/debug/velo run --target native examples/box_slices_and_hashset.velo
./target/debug/velo run --target native --allow-fs /tmp --env VELO_APP=vault --allow-random \
  examples/os_io_and_csprng.velo -- /tmp/velo_m19_demo.txt
./target/debug/velo run --target native --profile systems examples/systems_arena_and_crypto.velo
./target/debug/velo run --target native examples/self_host_mini_compiler.velo
./target/debug/velo run --target native --allow-random examples/pqc_ml_kem_768.velo
./target/debug/velo run --target native --allow-random examples/pqc_sealed_envelope.velo
./target/debug/velo run --target native --allow-random examples/pqc_ml_dsa_65.velo
./target/debug/velo run --target native --allow-fs /tmp --env VELO_VAULT=1 --allow-random \
  examples/pqc_financial_vault.velo -- /tmp/velo_vault.vpq
./target/debug/velo test --target native --mock-all --seed 2026 examples/property_testing_financial.velo
./target/debug/velo run --target native --allow-fs . --allow-env veloc/src/main.velo -- check veloc/src/checker.velo

# Level-1 & Level-2 C-ABI & WebAssembly Interoperability (`M11`, `M16`)
./target/debug/velo run --target native --profile systems \
  --link examples/interop/c_helper.c examples/interop/c_calls.velo
./target/debug/velo run --target native --profile systems \
  --link examples/interop/c_level2_helper.c examples/interop/c_level2_calls.velo
./target/debug/velo build --target native --emit-c-header /tmp/level2_exports.h \
  examples/interop/level2_exports.velo -o /tmp/level2_exports.o
./target/debug/velo build --emit-web-bindings /tmp/velo_web_l2 \
  examples/interop/level2_exports.velo -o /tmp/velo_web_l2/level2_exports.wasm

# Generate Markdown API documentation (`velo doc`)
./target/debug/velo doc standard_library/core -o /tmp/velo_std_api.md
```

### Browser HTML + WebAssembly Demo

Open [`examples/web/index.html`](examples/web/index.html) directly or serve it locally:

```zsh
python3 -m http.server 8080 --directory examples/web
# Open http://localhost:8080
```
