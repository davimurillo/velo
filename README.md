<p align="center">
  <img src="docs/assets/velo-logo.jpg" alt="VELO Programming Language Logo" width="240" />
</p>

# VELO — Versatile Engineering Language & Operations

**The language where money is exact by default and no program touches your files without your permission.**

> 🌐 **Language / Idioma:** **English** | [Español (`README.es.md`)](README.es.md)
>
> **Published Release:** `v0.9.0` — exact decimals up to 8 times faster in WebAssembly, and a wider standard library: dates, random numbers, trigonometry, text and exact installments (`VELO-SPEC-041`–`VELO-SPEC-044`) · **License:** Dual `MIT OR Apache-2.0` ([`VELO-ADR-006`](SPECIFICATIONS/ADR/ADR-006-license-and-v0-2-abi.md))

---

## What is VELO? (In Plain Words)

**VELO** is an independent programming language built so anyone writing software can have **speed, security, and exact numbers** in one place — without needing to be a systems expert.

Each letter of **VELO** describes what it was created for:

- **V — Versatile:** Works across websites, desktop tools, servers, financial applications, and industrial software.
- **E — Engineering:** Built so critical calculations never lose precision and memory stays safe automatically.
- **L — Language:** Its own complete programming language, standard library, and compiler toolchain (`velo` and self-hosting [`veloc`](veloc/src/main.velo)) — not a wrapper over JavaScript or another language.
- **O — Operations:** Designed for real-world operations where errors are costly: billing, accounting, automation, security, and distributed services.

---

## What Problems Does VELO Solve?

| Everyday software problem | How VELO solves it for you |
|---|---|
| **1. "Why did `0.1 + 0.2` turn into `0.30000000000000004`?"**<br>Standard floating-point math in most languages causes rounding glitches with money, taxes, and invoices. | **Exact decimal math by default.** In VELO, `0.1 + 0.2` is **always `0.3`**, banking rounding modes (`HALF_EVEN`, `HALF_UP`, etc.) are built in, and mixing currencies (`USD` + `EUR`) is stopped before the program even runs. |
| **2. "How do I know a program won't touch private files?"**<br>Ordinary apps often access your disk, environment variables, or system data silently. | **Permission-based safety (*Default Deny*).** A VELO program cannot read files, write to disk, or access secrets unless you explicitly grant permission when running it (like permissions on a phone). |
| **3. "Fast languages are hard; easy ones are slow."**<br>You usually have to pick between easy syntax or high speed. | **Easy syntax, native speed.** VELO compiles your code into tiny portable web packages (`~10 KB` WebAssembly) or fast native Mac/Linux programs with no heavy background runtime. |
| **4. "Security and testing require dozens of packages."**<br>Modern apps depend on many third-party libraries that can break or carry vulnerabilities. | **Batteries included with zero external dependencies.** Testing, code formatting, editor support (`velo lsp`), and modern post-quantum encryption ship inside VELO's own pure-VELO standard library. |

Here is how simple VELO looks when calculating an exact invoice:

```velo
fn main() -> Result<Unit, DecimalError> effects [io.stdout] {
    let price = 0.1
    let fee   = 0.2
    let total = price + fee

    assert(total == 0.3)   // Always exact! Zero hidden floating-point errors.
    print(total)           // Prints: 0.3
    return Ok(())
}
```

---

## How Fast Is VELO? (Real Measurements)

VELO compiles to native code through LLVM. On the work it was designed for (exact money, banker's rounding and cryptography), it **matches or beats C and Rust**, while doing checks those references skip.

Figures are the median of 11 runs of the whole program, start-up included, on an Apple Silicon Mac, measured with the `v0.8.0-dev` development branch. All implementations run interleaved, and each must produce **exactly the same output**, or the run is aborted.

| What is measured | VELO | Rust | C | Others |
|---|---:|---:|---:|---|
| Exact-decimal ledger (50,000 transactions) | **2.90 ms** 🥇 | 3.22 ms | 3.81 ms | Python `decimal`: 27.6 ms · Node.js: 117 ms |
| Installment split with banker's rounding `HALF_EVEN` (20,000 installments) | **2.96 ms** 🥇 | 3.46 ms | 3.68 ms | Python: 26.4 ms · Node.js: 84 ms |
| Banker's rounding at scale (2,000,000 installments) | **7.75 ms** 🥇 | 10.75 ms | 8.62 ms | — |
| Full post-quantum cryptography (ML-KEM-768 + ChaCha20-Poly1305 + ML-DSA-65) | **5.94 ms** | — | 6.28 ms (OpenSSL) | — |
| Integer loop (20 million iterations) | **80.9 ms** | 80.3 ms | 82.7 ms | Bun: 679 ms · Python: 1,584 ms · Node.js: 2,914 ms |

**What is behind these numbers:**

- **Exact and fast at once.** Here Rust and C use hand-written fixed-scale integers tailored to the case, with no overflow checks. VELO uses its general 38-digit `Decimal`, which detects overflow and never loses precision, and is still faster.
- **The compiler does the hard work.** It infers each decimal's scale and generates specialized integer code. When a value nears the limit, it switches mid-run to the exact path without changing the result.
- **Post-quantum cryptography written 100% in VELO**, with no assembly or C libraries, on par with OpenSSL, which does use assembly routines. Both produce the same checksum, so the result is verified against OpenSSL.
- **9 to 40 times faster than Python and Node.js** on exact financial math, and 8 to 36 times faster than Bun, Python and Node.js on integer loops.
- **Tiny native programs:** a `hello world` is `~33 KB`, like C, and starts just as fast.
- **A compiler that compiles itself** (`veloc`, written in VELO) in `~0.35 s`, the same pace as the Rust bootstrap compiler.

Where VELO does not win yet: on the large-scale ledger (5 million operations), C takes 3.5 ms, Rust 6.1 ms and VELO 7.7 ms. There C and Rust know the scale at compile time, and their compiler folds most of the loop away. Full details, including the WebAssembly builds, are in [`benchmarks/RESULTS.md`](benchmarks/RESULTS.md) and can be reproduced with `python3 benchmarks/run_benchmarks.py`.

---

## How to Install VELO (Step-by-Step)

On **macOS** (Apple Silicon or Intel) or **Linux** (x86_64 or ARM64, glibc-based), run:

```sh
curl -fsSL https://raw.githubusercontent.com/davimurillo/velo/main/install.sh | sh
export PATH="$HOME/.velo/bin:$PATH"

velo new hello && cd hello
velo run
velo test
```

- It installs into `~/.velo`, without `sudo`, and verifies the SHA-256 of the download. Everything `velo run` and `velo test` need is included.
- Put the `export PATH` line in your `~/.zshrc` or `~/.bashrc` to keep it.
- **Upgrade:** run the installer again. **Specific version:** `curl ... | VELO_VERSION=0.9.0 sh`.
- **Uninstall:** `(cd ~/.velo && rm bin/velo lib/libvelo_rt_ffi.a libexec/wasmtime share/licenses/VELO share/licenses/wasmtime)`. It removes only what the installer added; other tools may also use `~/.velo`.
- Only `velo build --target native` needs a C compiler: `xcode-select --install` on macOS, `clang` 15 or newer on Linux.

<details>
<summary><strong>Build from source instead</strong></summary>

You only need three standard tools on **macOS** or **Linux**:
1. **Git** (to download the code).
2. **Rust toolchain** (builds the `velo` CLI tool cleanly from source — install in one command from [rustup.rs](https://rustup.rs/) if you don't have it: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`).
3. **A C compiler** (on macOS, run `xcode-select --install`; on Ubuntu/Debian, install `build-essential`).

Then follow these steps in your terminal:

```zsh
# 1. Enter the Velo project folder (after cloning or downloading it)
cd Velo

# 2. Build the VELO CLI and runtime (takes a couple of minutes the first time)
cargo build --release --bin velo && cargo build --release -p velo-rt-ffi

# 3. Verify that everything is installed and healthy
./target/release/velo doctor
```

> **Tip:** To run `velo` from any folder without typing `./target/release/`, add this folder's `target/release` directory to your `PATH` (for example in `~/.zshrc`: `export PATH="$PWD/target/release:$PATH"`).

Source builds also need [`wasmtime`](https://wasmtime.dev/) on your `PATH` for `velo run` and `velo test`.

</details>

---

## How to Use VELO in 3 Minutes

### 1. Run your first programs

```zsh
# From this repository folder: Hello World (runs in a locked-down sandbox)
velo run examples/hello.velo

# Exact financial decimals (0.1 + 0.2 == 0.3 and rounding modes)
velo run examples/decimal_exact.velo
```

### 2. Try the interactive Web Demo in your browser

Open an interactive invoice calculator powered by VELO compiled to WebAssembly:

```zsh
python3 -m http.server 8080 --directory examples/web
# Open http://localhost:8080 in your browser
```

### 3. Create your own project

```zsh
velo new my_store
cd my_store
velo run
velo test
```

### Everyday Commands Cheat Sheet

| Command | What it does |
|---|---|
| `velo new <name>` | Creates a ready-to-run project folder with starter code and tests |
| `velo check <file.velo>` | Checks for type, currency, memory, and permission errors without running |
| `velo run <file.velo>` | Runs the program safely (add `--allow-fs <dir>` if it needs to read/write files) |
| `velo build <file.velo>` | Compiles a standalone `.wasm` app (add `--target native` for a native Mac/Linux executable) |
| `velo test <path>` | Runs all `test_*` checks in your project |
| `velo fmt <path>` | Formats your VELO code automatically |
| `velo doctor` | Verifies your installation and system configuration |

---

## Learn More & Documentation

| Guide | English | Español |
|---|---|---|
| Full CLI & Developer Guide | [`docs/GETTING_STARTED.md`](docs/GETTING_STARTED.md) | [`docs/GETTING_STARTED.es.md`](docs/GETTING_STARTED.es.md) |
| Complete Language Tour | [`docs/LANGUAGE_TOUR.md`](docs/LANGUAGE_TOUR.md) | [`docs/LANGUAGE_TOUR.es.md`](docs/LANGUAGE_TOUR.es.md) |
| Speed Benchmarks (vs C, Rust, Bun, Python, Node.js, Blood, Rattle) | [`benchmarks/RESULTS.md`](benchmarks/RESULTS.md) | [`benchmarks/RESULTS.es.md`](benchmarks/RESULTS.es.md) |
| Release History & Milestones | [`CHANGELOG.md`](CHANGELOG.md) | [`CHANGELOG.es.md`](CHANGELOG.es.md) |
| Editor Setup (`VS Code`, `Neovim`, `Zed`, `Helix`) | [`editors/README.md`](editors/README.md) | [`editors/README.es.md`](editors/README.es.md) |
| Security Policy | [`SECURITY.md`](SECURITY.md) | [`SECURITY.es.md`](SECURITY.es.md) |
| Audited Language Specifications | [`SPECIFICATIONS/REGISTRY.md`](SPECIFICATIONS/REGISTRY.md) | [`SPECIFICATIONS/REGISTRY.md`](SPECIFICATIONS/REGISTRY.md) |

<details>
<summary><strong>For Developers: Technical Architecture & Milestones (`v0.9.0`, `VELO-SPEC-033`–`044`)</strong></summary>

- **Compiler Pipeline:** `VELO Source` → Lexer → Pratt/Recursive-Descent Parser → AST → Name/Scope → Type & Exact-Decimal Checker → Ownership & Borrowing (CFG + NLL, no mandatory GC) → Transitive Default-Deny Effects (`easy`/`pro`/`systems` profiles) → `VELO IR` → Optimizer → **WebAssembly/WASI** or **LLVM Native** (`VELO_ABI_V0_4` over `#![no_std]` `velo-rt-decimal`). Zero third-party Rust crates across all 25 workspace crates.
- **Native Decimal Engine:** 128-bit base-10 exact arithmetic (`38` digits, zero `Float64`), fixed `Decimal<P, S>`, 6 rounding modes (`HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`), explicit `div_exact`/`div_round`, and typed `Money<C>`, `Percentage`, `Rate<From, To>`, `DynamicMoney`.
- **Standard Library (`16` pure-VELO modules in `standard_library/core/`):** `math`, `finance`, `text`, `time`, `random`, `hash` (SHA-256), `sha3` (FIPS 202), `testing` (SplitMix64 property shrinking & mockable `--mock-fs`/`--mock-random`), `fs`, `io`, `env`, `process`, `crypto` (`zeroize`, `ct_eq`, OS/WASI CSPRNG), `crypto::aead` (ChaCha20-Poly1305), `crypto::pqc` (`ML-KEM-768` + `VPQ\x01`), and `crypto::pqc_dsa` (`ML-DSA-65`, verified against OpenSSL 3.6.2).
- **Concurrency & Interop:** Scoped `TaskGroup<T>` (`fail_fast` + `CancelToken`), C99/C++11 FFI (`--emit-c-header`, `#[repr(C)]`), WebAssembly JS/TS bindings (`--emit-web-bindings`), and zero-dependency LSP 3.17 (`velo lsp`).
- **Self-Hosting Compiler [`veloc/`](veloc/velo.toml) (100% Pure VELO — 17 Modules):**
  - **Stage 1 (`VELO-SPEC-031`, `VELO-SPEC-032`):** Full lexer, arena AST, Pratt parser, and static/decimal/effect checker (`veloc check [--deny unused-result]`).
  - **Stage 2 Part 1 (`VELO-SPEC-033`, `v0.7.0`):** Typed SSA/CFG `VELO IR` + `verify_ir` (`E0901`), pure WebAssembly 1.0 binary encoder (`wasm_bin.velo`), integer-only `BigU512`/`Decimal128` WASM/WASI backend (`codegen_wasm.velo`), and `veloc emit-ir` / `veloc build` producing standalone `.wasm` executables directly runnable in Wasmtime.
  - **Stage 2 Part 2 (`VELO-SPEC-034`, `v0.7.0`):** Composites (`struct`/`impl`, `enum`/`match`, tuples, `Option`), dynamic collections (`Vec`, `Bytes`, `&[T]`/`&mut [T]`, `HashMap`, `HashSet`), fixed-width integers, modular Default-Deny WASI Preview 1 (`codegen_rt_wasi.velo`), pure-VELO `std::hash` compilation, and **bit-for-bit fixed-point self-hosting (`veloc2.wasm == veloc3.wasm`)**.
  - **Stage 3 Part 1 (`VELO-SPEC-035`, `v0.7.0`):** Monomorphized generics, `trait` & conditional `impl Trait for Type` (`generics.velo`), first-class `fn(...)`, capturing closures (`call_indirect` + WASM Table/Element sections) and `.filter`/`.map`/`.fold`, controlled heap `Box<T>` + recursive ADTs + canonical `Decimal` hashing, and `--profile systems` (`unsafe`, raw pointers `*const T`/`*mut T`, `Arena`, and `std::crypto` in `codegen_rt_sys.velo` + WASI `random_get`).
  - **Stage 3 Part 2 (`VELO-SPEC-036`, `v0.7.0`):** `extern "C"` FFI (`"env"` imports & unmangled C-ABI exports), cooperative structured concurrency (`TaskGroup<T>`, `CancelToken`, `TaskReport<T>` in `codegen_rt_task.velo`), and pure-VELO `std::*` module loading (`std::text`, `std::math`, `std::finance`, `std::hash`, `std::sha3`, `std::testing`) with full language parity.
  - **Release `v0.7.0` (`VELO-SPEC-037`):** Three-way bootstrap fixed point (`veloc2.wasm == veloc3.wasm ==` LLVM Native `veloc` output) and Benchmark 6: native `veloc` compiles its own 16 modules in `~0.36 s` (`1.19x` Stage 0 Rust).
  - **Release `v0.8.0` (`VELO-SPEC-038`–`VELO-SPEC-040`):** `veloc` reports the same errors as Stage 0 over a 305-program differential corpus (ownership checker in pure VELO), inline scale-specialized native `Decimal`, `~33 KB` native binaries, and prebuilt packages for macOS and Linux.
  - **Release `v0.9.0` (`VELO-SPEC-041`–`044`):** unboxed `Decimal` and per-call memory release in WASM, `.to_string()`, wider `std::math` and `std::text`, `std::random`, and `std::time` with the `clock.read` effect (`--allow-clock`).

</details>
