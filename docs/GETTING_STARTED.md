<p align="center">
  <img src="assets/velo-logo.jpg" alt="VELO Programming Language Logo" width="200" />
</p>

# Getting Started — VELO (*Versatile Engineering Language & Operations*, `v0.8.0`)

> 🌐 **Language / Idioma:** **English** | [Español (`GETTING_STARTED.es.md`)](GETTING_STARTED.es.md)

---

## 1. Installation

```sh
curl -fsSL https://raw.githubusercontent.com/davimurillo/velo/main/install.sh | sh
export PATH="$HOME/.velo/bin:$PATH"
velo doctor
```

The installer includes the WebAssembly/WASI runner and the native runtime. In the examples below, use `velo` wherever they say `./target/debug/velo` or `../target/debug/velo`.

### Building from source

- **Build the toolchain from source:** Stable Rust (`rustc` / `cargo`, pinned in [`rust-toolchain.toml`](../rust-toolchain.toml)).
- **Default execution backend (WebAssembly/WASI sandbox):** `wasmtime`.
- **Native LLVM backend (`--target native`):** `clang` (LLVM) and the compiled `velo-rt-ffi` static archive (`cargo build -p velo-rt-ffi`).

Verify your local toolchain at any time:

```zsh
cargo build --bin velo && cargo build -p velo-rt-ffi
./target/debug/velo doctor
```

Expected ABI reported by `velo doctor`: **`v0.4.0` (`0x00000400`)**.

---

## 2. Create, Check, Run, Test, Format, and Lock a VELO Project

```zsh
./target/debug/velo new my_app
cd my_app

# Type-check, decimal safety, CFG ownership/borrowing, and Default-Deny effects
../target/debug/velo check

# Run inside the Default-Deny WebAssembly/WASI sandbox
../target/debug/velo run

# Discover and run all `fn test_*()` suites (Default-Deny; supports `--seed`, `--filter`, `--mock-fs`, `--mock-fs-file`, `--mock-random`, `--mock-all`)
../target/debug/velo test
../target/debug/velo test --seed 2026 --mock-all --filter prop

# Canonically format `.velo` files (or enforce formatting in CI with `--check`)
../target/debug/velo fmt --check

# Generate and verify deterministic `velo.lock` (FIPS 180-4 SHA-256)
../target/debug/velo lock
../target/debug/velo lock --check

# Generate Markdown API documentation from `///` comments & `pub` items
../target/debug/velo doc src -o docs_api.md

# Start the official LSP 3.17 server for VS Code / Neovim / Zed / Helix (see editors/README.md)
../target/debug/velo lsp
```

---

## 3. Multi-File Modules, Standard Library & Local Dependencies

VELO resolves `import` statements automatically across `standard_library/core`, local project files under `src/`, and local `path` dependencies declared in `velo.toml`:

```toml
# velo.toml
[package]
name = "invoice_app"
version = "0.2.0"
profile = "easy"

[build]
target = "wasm32-wasi"
entry = "src/main.velo"

[dependencies]
fx_kit = { path = "../fx_kit" }
```

```velo
import std::math { abs_dec, clamp_dec }
import std::finance as fin
import fx_kit { usd_to_pen }
```

- All declarations are **private by default**; mark items `pub` to expose them across modules (`E0206` rejects private access, `E0205` rejects cyclic imports, `E0204` rejects missing modules).

---

## 4. Native Compilation via LLVM (`--target native`)

```zsh
# Compile and execute natively (arm64 Mach-O on Apple Silicon)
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
./target/debug/velo run --target native --allow-fs . --allow-env veloc/src/main.velo -- parse --ast veloc/src/parser.velo
./target/debug/velo run --target native --allow-fs . --allow-env veloc/src/main.velo -- check veloc/src/main.velo
./target/debug/velo run --target native --allow-fs . --allow-env veloc/src/main.velo -- check veloc/src/checker.velo

# Stage 2 & Stage 3 (`VELO-SPEC-033`, `VELO-SPEC-034`, `VELO-SPEC-035`, `VELO-SPEC-036`): inspect verified VELO IR, compile `.wasm` directly (including `--profile systems` & structured concurrency), and run fixed-point self-hosting (`veloc2.wasm == veloc3.wasm`)
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- emit-ir examples/decimal_exact.velo
./target/debug/velo run --allow-fs . --allow-fs /tmp --allow-env veloc/src/main.velo -- build examples/generics_and_traits.velo -o /tmp/generics.wasm
./target/debug/velo run --allow-fs . --allow-fs /tmp --allow-env veloc/src/main.velo -- build --profile systems examples/systems_arena_and_crypto.velo -o /tmp/systems.wasm
wasmtime /tmp/generics.wasm
./target/debug/velo build --target native veloc/src/main.velo -o /tmp/veloc1
/tmp/veloc1 build veloc/src/main.velo -o /tmp/veloc2.wasm
wasmtime --dir=. --dir=/tmp /tmp/veloc2.wasm build veloc/src/main.velo -o /tmp/veloc3.wasm
cmp /tmp/veloc2.wasm /tmp/veloc3.wasm

# Build a standalone native binary and inspect emitted LLVM IR
./target/debug/velo build --target native --emit-llvm examples/hello.velo -o hello_native
./hello_native
```

---

## 5. Level-1 & Level-2 C-ABI & WebAssembly Interoperability (`VELO-SPEC-014`, `VELO-SPEC-019`)

```zsh
# 1. VELO calling native C99 (Level-1 scalars & Level-2 `Decimal` + `#[repr(C)]` structs; requires `--profile systems` and `effects [ffi.unsafe]`)
./target/debug/velo run --target native --profile systems \
  --link examples/interop/c_helper.c examples/interop/c_calls.velo
./target/debug/velo run --target native --profile systems \
  --link examples/interop/c_level2_helper.c examples/interop/c_level2_calls.velo

# 2. C99/C++/Rust calling a VELO library via generated `.h` header (`VeloDecimal` + `#[repr(C)]`) and `.o` object
./target/debug/velo build --target native --emit-c-header level2_exports.h \
  examples/interop/level2_exports.velo -o level2_exports.o

# 3. JavaScript/TypeScript & Browser calling VELO via generated `.mjs` + `.d.ts` bindings (`BigInt` exact decimals + typed structs)
./target/debug/velo build --emit-web-bindings ./web_out \
  examples/interop/level2_exports.velo -o ./web_out/level2_exports.wasm

# Interactive HTML + WebAssembly demo
./target/debug/velo build examples/web/invoice.velo -o examples/web/invoice.wasm
python3 -m http.server 8080 --directory examples/web
# Open http://localhost:8080 (or open examples/web/index.html directly)
```

---

## 6. Language Profiles (`--profile`)

- `easy` *(default)*: general application ergonomics; forbids low-level `hw.*` and `sys.unsafe` effects (`E0502`).
- `pro`: automatically elevates unused `Result` warnings (`W0101`) to errors (`--deny unused-result`).
- `systems`: enables low-level effects (`hw.mmio`, `sys.unsafe`) while keeping all type, decimal, and memory checks active.

---

## 7. Regression Suite & Reproducible Benchmarks

```zsh
# Full compiler, runtime, ownership, effects, modules, collections, generics/traits, closures/slices, hashmap/std::text, structured concurrency, Level-1/2 C/WASM interop, velo doc, fixed-width ints/Bytes/SHA-256, Box/&mut [T]/HashSet, Default-Deny OS/WASI I/O & CSPRNG, VELO SYSTEMS (unsafe/raw ptrs/Arena/zeroize/ct_*), self-hosting mini-compiler, post-quantum std::sha3 / ML-KEM-768 / ChaCha20-Poly1305 AEAD / VPQ envelopes / ML-DSA-65 signatures & live OpenSSL 3.6.2 interop, velo lsp, velo test v2 (std::testing property shrinking + mockable effects), pure-VELO self-hosting veloc Stage 1–Stage 3 fixed-point bootstrap (`veloc2.wasm == veloc3.wasm`), parity, and VPM test suite (`AT-01..AT-41`)
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings

# Reproducible cross-language benchmarks against C, Rust, Bun, Python, and Node.js
python3 benchmarks/run_benchmarks.py
```
