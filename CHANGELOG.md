<p align="center">
  <img src="docs/assets/velo-logo.jpg" alt="VELO Programming Language Logo" width="200" />
</p>

# Changelog — VELO (*Versatile Engineering Language & Operations*)

> 🌐 **Language / Idioma:** **English** | [Español (`CHANGELOG.es.md`)](CHANGELOG.es.md)

---

## `v0.10.0` (in development)

### Memory Released During Loops in WASM (`VELO-SPEC-045`)
- A long loop releases what its past iterations created and keeps only what is still in use. A program with 3 million iterations of `Result`, `struct` and text goes from `251 MB` to `9 MB`, in the same time. It fits in `1 MB` of WASM memory. Loops that build many large lists with `push` take about 9% longer, using `11 MB` instead of `380 MB`.
- It does not apply when the loop modifies a `HashMap` that is still in use or stores text or elements through a `&mut` parameter.

### Fixed: Copies That Changed the Original (`VELO-SPEC-046`)
- In WASM, changing a `struct` or tuple read from a `Result` with `unwrap()` or `?` also changed the value stored in the `Result`. Native code was correct.
- The `veloc` compiler had the same bug with almost any copy: variables, fields, `Vec`, `HashMap`, `Option`, parameters and closures. All three code generators now give the same result.

### One Owner per Collection (`VELO-SPEC-047`)
- **Behavior change:** some programs no longer compile. `let mut row = table[0]` followed by `table` gave two variables that shared the same `Vec`: changing one changed the other. It is now an error (`E0402` or `E0403`) that suggests what to write instead. Reading (`let row = table[0]`) still copies nothing.
- New `.clone()` for an independent copy of any value: `Vec`, `HashMap`, `HashSet`, `Box`, `Option`, `Result`, `struct`, `enum` and tuples.
- Elements can be changed in place: `table[0].push(5)`, `orders[i].lines.push(x)` and `&mut table[0]`.
- The rule is checked when compiling. It adds no work when the program runs.

### Memory Released in Native Code (`VELO-SPEC-048`)
- Native programs now release memory when a function returns and during long loops, like WASM. 200,000 copies of a list go from `4 GB` to `2 MB` and run 10 times faster; 3 million texts go from `98 MB` to `2 MB`, 40% faster. Native `veloc` compiles itself in `222 MB` instead of `1,486 MB`, 20% faster.
- It does not apply to loops that modify a `HashMap` still in use, closures or external code, nor to programs that export functions to C.

### Several Threads in Native Code (`VELO-SPEC-049`)
- Native programs share the calls of `.map`, `.filter` and `TaskGroup` among the cores when that saves time, without changing the program. On 12 cores, a `.map` with calculations and text goes from `669 ms` to `72 ms`, and a group of 40 tasks from `406 ms` to `58 ms`.
- The result is always that of one thread: same order, same errors, same cancellations. Functions with effects, or that change what they captured, run on one thread.
- Small work is not shared, and a program that never shares work does not get slower. `VELO_THREADS=n` sets the maximum; `VELO_THREADS=1` turns it off.
- WASM still uses one thread.

### Files, Text and Devices Without Extra Copies (`VELO-SPEC-050`)
- Existing programs do less work. In native code, with a `73 MB` file, `read_to_string` goes from `44 ms` and `293 MB` to `21 ms` and `74 MB`, and splitting it into 3 million lines from `309 ms` to `64 ms`. In WASM, from `170 ms` to `61 ms` and from `340 ms` to `121 ms`.
- New in `std::fs`: `open_read`, `create` and `append` work in parts, so a file of any size needs little memory. Reading those 3 million lines one by one uses `2 MB`. They also work with devices and pipes, which deliver data as it arrives.
- New `std::io::output()` groups small writes. Writing a million lines to a file goes from `1,576 ms` with `print` to `27 ms`. What is pending is lost if the program ends without `flush` or `close`; `print` still writes each line at once.
- `veloc` does not have the new functions yet.

### Faster Lists in Native Code
- Reading and changing elements of a list takes fewer instructions. Native `veloc` compiles itself 15% faster. A loop that only does `push` in a list of lists takes 4% longer.

### Fixed
- `let mut r = &x` allowed changing `x` even if it was immutable. It is now `E0401`.
- Programs with `Decimal` compiled to a different file each time, although equivalent. The same program now always gives the same file.
- In native code, repeated reads and writes through a pointer could be removed. Each one now happens, in order, as devices need.
- In native code, a loop with millions of `String::from_utf8` or file operations ran out of stack and crashed.
- The compiler never finished if a variable was moved in several places inside nested loops.

## `v0.9.0`

### Unboxed `Decimal` in WASM (`VELO-SPEC-041`)
- Intermediate `Decimal`s in WASM live in registers instead of memory: the 5-million ledger goes from `195 ms` to `23 ms`, and from `489 MB` to `9 MB`. Results never change: anything out of the fast range is re-executed by the exact engine.
- `Decimal` constants are static data and no longer allocate.

### Memory Released After Each Call in WASM (`VELO-SPEC-042`)
- A function without `&mut` parameters releases what it allocated when it returns, except its result. 30 million calls with `Decimal` ran out of memory; they now use `18 MB`.

### Exact Installments and Safer `std::finance`
- New `split_exact(total, count, scale)`: installments that always add up to the total (`100.00` in 3 is `33.34, 33.33, 33.33`). `split_installment` returns a single rounded installment, and 3 × `33.33` loses a cent.
- New `compute_tax_scaled` and `apply_discount_scaled` choose the number of decimals (0 for JPY, 3 for KWD).
- **Behavior change:** `compute_tax` and `apply_discount` round `amount` to the scale first, so `net + tax == gross` has no extra decimals. Negative tax rates, discounts outside `0..=1` and negative installment counts now return `Err`.

### Generic `std::math` and Quoted CSV
- `abs`, `min`, `max` and `clamp` work with any numeric type. `abs_i64`, `min_dec` and the other typed names still work.
- `split_csv_line` and `parse_decimal_csv` understand quotes: `a,"b,c",d` has 3 fields, not 4.

### Numbers to Text, More Math and `std::random` (`VELO-SPEC-043`)
- `n.to_string()` for integers, `Decimal` and `Bool`, with the same text as `print`.
- `std::math`: `sqrt`, `pow`, `pow_rounded`, `pow_i64`, `floor`, `ceil`, `trunc`, `sign`, `gcd`, `lcm`, `sum` and `average`.
- Trigonometry without floating point: `PI`, `sin`, `cos`, `tan`, `deg` and `rad`, with up to 20 decimals.
- New `std::random`: `random_int(1, 6)`, `shuffle`, `choice` and a `Random` generator that is repeatable with a seed. It is not meant for secrets.
- `T` is inferred for `&[T]` parameters and for tuple fields such as `abs(pair.1)`; `f::<Int64>(...)` is no longer needed.

### More Text Functions in `std::text`
- `replace`, `index_of`, `substring`, `repeat`, `pad_left`, `pad_right` and `char_count`, safe with accents and emoji.
- `format_thousands(1234.50)` gives `1,234.50`, and `format_number(x, ".", ",")` gives `1.234,50`.

### Dates and Time: `std::time` (`VELO-SPEC-044`)
- `Date` validates dates and calculates due dates, days between dates and weekdays. January 31 plus one month is the last day of February.
- `now()` and `today()` give the current UTC time. They need the new `clock.read` effect and `--allow-clock`.

### Fixed
- Integer methods such as `wrapping_add` failed with `E0901` through a reference (`&Int64`).
- **Wrong `Decimal` results in native `v0.8.0`:** adding or subtracting values whose scales differ by 20 digits or more could be silently wrong (`0.01 + 0.000000000000000000000000000002`), and a product with more than 38 decimals could return a wrong value such as `0` instead of an error. WASM was not affected. Rebuild programs created with `velo build --target native`.
- `veloc` mixed up generic functions with the same name in different modules, and could silently call the wrong one. Each module now resolves its own first.
- `DecimalError::<Variant>` compiled to status `0`; it now carries its real code (`InvalidFormat` is `5`). Unknown variants of `DecimalError` are rejected with `E0201`, and `veloc` also rejects unknown `RoundingMode` variants.
- Long `Decimal` loops in WASM could exhaust memory and abort (for example, a 30-million-iteration ledger). They now run in constant memory while intermediates fit in `±(2^62 − 1)` units of their scale.

## `v0.8.0`

### One-Command Installer & Binary Releases (`VELO-SPEC-040`)
- [`install.sh`](install.sh) installs VELO into `~/.velo` without `sudo` and verifies the SHA-256 of the download. `velo new`, `velo run` and `velo test` then work without Rust or a separate `wasmtime`.
- Prebuilt packages for macOS (Apple Silicon, Intel) and glibc-based Linux (x86_64, ARM64), built, tested and published by the [`release`](.github/workflows/release.yml) workflow. They include the WASI runner and the native runtime, which `velo` finds next to its own installation.
- `velo doctor` explains how to fix each missing component.

### Diagnostic Safety Parity Stage 0 ↔ `veloc` (M35, `VELO-SPEC-038`)
- Ownership and borrowing checker in pure VELO ([`veloc/src/ownership.velo`](veloc/src/ownership.velo)): `E0402`, `E0403` and `E0404`.
- Zero divergences between Stage 0 and `veloc` over a differential corpus of 305 programs, enforced by a ratchet test.

### Inline Native `Decimal` Engine (`VELO-SPEC-039`)
- Inline fast paths for `+`, `-`, `*`, comparisons and `div_round`, specialized by scale, with a fallback to the exact engine that never changes the result. Inline `Vec` and slice access.
- Panic-free native runtime: a native `hello world` is `~33 KB` and starts as fast as C. Measurements in [`benchmarks/RESULTS.md`](benchmarks/RESULTS.md).

### Fixed
- Native `Decimal` addition and subtraction could lose trailing zeros of the scale when aligning operands beyond 38 digits (`...001` instead of `...001.00`). The numeric value was correct; it now matches WASM.

ABI `VELO_ABI_V0_4` (`0x0000_0400`) is unchanged.

## `v0.7.0` (Verified — Milestones M30–M34)

### M34 — VELO `v0.7.0` Release: Complete Self-Hosting `veloc` & Bootstrap Benchmark (`VELO-SPEC-037`)
- Published **VELO `v0.7.0`**: workspace (`Cargo.toml`) and [`veloc/velo.toml`](veloc/velo.toml) bumped to `0.7.0`; `velo --version`, `velo doctor`, `velo doc` and `velo lsp` report `0.7.0`. ABI `VELO_ABI_V0_4` (`0x0000_0400`) is unchanged.
- **Three-way bootstrap fixed point:** `Stage 0 → veloc1.wasm → veloc2.wasm → veloc3.wasm` plus an LLVM Native `veloc` all converge on a bit-for-bit identical `965,730 B` module (`veloc2.wasm == veloc3.wasm == veloc_native` output), proving the WASM and LLVM Native backends run `veloc` deterministically.
- **Benchmark 6** in [`benchmarks/run_benchmarks.py`](benchmarks/run_benchmarks.py): compiling `veloc/src/main.velo` takes `303.79 ms` with Stage 0 (Rust), `360.17 ms` with native `veloc` (`1.19x`) and `871.27 ms` with `veloc` on Wasmtime (`2.87x`); the runner aborts if the fixed point breaks. Benchmarks 1–5 re-measured with `velo 0.7.0` in [`benchmarks/RESULTS.md`](benchmarks/RESULTS.md).
- New acceptance suite [`tests/integration/veloc_v0_7_release_acceptance.rs`](tests/integration/veloc_v0_7_release_acceptance.rs) (`AT-41a..d`): release metadata, three-way fixed point, `velo fmt --check` + `veloc check` with 0 errors over all 16 `veloc/src/*.velo` modules, and bilingual docs/registry consistency. Earlier release tests now read the version from `CARGO_PKG_VERSION`.


### M33 — Self-Hosting Compiler `veloc` Stage 3 (Part 2: `extern "C"` FFI, Structured Concurrency `TaskGroup<T>` & Full Language Parity) (`VELO-SPEC-036`)
- Completed the 16-module pure-VELO self-hosting compiler [`veloc/`](veloc/velo.toml) by adding [`veloc/src/codegen_rt_task.velo`](veloc/src/codegen_rt_task.velo) and eliminating the final `E0701` boundary:
  - **`extern "C"` FFI (`VELO-SPEC-014`, `VELO-SPEC-019`):** `extern "C" { ... }` host imports in WASM `"env"` namespace and unmangled `pub extern "C" fn ...` exports, with static ABI validation (`E0601`), FFI boundary type checking (`E0602` for Level-1 scalars & Level-2 `Decimal`/`#[repr(C)]` structs), and Default-Deny `effects [ffi.unsafe]` under `--profile systems` (`E0501`/`E0502`).
  - **Structured Concurrency (`VELO-SPEC-018`):** Deterministic cooperative scheduler in [`veloc/src/codegen_rt_task.velo`](veloc/src/codegen_rt_task.velo) supporting `TaskGroup<T>` (`::new()`, `::collect_all()`, `.spawn()`, `.spawn_with_cleanup()`, `.cancel()`, `.len()`, `.run()`), `CancelToken` (`.is_cancelled()`, `.check()`), `TaskReport<T>` (`.is_ok()`, `.is_err()`, `.results()`, `.primary_error()`, `.secondary_errors()`, `.completed_count()`, `.cancelled_count()`, `.cleanup_count()`, `.policy_name()`), `Error::{task_cancelled, task_failed, code}` + `==`/`!=`, and `effects [concurrency.task]` (`E0501`).
  - **Pure-VELO `std::*` Module Loading:** Automatic loading of pure-VELO standard library modules (`std::text`, `std::math`, `std::finance`, `std::hash`, `std::sha3`, `std::testing`) in [`veloc/src/main.velo`](veloc/src/main.velo).
- Verified in **`AT-40a..d`**: pure-VELO unit suites pass, `veloc` compiles and runs [`examples/structured_concurrency.velo`](examples/structured_concurrency.velo) with bit-for-bit `stdout` parity vs Stage 0 `velo run`, compiles [`examples/interop/c_calls.velo`](examples/interop/c_calls.velo) (`--profile systems`) and [`examples/interop/level2_exports.velo`](examples/interop/level2_exports.velo), enforces negative diagnostics `E0601`/`E0602`/`E0501`/`E0502`, and converges at true fixed-point self-hosting (**`veloc2.wasm == veloc3.wasm`**).

### M32 — Self-Hosting Compiler `veloc` Stage 3 (Part 1: Monomorphized Generics & Traits, Closures & Combinators, `Box<T>` & `VELO SYSTEMS` Profile) (`VELO-SPEC-035`)
- Evolved the 100% pure-VELO self-hosting compiler [`veloc/`](veloc/velo.toml) across **15** modules (`span`, `diag`, `token`, `lexer`, `ast`, `parser`, `generics`, `checker`, `ir`, `wasm_bin`, `codegen_rt_col`, `codegen_rt_wasi`, `codegen_rt_sys`, `codegen_wasm`, `main`), removing Stage 2 `E0701` boundaries for core language abstraction and systems capabilities while keeping `extern "C"` and `TaskGroup` cleanly gated for Part 2:
  - [`veloc/src/generics.velo`](veloc/src/generics.velo), [`veloc/src/parser.velo`](veloc/src/parser.velo), [`veloc/src/checker.velo`](veloc/src/checker.velo) & [`veloc/src/ir.velo`](veloc/src/ir.velo): full monomorphized generics (`struct`, `enum`, `fn`, `impl`), `trait`, `impl Trait for Type` (including core types like `Decimal` and conditional generic `impl<T: Bound> Trait for Wrapper<T>`), explicit turbofish `::<T>` (including in `match` patterns and paths) & argument type inference (`E0202`/`E0203`/`E0320`–`E0325`).
  - [`veloc/src/wasm_bin.velo`](veloc/src/wasm_bin.velo) & [`veloc/src/codegen_wasm.velo`](veloc/src/codegen_wasm.velo): first-class `fn(P...) -> R` values, capturing closures (`|x| ...`, `|| ...`) lowered to `call_indirect` over WASM Sections 4 (`Table`) & 9 (`Element`) with `E0312`/`E0501` safety, named-function trampolines, and `.filter`/`.map`/`.fold` combinators with automatic type inference.
  - Controlled heap [`Box<T>`](examples/box_slices_and_hashset.velo) supporting recursive ADTs (`enum Expr`, `Option<Box<Node>>`), `.as_ref()`/`.as_mut()`/`.into_inner()`/`.set()`/`*b`/`.as_ptr()`/`.as_mut_ptr()`, plus canonical trailing-zero stripping for `HashSet<Decimal>` / `HashMap<Decimal, V>` keys in [`veloc/src/codegen_rt_col.velo`](veloc/src/codegen_rt_col.velo).
  - [`VELO SYSTEMS`](examples/systems_arena_and_crypto.velo) (`--profile <easy|pro|systems>` in `check`/`emit-ir`/`build`), `unsafe { ... }` blocks (`E0502`/`E0503`), raw pointers `*const T`/`*mut T` (`Ptr::null`, `.offset`, `.add`, `.read`, `.write` with `E0401`), deterministic `Arena` allocator & branchless `zeroize`/`ct_eq`/`ct_select_{u8,i16,u32}` in [`veloc/src/codegen_rt_sys.velo`](veloc/src/codegen_rt_sys.velo), and `std::crypto::random_bytes` WASI `random_get` support under `--allow-random` in [`veloc/src/codegen_rt_wasi.velo`](veloc/src/codegen_rt_wasi.velo).
- Verified across WASM/WASI and LLVM Native in **`AT-39a..d`**: pure-VELO unit suites pass, `veloc` compiles & executes all **4** flagship Stage 3 examples (`generics_and_traits`, `closures_and_slices`, `box_slices_and_hashset`, `systems_arena_and_crypto`) with bit-for-bit `stdout` parity vs Stage 0 `velo run`, `random_bytes` enforces Default-Deny vs `--allow-random`, negative diagnostics `E0202`/`E0203`/`E0312`/`E0320`–`E0324`/`E0401`/`E0501`–`E0503` + remaining `E0701` (`extern "C"`) pass, and true fixed-point self-hosting converges bit-for-bit (**`veloc2.wasm == veloc3.wasm`**).

### M31 — Self-Hosting Compiler `veloc` Stage 2 (Part 2: Composites, Collections, Fixed-Width Ints, Modular WASI, Multi-Module Lowering, `std::hash` & Fixed-Point Self-Hosting) (`VELO-SPEC-034`)
- Completed **Stage 2 Part 2** of the 100% pure-VELO self-hosting compiler [`veloc/`](veloc/velo.toml) across all **13** modules (`ast`, `parser`, `checker`, `ir`, `wasm_bin`, `codegen_rt_col`, `codegen_rt_wasi`, `codegen_wasm`, `main`), achieving **true bit-for-bit fixed-point self-hosting (`veloc2.wasm == veloc3.wasm`)** directly under Wasmtime:
  - [`veloc/src/ast.velo`](veloc/src/ast.velo) & [`veloc/src/parser.velo`](veloc/src/parser.velo): structured `match` arm pattern metadata (`arm_pat_slots`, `arm_pat_tags`) and nominal field ordering on `EXPR_STRUCT_LIT`.
  - [`veloc/src/checker.velo`](veloc/src/checker.velo) & [`veloc/src/ir.velo`](veloc/src/ir.velo): full support for fixed-width integers (`Int8..UInt64`, checked arithmetic overflow, `.wrapping_add/sub/mul`, `.rotate_left/right`, `from_*`/`try_from_*`/`wrapping_to_*`, `Int64::parse`, `Decimal::parse`), uniform linear-memory layouts for `struct`/`impl` (`&self`/`&mut self`), tuples, algebraic `enum`s with exhaustive `match`, `Option<T>`, `Vec<T>`, `Bytes`, `&[T]`/`&mut [T]`, `for` loops, `String` methods/UTF-8 validation, deterministic FNV-1a open-addressed `HashMap<K, V>` & `HashSet<T>`, multi-module transitive dependency lowering (`lower_and_verify_ir_with_deps`), and compilation of pure-VELO `std::hash` (`standard_library/core/hash.velo`). Explicit `E0701` Stage 3 boundary retained for closures, `trait`, `extern "C"`, and `unsafe`.
  - [`veloc/src/codegen_rt_col.velo`](veloc/src/codegen_rt_col.velo), [`veloc/src/codegen_rt_wasi.velo`](veloc/src/codegen_rt_wasi.velo), [`veloc/src/wasm_bin.velo`](veloc/src/wasm_bin.velo), [`veloc/src/codegen_wasm.velo`](veloc/src/codegen_wasm.velo) & [`veloc/src/main.velo`](veloc/src/main.velo): dynamic WASM page sizing (`heap_start = align16(pool.next_offset)`), demand-driven WASI Preview 1 imports (`fd_read`, `path_open`, `args_get`, `environ_get`) with `__VELO_SANDBOX` Default-Deny & anti-`..` traversal enforcement matching Stage 0, and `VELO_STDLIB_DIR` + parent-dir lookup for `std::hash`.
- Verified across WASM/WASI and LLVM Native in **`AT-38a..d`**: all **13/13** `veloc/src/*.velo` modules pass `velo fmt --check` and self-checking `veloc check`, compiled composite + WASI + `std::hash` programs match Stage 0 `velo run` output identically and import only needed WASI host calls, checked integer overflows trap cleanly, and **`veloc` compiles `veloc/src/main.velo` → `veloc2.wasm`, which executes under Wasmtime to compile `veloc3.wasm` with identical SHA-256 bytes** (`AT-38c`).

### M30 — Self-Hosting Compiler `veloc` Stage 2 (Part 1: Typed `VELO IR`, `verify_ir`, Pure-VELO WebAssembly 1.0 Binary Encoder & Standalone `veloc build`) (`VELO-SPEC-033`)
- Evolved [`veloc/`](veloc/velo.toml) from a Stage-1 frontend/checker into a **real pure-VELO code-generating compiler** emitting standalone `.wasm` executables runnable directly under Wasmtime with zero invocation of the Stage-0 Rust compiler:
  - [`veloc/src/ir.velo`](veloc/src/ir.velo): typed SSA/CFG `IrModule` (`Unit`, `Bool`, `Int64`, `UInt64`, `UInt32`, `Decimal` 128-bit exact, `String`, `Result<T, E>`, `Money`, `RoundingMode`, `DecimalError`, `Error`), pure integer base-10 literal parser `parse_decimal_128` (zero `Float64`), deterministic left-to-right AST→IR lowering with `UInt32` bitwise shifts and explicit `E0701` boundary diagnostics for M31 features, plus mandatory `verify_ir` invariant checker (`E0901`).
  - [`veloc/src/wasm_bin.velo`](veloc/src/wasm_bin.velo): zero-dependency WebAssembly 1.0 binary encoder (`ByteWriter`, LEB128/SLEB128, `WasmFuncBody`, `WasmModuleBuilder`, Sections 1, 2, 3, 5, 6, 7, 10, 11).
  - [`veloc/src/codegen_wasm.velo`](veloc/src/codegen_wasm.velo): VELO IR → WASI Preview 1 compiler (`compile_ir_to_wasm`) with multi-block `br_table` CFG state-machine dispatcher, linear-memory strings/bump allocator, and integer-only (`i32`/`i64`, zero `f32`/`f64`) `BigU512` + `Decimal128` runtime supporting all 6 rounding modes (`HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`).
  - Extended [`veloc/src/parser.velo`](veloc/src/parser.velo) (`parse_if_expr` newline skip + integer radix preservation on `EXPR_INT`), [`veloc/src/checker.velo`](veloc/src/checker.velo) (`sub_str`, `&Bytes` normalization, explicit integer conversion helpers, `EXPR_TUPLE_INDEX`), and [`veloc/src/main.velo`](veloc/src/main.velo) (`veloc emit-ir` and `veloc build <file.velo> [-o <out.wasm>]` + expanded `self-check`).
- Verified across WASM/WASI and LLVM Native in **`AT-37a..d`**: pure-VELO unit tests pass in `ir.velo`, `wasm_bin.velo`, and `main.velo`, all **11/11** `veloc/src/*.velo` modules pass `veloc check` with 0 errors, `veloc build` emits **bit-for-bit identical `.wasm` binaries** from WASM and Native hosts executing directly in Wasmtime with exact `stdout` parity vs Stage 0 `velo run`, zero float value types exist in generated `.wasm`, Default-Deny FS refuses unauthorized writes, and `E0305`/`E0306`/`E0401`/`E0701` abort cleanly without writing corrupt `.wasm` files.

---

## `v0.6.0` (Verified — Milestones M26–M29)

### M29 — Self-Hosting Compiler `veloc` Stage 1 (Part 2: Semantic, Decimal & Effect Checker in Pure VELO) & Official `VELO v0.6.0` Release (`VELO-SPEC-032`)
- Completed **Stage 1 Part 2** of the pure-VELO self-hosting compiler [`veloc/`](veloc/velo.toml):
  - Extended [`veloc/src/diag.velo`](veloc/src/diag.velo) with warning diagnostics (`warning(...)`, `W0101`), `error_count` / `warning_count`, and deterministic RFC 8259 diagnostic arrays.
  - Extended [`veloc/src/ast.velo`](veloc/src/ast.velo) and [`veloc/src/parser.velo`](veloc/src/parser.velo) with full statement/argument/field/closure/arm-binding arena storage (`block_stmts`, `arg_exprs`, `field_names`/`field_types`, `closure_param_*`, `arm_bind_*`, `EXPR_CAST`, `else_kind`, `impl` owner metadata) without duplicating AST passes.
  - Added [`veloc/src/checker.velo`](veloc/src/checker.velo) implementing lexical scope & name resolution (`E0201`), type checking & inference (`E0301`), forbidden implicit numeric conversions (`E0302`), call arity checking (`E0303`), exact decimal direct-`/` ban (`E0305`), incompatible `Money<C>` currency enforcement (`E0306`), default immutability checks (`E0401`), Default-Deny transitive effect enforcement (`E0501` including `unsafe`), and unused `Result` diagnostics (`W0101` + `--deny unused-result`).
  - Added transitive local module dependency loading (`load_local_dep_asts`) and `veloc check [--deny unused-result] <file.velo>` in [`veloc/src/main.velo`](veloc/src/main.velo).
- Bumped workspace & CLI version (`Cargo.toml`) to **`0.6.0`** while preserving additive **`VELO_ABI_V0_4` (`0x0000_0400`)** binary compatibility across all 25 workspace crates (zero external Rust dependencies).
- Added Benchmark 5 (`benchmarks/veloc_self_parse/bench_sample.velo` + `Benchmark 5a/5b` in `benchmarks/run_benchmarks.py`) measuring `veloc` checking both the benchmark fixture (`8.80 ms` LLVM Native / `10.03 ms` WASM) and its own 2,054-line `checker.velo` (`42.99 ms` WASM / `43.38 ms` LLVM Native, 7,295 AST expressions) and published fresh `v0.6.0` numbers in `benchmarks/RESULTS.md` & `benchmarks/RESULTS.es.md`.
- Verified end-to-end across WASM/WASI and LLVM Native in **`AT-36a..d`**: all **8** `veloc/src/*.velo` modules and flagship examples pass `veloc check` with 0 errors and bit-for-bit identical JSON, negative codes `E0201..W0101` & `--deny unused-result` match cleanly, `velo 0.6.0` CLI / `fmt --check` / `test` / `doc` pass, and bilingual docs (`EN` + `ES`) are synchronized.

### M28 — Self-Hosting Compiler `veloc` Stage 1 (Part 1: Lexer, Parser, AST & JSON Diagnostics in 100% Pure VELO) (`VELO-SPEC-031`)
- Created the real pure-VELO self-hosting compiler package **`veloc/`** (`veloc/velo.toml` + `veloc/src/{span,diag,token,lexer,ast,parser,main}.velo`, zero Rust code inside `veloc/`):
  - Complete `VELO-SPEC-001` lexer (`lexer.velo` + `token.velo` + `span.velo`) preserving exact base-10 decimal literals verbatim without `Float64`, supporting `0x`/`0b`/`0o` radices, `i8..u64`/`f32`/`f64` suffixes, UTF-8 string escapes, nested `/* */` comments, 1-based line/column `LineIndex`, and `E0001..E0005` diagnostics.
  - Arena-indexed typed AST (`ast.velo`) and full Pratt + recursive-descent parser (`parser.velo`) covering the full VELO v0.5/v0.6 grammar (`import`, `fn`, `struct`, `enum`, `trait`, `impl`, `const`, `type`, `extern "C"`, `#[repr(C)]`, nested `>>` generics, struct shorthand, `.0.1` tuple chaining, `match`, closures, `unsafe`, `effects [...]`) with `E0101..E0103` multi-error recovery and RFC 8259 JSON CLI (`self-check`, `lex`, `parse [--ast]`).
- Fixed real `Item::Const` / `pub const` IR lowering in `compiler/ir/src/lib.rs` discovered through self-hosting dogfooding across `Int8..UInt64`, `Decimal`, `Bool`, `String`, and constant expressions.
- Verified in `AT-35a..d` across **WASM/WASI and LLVM Native**: `veloc` self-parses all **7** of its own `veloc/src/*.velo` files and **10** complex repository files (including `pqc_financial_vault.velo`, `pqc_dsa.velo`, and `std::testing`) with 0 errors and bit-for-bit identical JSON, passes `velo fmt --check` / `velo doc` / `velo test`, and reports exact negative diagnostics + Default-Deny refusal (**158/158** workspace tests passing, 0 Clippy warnings).

### M27 — `velo test` v2: Pure-VELO Property-Based Testing (`std::testing`) & Deterministic Mockable Effects (`VELO-SPEC-030`)
- Added pure-VELO **`std::testing`** (`standard_library/core/testing.velo`, 14th `std::*` module; also surfaced in `velo lsp` completions) providing deterministic SplitMix64 **`Rng`**, boundary-biased generators (`Int64`, exact base-10 financial `Decimal` with zero `Float64`, `Bytes`, ASCII `String`), and automatic minimal counterexample **shrinking** (`check_i64`, `check_i64_pair`, `check_decimal`, `check_bytes`) plus `test_seed` and structured `stderr` reporters (`assert_*_prop`).
- Upgraded **`velo test`** (`compiler/driver`, `compiler/cli`, `compiler/codegen`, `runtime/ffi`) with `--seed <u64>`, `--filter <substr>`, per-test isolated ephemeral virtual filesystem sandboxes (`--mock-fs`, `--mock-fs-file <rel=data>` with path-escape validation and automatic teardown), deterministic SplitMix64 test CSPRNG (`--mock-random`, bit-exact across WASM/WASI, LLVM Native, and `std::testing::Rng::new`), `--mock-all`, failure replay hints (`reproduce with: velo test --seed <N>`), and strict rejection of `--mock-*`/`--seed` in `velo run`.
- Closed Default-Deny parity in `velo test --target native` (routing native test execution through `run_native_with_caps` with `__VELO_SANDBOX=1`) and fixed WASM Section 4 `funcref` table emission (`wasm_bin.rs` / `codegen`) whenever `call_indirect` appears in a module with zero instantiated closures.
- Added [`examples/property_testing_financial.velo`](examples/property_testing_financial.velo) and verified end-to-end across WASM/WASI and LLVM Native in `AT-34a..d` (**154/154** workspace tests passing, 0 Clippy warnings).

### M26 — Formal Security Policy (`SECURITY.md`) & Official Zero-Dependency `velo lsp` Server (`VELO-SPEC-029`)
- Added transparent bilingual root security policies ([`SECURITY.md`](SECURITY.md) and [`SECURITY.es.md`](SECURITY.es.md)) documenting verified guarantees, explicit current non-guarantees (unaudited PQC / FIPS 140-3 guidance, `unsafe`/`ffi.unsafe` boundaries, deterministic FNV-1a HashMap notes), and private vulnerability reporting.
- Added shared `velo_driver::AnalysisSnapshot` and `analyze_source_with_path` in `compiler/driver/src/lib.rs` running the real static compiler pipeline without executing user code and without duplicating compiler passes.
- Implemented official **LSP 3.17** server **`velo lsp`** (`compiler/cli/src/json.rs` + `compiler/cli/src/lsp.rs`) with zero third-party Rust crates and `#![forbid(unsafe_code)]`: `Content-Length` JSON-RPC 2.0 over `stdio`, real-time `textDocument/publishDiagnostics`, compiler-backed `textDocument/hover` (inferred types, function signatures with `effects`, `///` doc comments), `textDocument/definition`, context-aware `textDocument/completion` (`RoundingMode::*`, `std::*`, `std::crypto::*`, `.`, locals, types, keywords), canonical `textDocument/formatting` (`velo-fmt`), and nested `textDocument/documentSymbol`.
- Added bilingual editor setup guides for Neovim, Helix, Zed, and VS Code ([`editors/README.md`](editors/README.md) & [`editors/README.es.md`](editors/README.es.md)) and verified live `velo lsp` sessions end-to-end in `AT-33a..d` + `velo-cli` JSON unit tests (**150/150** workspace tests passing, 0 Clippy warnings).

---

## `v0.5.0` (Verified — Milestones M22–M25)

### M25 — Post-Quantum Financial Vault, Live OpenSSL 3.6.2 Interop, `v0.5.0` PQC Benchmarks & Release (`VELO-SPEC-028`)
- Added flagship end-to-end pure-VELO Post-Quantum Financial Settlement Vault ([`examples/pqc_financial_vault.velo`](examples/pqc_financial_vault.velo)) combining exact 128-bit `Decimal` / `Money<USD>` (`HALF_EVEN`), `ML-DSA-65` signing (`ctx = "velo-vault-v1"`), `VPQ\x01` sealed envelope encryption (`ML-KEM-768` + `ChaCha20-Poly1305`), Default-Deny disk persistence (`std::fs` + `--allow-fs`), `SHA3-256` integrity checks, and volatile `zeroize`.
- Bumped workspace & CLI version to **`0.5.0`** while preserving additive **`VELO_ABI_V0_4` (`0x0000_0400`)** binary compatibility across all 25 workspace crates (zero third-party Rust crates).
- Added reproducible Benchmark 4 (`benchmarks/pqc_suite/bench.velo`: full pure-VELO `ML-KEM-768` + 1 KB `ChaCha20-Poly1305` + `ML-DSA-65` suite running in **`14.15 ms`** LLVM Native / **`29.48 ms`** WASM/WASI from a ~158 KB standalone `.wasm`) and published fresh `v0.5.0` benchmarks in `benchmarks/RESULTS.md` & `benchmarks/RESULTS.es.md`.
- Verified with `AT-32a..c` including **live VELO ↔ OpenSSL 3.6.2 wire-interoperability** (`openssl pkeyutl -decap` on VELO's live randomized `ML-KEM-768` ciphertext + `openssl pkeyutl -verify` on VELO's live hedged `ML-DSA-65` signature in both WASM and LLVM Native), `velo --version`/`doctor` `0.5.0`, `velo fmt --check`, and `velo doc` covering all **13** `standard_library/core` modules (**145/145** workspace tests passing, 0 Clippy warnings).

### M24 — Pure-VELO Post-Quantum Digital Signatures: `std::crypto::pqc_dsa` `ML-DSA-65` (NIST FIPS 204) (`VELO-SPEC-027`)
- Added pure-VELO **`std::crypto::pqc_dsa`** (`standard_library/core/pqc_dsa.velo`) implementing **NIST FIPS 204 `ML-DSA-65`** (Security Category 3 / Dilithium3: $q = 8380417$, $(k,\ell) = (6,5)$, $\eta = 4$, $\tau = 49$, $\gamma_1 = 2^{19}$, $\gamma_2 = 261888$, $\omega = 55$; `pk` 1,952 B, `sk` 4,032 B, `signature` 3,309 B) with division-free branchless Montgomery reduction & NTT/InvNTT (`ZETAS_MONT[256]`), exhaustively verified `Decompose`, canonical hint packing/unpacking, domain-context separation (`M' = 0x00 || len(ctx) || ctx || M`, rejecting `ctx > 255` with `InvalidFormat = 5`), Move-only `MlDsa65KeyPair` (`E0402`), constant-time `ct_eq`, and volatile `zeroize` on secret seeds/keys.
- Provided deterministic auditable signing (`ml_dsa_65_keygen_derand`, `ml_dsa_65_sign_derand`, `ml_dsa_65_sign_deterministic`, `ml_dsa_65_verify`) and CSPRNG hedged signing (`ml_dsa_65_keygen`, `ml_dsa_65_sign`) gated by `effects [crypto.random]` and `--allow-random`.
- Registered `std::crypto::pqc_dsa` in `compiler/driver/src/modules.rs`, added [`examples/pqc_ml_dsa_65.velo`](examples/pqc_ml_dsa_65.velo) (included in `backend_parity.rs`), and verified bit-for-bit against **OpenSSL 3.6.2 / NIST FIPS 204 `ML-DSA-65`** across WASM/WASI and LLVM Native (`O0`/`O1`) in `AT-31a..d` (**142/142** workspace tests passing, 0 Clippy warnings).

### M23 — Pure-VELO Authenticated Encryption (`std::crypto::aead` RFC 8439) & Post-Quantum Sealed Envelopes (`VPQ\x01`) (`VELO-SPEC-026`)
- Added pure-VELO **`std::crypto::aead`** (`standard_library/core/aead.velo`) implementing **RFC 8439 `AEAD_CHACHA20_POLY1305`**: ARX ChaCha20 over `UInt32` (zero S-box tables, counter-wrap check), exact 26-bit limb Poly1305 over $2^{130}-5$ with branchless final modular reduction (`ct_select_u32`), constant-time tag verification (`ct_eq`) before plaintext release, Move-only `AeadSealed` struct (`E0402`), volatile `zeroize` on one-time keys and keystream blocks, and both detached (`chacha20_poly1305_encrypt`/`decrypt`) and combined (`chacha20_poly1305_seal`/`open`) APIs.
- Extended **`std::crypto::pqc`** (`standard_library/core/pqc.velo`) with versioned **`VPQ\x01`** Post-Quantum Sealed Envelopes (`pqc_seal_derand`, `pqc_seal` under `effects [crypto.random]`, and `pqc_open`): derives `(aead_key, aead_nonce)` via domain-separated `SHAKE256("VELO-PQC-SEAL-V1" || ct_kem || ss, 44)`, cryptographically binds `"VPQ\x01" || ct_kem || aad` into the Poly1305 tag, and rejects any 1-bit modification across all 5 zones (header, KEM ciphertext, payload, tag, AAD) with `InvalidFormat (5)` while zeroizing all intermediate secrets.
- Registered `std::crypto::aead` in `compiler/driver/src/modules.rs`, added [`examples/pqc_sealed_envelope.velo`](examples/pqc_sealed_envelope.velo) (included in `backend_parity.rs`), and verified bit-for-bit against RFC 8439 §2.4.2, §2.5.2, and §2.8.2 plus OpenSSL 3.6.2 ML-KEM-768 across WASM/WASI and LLVM Native (`O0`/`O1`) in `AT-30a..d` (**138/138** workspace tests passing, 0 Clippy warnings).

### M22 — Pure-VELO Post-Quantum Cryptography Core: `std::sha3` (NIST FIPS 202) & `std::crypto::pqc` `ML-KEM-768` (NIST FIPS 203) (`VELO-SPEC-025`)
- Added pure-VELO **`std::sha3`** (`standard_library/core/sha3.velo`) implementing NIST **FIPS 202** `Keccak-f[1600]` over 25 `UInt64` lanes with `.rotate_left`, providing `sha3_256`, `sha3_512`, `sha3_256_hex`, `sha3_512_hex`, `shake128`, and `shake256` (validating `out_len >= 0` → `InvalidFormat = 5`).
- Added pure-VELO **`std::crypto::pqc`** (`standard_library/core/pqc.velo`) implementing NIST **FIPS 203 `ML-KEM-768`** ($n = 256, q = 3329, k = 3, \eta_1 = \eta_2 = 2, d_u = 10, d_v = 4$; `ek` 1,184 B, `dk` 2,400 B, `ciphertext` 1,088 B, `shared_secret` 32 B) with non-`Copy` Move-only key structs (`MlKem768KeyPair`, `MlKem768Encap`), branchless division-free Barrett reduction and `Compress_{1,4,10}`, in-place `&mut [Int16]` NTT/InvNTT, FIPS 203 §7.2 encapsulation modulus validation (`< 3329`) and §7.3 decapsulation hash check (`ct_eq`), constant-time implicit rejection (`ct_eq` + `ct_select_u8`), volatile `zeroize` on intermediate secrets, deterministic KAT entry points (`ml_kem_768_keygen_derand`, `ml_kem_768_encaps_derand`, `ml_kem_768_decaps`), and OS/WASI CSPRNG entry points (`ml_kem_768_keygen`, `ml_kem_768_encaps`) gated by `effects [crypto.random]` and `--allow-random`.
- Registered `std::sha3` and `std::crypto::pqc` in `compiler/driver/src/modules.rs`, added [`examples/pqc_ml_kem_768.velo`](examples/pqc_ml_kem_768.velo) (included in `backend_parity.rs`), and verified bit-for-bit against all 12 official NIST FIPS 202 vectors and official **OpenSSL 3.6.2 / NIST FIPS 203 `ML-KEM-768`** Known-Answer Tests across WASM/WASI and LLVM Native (`O0`/`O1`) in `AT-29a..d` (**134/134** workspace tests passing, 0 Clippy warnings).

---

## `v0.4.0` (Verified — Milestones M17–M21)

### M21 — Self-Hosting Readiness Proof, `v0.4.0` Benchmarks & `v0.4.0` Release (`VELO-SPEC-024`)
- Built a complete pure-VELO mini-compiler & exact-Decimal expression interpreter (`examples/self_host_mini_compiler.velo`) combining all `v0.4.0` capabilities: `std::fs::read_to_string` under `--allow-fs` (with Default-Deny fallback), pure-VELO `std::hash::sha256_hex`, data-oriented UTF-8 `Bytes` lexer, recursive-descent `impl Parser` producing `Box<Expr>` ASTs, `HashSet`/`HashMap` symbol resolution, exact 128-bit base-10 evaluation, and `Arena::reset_zeroize()` + `std::crypto::ct_eq`.
- Bumped workspace & CLI version to **`0.4.0`** (`VELO_ABI_V0_4` `0x0000_0400`), updated `benchmarks/run_benchmarks.py`, and published fresh reproducible `v0.4.0` benchmarks (`benchmarks/RESULTS.md` & `benchmarks/RESULTS.es.md`: #1 overall `6.14 ms` native `/ 3 HALF_EVEN`, `7.62 ms` native decimal ledger, `82.73 ms` native `Int64` loop tied with C/Rust).
- Verified with `AT-28a..c` (WASM vs LLVM Native `O0`/`O1` parity, pure-VELO error diagnostics, `velo --version`/`doctor` `0.4.0`, `velo fmt --check`, and `velo doc` covering all 9 `standard_library/core` modules) and synchronized all bilingual `EN` + `ES` documentation (**130/130** workspace tests passing, 0 Clippy warnings).

### M20 — `VELO SYSTEMS` Profile (`unsafe`, `*const T`/`*mut T`, `Arena`) & Cryptographic Primitives (`zeroize`, `ct_*`) (`VELO-SPEC-023`)
- Added explicit `unsafe { ... }` blocks (statement & value-producing expression) across AST, parser, module linker, monomorphizer, resolver, semantic checker, VELO IR (`InstKind::UnsafeEffectBarrier`), and `compiler/effects` — strictly requiring `effects [sys.unsafe]` (`E0501`) and `--profile systems` (`E0502`).
- Added raw pointer types `*const T` and `*mut T` (`TypeExprKind::RawPtr`, `Type::RawPtr`, `IrType::RawPtr`, `velo doc` + `velo fmt` support), safe creation (`Ptr::null::<T>()`, `Ptr::null_mut::<T>()`, `.as_ptr()`, `.as_mut_ptr()`, `.is_null()`, `.as_const()`), and `unsafe`-only operations (`.read()`, `.write()`, `.offset()`, `.add()`, `.sub()` rejecting calls outside `unsafe { ... }` with `E0503`, `*const T` writes with `E0401`, and `*const &T` with `E0312`).
- Added explicit deterministic **`Arena`** bump allocator (`Arena::new`, `.capacity()`, `.used()`, `.remaining()`, `.alloc_bytes(size, align) -> Result<&mut [UInt8], Error>`, `.alloc_raw(size, align)`, O(1) `.reset()`, and `.reset_zeroize()`) with `AbiStatus::OutOfMemory (15)` / `InvalidFormat (5)` errors and CFG/NLL borrow provenance (`E0403` on reset while slice live, `E0404` on dangling return, `E0402` on use-after-move); also refined `ResultUnwrapErr`/`MakeErr` provenance in `compiler/ownership` so `?` on `Result<&mut [UInt8], Error>` never triggers false `E0404`.
- Extended `std::crypto` (`standard_library/core/crypto.velo`) with volatile `zeroize(&mut [UInt8])` (`write_volatile` + `compiler_fence(SeqCst)` in `runtime/ffi`, immune to LLVM `-O2` DSE), branchless `ct_eq(&[UInt8], &[UInt8])`, and `ct_select_u8` / `ct_select_i16` / `ct_select_u32` (direct foundation for post-quantum `std::crypto::pqc`), backed by `compiler/codegen/src/wasm_m20_runtime.rs` (zero extra WASI imports) and `VELO_ABI_V0_4` in `runtime/ffi`.
- Verified with `AT-27a..d`, `examples/systems_arena_and_crypto.velo`, `velo fmt --check`, and bit-for-bit WASM vs LLVM Native parity at `O0` and `O1` (**127/127** workspace tests passing, 0 Clippy warnings).

### M19 — Real OS/WASI I/O (`std::fs`, `std::io`, `std::env`, `std::process`) & OS CSPRNG (`std::crypto`) under Default Deny (`VELO-SPEC-022`)
- Added five pure-VELO standard library facades embedded in the compiler (`standard_library/core/{fs,io,env,process,crypto}.velo`): `std::fs` (`read_bytes`, `read_to_string`, `write_bytes`, `write_string`, `exists`), `std::io` (`eprint`, `read_line`), `std::env` (`args`, `var`), `std::process` (`exit`), and `std::crypto` (`random_bytes`, CSPRNG foundation for post-quantum `std::crypto::pqc`).
- Enforced strict compile-time Default-Deny effects across `compiler/effects` (`fs.read`, `fs.write`, `io.stderr`, `io.stdin`, `env.read`, `process.exit`, `crypto.random` → `E0501`, subsumed by parent effects `fs`/`io`/`env`/`process`/`crypto`) and `W0101` on unhandled `Result`s.
- Implemented modular WASI Preview 1 lowering (`compiler/codegen/src/wasm_m19_runtime.rs`) emitting extra WASI imports (`fd_read`, `fd_close`, `fd_prestat_*`, `path_open`, `args_*`, `environ_*`, `random_get`) ONLY when used so pure web/Node.js `.wasm` modules remain compatible with minimal shims.
- Implemented native `VELO_ABI_V0_4` runtime functions (`runtime/ffi`) with zero third-party crates, canonical anti-traversal FS sandboxing, and native OS CSPRNG (`arc4random_buf` on macOS/BSD, `/dev/urandom` fallback on Linux/Unix).
- Added Default-Deny runtime capability flags to `velo run` and `velo-driver` (`RunCapabilities`): `--allow-fs <dir>` (repeatable), `--allow-env[=<KEY>]`, `--env <KEY=VAL>`, `--allow-random`, and `-- <args...>` — denying host FS, env/args, and CSPRNG with `AbiStatus::PermissionDenied (14)` by default in BOTH WASM and LLVM Native while hiding internal `__VELO_*` variables.
- Verified with `AT-26a..d`, `examples/os_io_and_csprng.velo`, `velo fmt --check` on all new `std::*` modules, and bit-for-bit WASM vs LLVM Native parity on `stdout`, `stderr`, and exit status at `O0` and `O1` (**123/123** workspace tests passing, 0 Clippy warnings).

### M18 — Controlled Heap (`Box<T>`), Safe Recursive ADTs, Mutable Slices `&mut [T]` & Deterministic `HashSet<T>` (`VELO-SPEC-021`)
- Added owned single-pointer heap allocation **`Box<T>`** (`Box::new`, `.as_ref()`, `.as_mut()`, `.set()`, `.into_inner()`, `*b` on `Copy` types) across types, resolver, monomorphizer, semantic checker, VELO IR + verifier, WASM (4-byte linear-memory pointer), and LLVM Native (8-byte `ptr` via `velo_abi_v0_3_alloc`).
- Enabled safe recursive `enum` ASTs (e.g., `enum Expr { Lit(Decimal), Add(Box<Expr>, Box<Expr>) }`) and `struct` linked lists (`Option<Box<Node>>`) while preserving `E0311` on direct inline recursion and `E0312` on `Box<&T>`; added transparent `&T`/`&mut T` expression receiver handling in IR so `b.as_mut().method()` mutates heap structs in-place.
- Added zero-copy bounds-checked mutable slices **`&mut [T]`** (`TypeExprKind::MutSlice`, `v.as_mut_slice()`, `v.slice_mut(a, b)`, `ms[a..b]`, `ms[i] = val`, `ms.swap(i, j)`, `v.swap(i, j)`, `ms.as_slice()`, `for x in ms`, and `velo fmt` / `velo doc` support) trapping deterministically with `AbiStatus::IndexOutOfBounds (9)` and checked by CFG/NLL transitive borrow provenance (`E0401`/`E0402`/`E0403`/`E0404`).
- Added deterministic insertion-ordered **`HashSet<T>`** (`HashSet::<T>::new()`, `.insert() -> Bool`, `.contains() -> Bool`, `.remove() -> Bool`, `.len()`, `.is_empty()`, `.to_vec()`, `for item in &s` / `for item in s`) across `String`, all 8 integer widths, `Bool`, and canonical `Decimal` (`1.0 == 1.00`), lowered cleanly to `IrType::HashMap(T, Unit)` with zero hash-engine duplication (`E0313` on invalid elements like `Float64`).
- Verified with `AT-25a..d`, `examples/box_slices_and_hashset.velo`, `velo fmt --check`, and bit-for-bit WASM vs LLVM Native parity at `O0` and `O1` (**119/119** workspace tests passing, 0 Clippy warnings).

### M17 — Fixed-Width Integers (`Int8..UInt64`), Bitwise Ops, `Bytes`/UTF-8 & Pure-VELO `std::hash` (`VELO-ADR-008`, `VELO-SPEC-020`)
- Evolved runtime ABI additively to **`VELO_ABI_V0_4` (`0x0000_0400`)** and `VELO IR v0.4.0`, preserving `AbiStatus 0..=12` and reserving `NotFound = 13`, `PermissionDenied = 14`, `OutOfMemory = 15`, `ProcessFailed = 16`, and `InvalidUtf8 = 17`.
- Added bitwise tokens (`^`, `~`, `<<`, `>>`), Pratt precedence binding bitwise ops tighter than comparisons, `>>` splitting in nested generic type lists (`Vec<Vec<UInt8>>`), and canonical `velo-fmt` support for bitwise operators and unary `~`/`&`/`|`.
- Implemented all 8 fixed-width integer types (`Int8..Int64`, `UInt8..UInt64`) across semantic, IR + verifier, exact width-guarded optimizer, WASM (1/2/4/8-byte loads/stores + canonical `i64` SSA + checked overflow), and LLVM Native (`i8`/`i16`/`i32`/`i64` + `@llvm.{s,u}{add,sub,mul}.with.overflow`), including signed minimum literals (`-128i8`, etc.), unsigned `print` (`UInt64::MAX`), and `HashMap` integer keys of any width.
- Added explicit zero-silent-loss integer conversions (`Dst::from_<src>` lossless widening, `Dst::try_from_<src> -> Result<Dst, Error>` range-checked, `.wrapping_to_<dst>()` explicit modular truncation) plus `.wrapping_add/sub/mul` and `.rotate_left/right`.
- Added contiguous 1-byte `Bytes` (`Vec<UInt8>`), `Bytes::new()`, `String::as_bytes()`, O(1) `String::byte_at()`, strict RFC 3629 `String::from_utf8()` (`AbiStatus::InvalidUtf8 = 17`), and pure-VELO `standard_library/core/hash.velo` (`std::hash`: FIPS 180-4 SHA-256 `sha256_bytes`, `sha256_hex`, `bytes_to_hex`).
- Verified with `AT-24a..d`, `examples/bytes_and_sha256.velo`, official NIST SHA-256 test vectors, and bit-for-bit WASM vs LLVM Native parity at `O0` and `O1` (**115/115** workspace tests passing, 0 Clippy warnings).

---

## `v0.3.0` (Verified — Milestones M12–M16)

### M16 — Level-2 Universal Interop (`VeloDecimal` 128-bit, `#[repr(C)]`), `velo doc` & `v0.3.0` Release (`VELO-SPEC-019`)
- Added `TokenKind::Hash` (`#`), `#[repr(C)]` struct attribute parsing & formatting (`velo-fmt`), and strict Level-2 FFI boundary verification (`E0602` across parser, monomorphizer, and semantic post-pass) permitting 128-bit `Decimal` (`VeloDecimal`) and non-empty, non-generic flat `#[repr(C)]` structs (including nested `#[repr(C)]` structs) across `extern "C"`.
- Implemented portable Level-2 C-ABI lowering in LLVM Native (`const T*` params and trailing `T* out` return slots for `VeloDecimal` and `#[repr(C)]` structs, keeping Level-1 scalars direct-by-value) and exported `__velo_alloc` in WebAssembly modules.
- Upgraded `--emit-c-header` to emit `VeloDecimal` + `velo_dec_from_parts`, topologically ordered `#[repr(C)]` `typedef struct` declarations, and exact C99/C++11 signatures; upgraded `--emit-web-bindings` to emit TypeScript interfaces, `BigInt`-exact 128-bit decimal codecs (zero `Number`/`Float64`), and safe typed struct marshaling via `__velo_alloc`.
- Added documentation generator subcommand **`velo doc [file.velo|dir] [-o <out.md>]`** (`compiler/cli/src/docgen.rs`) extracting `///` doc comments, `#[repr(C)]`, generics/bounds, enum variants, `extern "C"`, `impl` methods, and `effects [...]`.
- Bumped workspace & CLI version to **`0.3.0`**, added `examples/interop/level2_exports.velo`, `c_level2_helper.c`, and `c_level2_calls.velo`, published reproducible `v0.3.0` benchmarks (`benchmarks/RESULTS.md` & `RESULTS.es.md`), and verified live C99 (`-std=c99 -Wall -Wextra -Werror`) and Node.js v24 roundtrips in `AT-23a..d` (**111/111** workspace tests passing, 0 Clippy warnings).

### M15 — Structured Concurrency (`TaskGroup<T>`, `CancelToken`, `TaskReport<T>`, `fail_fast`) (`VELO-SPEC-018`)
- Added modular `#![no_std]` zero-`unsafe` Task Runtime crate **`runtime/task`** (`velo-rt-task`) defining `TaskPolicy::{FailFast, CollectAll}`, `TaskState`, and `TaskGroupState` (25 workspace crates, 0 third-party dependencies).
- Added built-in structured concurrency types `CancelToken` (`is_cancelled()`, `check() -> Result<Unit, Error>`), `TaskGroup<T>` (`new()` defaulting to `fail_fast`, `collect_all()`, `spawn`, `spawn_with_cleanup`, `cancel`, `len`, and ownership-consuming `run()`), and `TaskReport<T>` (`is_ok`, `is_err`, `results`, `primary_error`, `secondary_errors`, `completed_count`, `cancelled_count`, `cleanup_count`, `policy_name`).
- Added explicit `Error` status constructors and comparison (`Error::from_code(i64)`, `Error::task_cancelled()`, `Error::task_failed()`, `.code() -> Int64`, `==` / `!=`).
- Enforced Default-Deny **`concurrency.task`** effect directly and transitively in `compiler/effects` (`E0501`, covered by parent `effects [concurrency]`), plus mutability (`E0401`), move-after-`run` (`E0402`), ref-run rejection (`E0301`), and mandatory `Result` handling (`W0101`).
- Lowered `TaskGroup<T>::run()` into a deterministic structured CFG across arbitrary payload types `T` with `CancelToken` primitives in both WASM/WASI and LLVM Native.
- Verified with `velo-rt-task` unit tests, `AT-22a..d`, `examples/structured_concurrency.velo`, and bit-for-bit WASM vs LLVM Native parity at `O0` and `O1` (**107/107** workspace tests passing, 0 Clippy warnings).

### M14 — Deterministic `HashMap<K, V>`, `String` Primitives, Safe Parsing, and `std::text` (`VELO-SPEC-017`)
- Added built-in deterministic insertion-ordered `HashMap<K, V>` (`HashMap::<K, V>::new()`, `HashMap::new()`, `.insert()`, `.get()`, `.contains_key()`, `.remove()`, `.len()`, `.is_empty()`, `.keys()`, `.values()`) across types, resolver, monomorphizer, semantic checker (`E0313` for unsupported key types), VELO IR + verifier, WASM runtime (`wasm_m14_runtime.rs`), and LLVM `VELO_ABI_V0_3` runtime (`runtime/ffi`).
- Implemented identical 64-bit FNV-1a hashing and equality in both backends over `String`, `Int64`, `Bool`, and canonical normalized `Decimal` keys (so `1.0` and `1.00` address the exact same slot), with geometric compaction rehashing preserving strict insertion order.
- Added deterministic `String` primitives (`.trim()`, `.starts_with()`, `.ends_with()`, `.to_upper()`, `.to_lower()`, `.split()`) borrowing operands without moving, plus strict explicit `Decimal::parse(s)` and `Int64::parse(s)` returning `Result<T, Error>` with `AbiStatus::InvalidFormat (5)` and `AbiStatus::Overflow (1)`.
- Added pure-VELO `standard_library/core/text.velo` (`std::text`: `parse_decimal`, `parse_i64`, `is_blank`, `normalize_code`, `join`, `split_csv_line`, `parse_decimal_csv`).
- Hardened CFG NLL liveness (`compiler/ownership/src/lib.rs`) to track `Borrow`/`BorrowField` reads of reference locals (closing an `E0403` borrow-conflict gap on method calls over `&HashMap`/`&Vec`).
- Verified with `AT-21a..d`, `examples/hashmap_and_text.velo`, and bit-for-bit WASM vs LLVM Native parity at `O0` and `O1` (**101/101** workspace tests passing, 0 Clippy warnings).

### M13 — First-Class Functions, Capturing Closures, Combinators, and Safe Slices `&[T]` (`VELO-SPEC-016`)
- Added `TokenKind::Pipe` (`|`), immutable slice types `&[T]`, function value types `fn(P1, ...) -> R`, range slicing `v[a..b]` / `s[a..b]`, and closure literals (`|x| ...`, `|a: T, b: U| -> R { ... }`, `|| ...`) across lexer, parser, module linker, monomorphizer, resolver (tracking free captures including nested closures), and semantic checker.
- Implemented safe immutable slices (`&[T]`, `v.as_slice()`, `.len()`, `.is_empty()`, `.get()`, `s[i]`, `s[a..b]`, `for x in s`) with mandatory bounds checks trapping deterministically with `AbiStatus::IndexOutOfBounds (9)` in both backends and CFG/NLL borrow provenance (`E0403` on conflicting mutation, `E0404` on dangling return).
- Implemented uniform fat-closure values (`fn_ref + env_ptr`) for both named functions (via cached thunks) and by-value capturing closures, enforcing Move capture ownership (`E0402`), forbidding reference/slice captures (`E0312`), and enforcing Default-Deny closure purity (`E0501`).
- Implemented `.map()`, `.filter()`, and `.fold()` functional combinators over both `Vec<T>` and `&[T]` (preserving Move safety and strict left-to-right evaluation).
- Extended WebAssembly binary encoder (`wasm_bin.rs`) with Table (Section 4), Element (Section 9), and `call_indirect`; extended LLVM backend with `%VeloSlice`, `%VeloFn`, and additive `VELO_ABI_V0_3` runtime helpers (`velo_abi_v0_3_alloc`, `velo_abi_v0_3_vec_data_ptr`, `velo_abi_v0_3_slice_check_bounds`, `velo_abi_v0_3_slice_elem_ptr`); updated `velo-fmt` for closures and slices.
- Verified with `AT-20a..d`, `examples/closures_and_slices.velo`, and bit-for-bit WASM vs LLVM Native parity at `O0` and `O1` (**97/97** workspace tests passing, 0 Clippy warnings).

### M12 — Monomorphized Generics, `trait` / `impl Trait for Type`, Trait Bounds, and `VELO_ABI_V0_3` (`VELO-ADR-007`, `VELO-SPEC-015`)
- Evolved runtime ABI additively to **`VELO_ABI_V0_3` (`0x0000_0300`)** and `VELO IR v0.3.0`, reserving `AbiStatus::TaskCancelled = 11` and `AbiStatus::TaskFailed = 12` while preserving `0..=10`.
- Added nominal `trait` declarations, `impl Trait for Type` (supporting structs, enums, built-in types such as `Decimal`, and conditional generic impls `impl<T: Trait> Trait for Wrapper<T>`), with static contract validation: missing method (`E0320`), signature/receiver/effect mismatch or unknown method (`E0321`), and duplicate impl (`E0322`).
- Implemented deterministic compile-time monomorphization (`compiler/driver/src/monomorph.rs`) for generic `struct`, `enum`, `fn`, and `impl` blocks with local type-argument inference (`E0324`), explicit turbofish (`::<T>`), trait-bound checking (`E0323`), bounded depth (`E0325`), and multi-file module rewriting.
- Added explicit `*expr` dereferencing for references to `Copy` types (rejecting moves out of non-Copy references with `E0402`) and updated `velo-fmt` for generic parameter lists and unary `*`.
- Replaced machine-specific tool paths in benchmark and test scripts with portable `PATH` / `$HOME` discovery.
- Verified with `AT-19a..d`, `examples/generics_and_traits.velo`, and bit-for-bit WASM vs LLVM Native parity at `O0` and `O1` (**92/92** workspace tests passing, 0 Clippy warnings).

---

## `v0.2.0` (Verified — Milestones M7–M11)

### M11 — Level-1 Universal Interop (`extern "C"`, `--emit-c-header`, `--emit-web-bindings`) & `v0.2.0` Release (`VELO-SPEC-014`)
- Added bidirectional `extern "C" { ... }` imports and unmangled `pub extern "C" fn ...` exports across lexer, parser, module linker, resolver, semantic checker, IR, WASM (`"env"` host imports), and LLVM Native (`@symbol`, omitting `@main` for pure `.o` libraries).
- Enforced strict Level-1 FFI boundary contracts: unsupported ABIs emit `E0601`; non-FFI-safe types crossing `extern "C"` emit `E0602` (permitting `Int64`, `Float64`, `Bool` as `velo_bool_t`/`int32_t`, and `Unit`/`void`).
- Enforced Default-Deny `ffi.unsafe` effect on `extern "C"` calls (`E0501`) gated exclusively to `--profile systems` (`E0502`), and enabled `unsafe` as a valid hierarchical effect path segment in the parser.
- Added `--emit-c-header <path.h>` (C99/C++11 header with include guards and `VELO_ABI_VERSION`), `--emit-web-bindings <path>` (zero-dependency ES Module `.mjs` + TypeScript `.d.ts`), repeatable `--link <file.c|o|a>`, and relocatable `.o` output on `--target native`.
- Bumped workspace & CLI version to **`0.2.0`**, added `examples/interop/` (`c_helper.c`, `c_calls.velo`, `velo_exports.velo`), verified live C99 (`-std=c99 -Wall -Wextra -Werror`) and Node.js v24 roundtrips in `AT-18a..c`, and published reproducible `v0.2.0` benchmarks (**87/87** workspace tests passing, 0 Clippy warnings).

### M10 — Safe Collections (`Vec<T>`), `for` Loops, Dynamic `String`, `Percentage`, `DynamicMoney`, and `runtime/memory` (`VELO-SPEC-013`)
- Added safe dynamic `Vec<T>` (`[a, b, c]`, `[]`, `Vec::<T>::new()`, `.push()`, `.pop()`, `.get()`, `.len()`, `.is_empty()`) with mandatory bounds-checked `v[i]` and `v[i] = x` trapping deterministically with `AbiStatus::IndexOutOfBounds (9)` in both WASM and LLVM Native.
- Enforced Move ownership (`E0402`), strict mutability (`E0401`), and iterator-invalidation protection (`E0403` when mutating a vector during `for x in xs`) across primitives, structs, strings, and `DynamicMoney` elements.
- Added `for i in start..end` half-open range loops and `for item in collection` iteration with full `break` and `continue` support, plus canonical `velo fmt` support for `..`, `[...]`, and `v[i]`.
- Added dynamic `String` operations (`+` concatenation borrowing operands without moving, `.len()`, `.is_empty()`, `.contains()`).
- Added exact `Percentage` (`Percentage::new`, `.value()`, `.as_ratio()`, `.of(amount, scale, mode)`) and runtime-currency-checked `DynamicMoney` (`DynamicMoney::new`, `.currency()`, `.amount()`, `.add()`, `.sub()` returning `Err` with `AbiStatus::CurrencyMismatch (6)` on mismatch).
- Implemented `#![no_std]` zero-`unsafe` `runtime/memory` (`BumpArena<'a>`, `AllocError`, geometric `next_capacity`) and additive `VELO_ABI_V0_2` C-ABI vector/string primitives in `velo-rt-ffi`.
- Verified with `AT-17a..d`, `examples/collections_and_for.velo`, and bit-for-bit WASM vs LLVM Native parity at `O0` and `O1` (84/84 workspace tests passing, 0 Clippy warnings).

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
