<p align="center">
  <img src="assets/velo-logo.jpg" alt="VELO Programming Language Logo" width="200" />
</p>

# VELO Language Tour — Versatile Engineering Language & Operations (`v0.9.0`)

> 🌐 **Language / Idioma:** **English** | [Español (`LANGUAGE_TOUR.es.md`)](LANGUAGE_TOUR.es.md)

Every snippet below compiles and executes identically on both **WebAssembly/WASI** and **LLVM Native (`--target native`)**.

---

## 1. Exact Base-10 Financial Decimals (Default)

Decimal literals are **never** converted to binary `Float64`. Direct `/` on decimals is a compile-time error (`E0305`); use `.div_exact(rhs)` or `.div_round(rhs, scale, mode)`.

```velo
fn main() -> Result<Unit, Error> effects [io.stdout] {
    let a = 0.1
    let b = 0.2
    let c = a + b
    assert(c == 0.3)

    let cuota = 1.0.div_round(3.0, 2, RoundingMode::HALF_EVEN)?
    assert(cuota == 0.33)
    print(cuota)
    return Ok(())
}
```

### Statically Checked Currency Types (`Money<C>` and `Rate<From, To>`)

Mixing `Money<USD>` and `Money<EUR>` is rejected at compile time (`E0306`):

```velo
let usd = Money::<USD>::new(100.00)
let fx = Rate::<USD, PEN>::new(3.75)
let pen = usd.convert(fx, 2, RoundingMode::HALF_EVEN)?
```

---

## 2. Nominal Structs, `impl` Blocks, and Tuples (`VELO-SPEC-010`)

- Structs and tuples have **flat inline value semantics** (copying a struct never aliases mutations).
- Methods support associated functions (`Self::new`), `self`, `&self`, and in-place mutation via `&mut self` (requires `let mut` or `&mut`, otherwise `E0401`).

```velo
struct Account {
    owner: String,
    balance: Money<USD>,
}

impl Account {
    fn open(owner: String, initial: Decimal) -> Self {
        return Self { owner, balance: Money::<USD>::new(initial) }
    }

    fn deposit(&mut self, amt: Money<USD>) -> Unit {
        self.balance = self.balance + amt
    }

    fn pair(&self) -> (Money<USD>, Int64) {
        return (self.balance, 1)
    }
}
```

---

## 3. Algebraic Enums (ADTs), `Option<T>`, and Exhaustive `match` (`VELO-SPEC-011`)

- Every `match` is **statically checked for exhaustiveness** (`E0310`) and unreachable arms (`W0102`).
- `Option<T>` provides `Some(v)`, `None`, `.is_some()`, `.is_none()`, `.unwrap()` (deterministic trap `AbiStatus::UnwrapNone`), and `.unwrap_or(default)`.
- `==` and `!=` on `String` compare exact UTF-8 bytes and borrow operands without moving them.

```velo
enum PaymentStatus {
    Pending,
    Settled(Money<USD>),
    Split(Money<USD>, Money<USD>),
    Failed(String),
}

impl PaymentStatus {
    fn total_settled(&self) -> Option<Money<USD>> {
        return match self {
            PaymentStatus::Pending => None,
            PaymentStatus::Settled(amt) => Some(amt),
            PaymentStatus::Split(a, b) => Some(a + b),
            PaymentStatus::Failed(_) => None,
        }
    }
}
```

---

## 4. Multi-File Modules, Visibility `pub`, and `std::core` (`VELO-SPEC-012`)

- Selective, qualified, and aliased imports:

```velo
import std::math { abs, clamp }
import std::finance as fin
import billing::pricing { gross_usd }
```

- `n.to_string()` turns integers, `Decimal` and `Bool` into text. `std::math` and `std::random` cover square roots, powers, averages, trigonometry ([`examples/trigonometry.velo`](../examples/trigonometry.velo)), dice and shuffling (`VELO-SPEC-043`, [`examples/random_and_text.velo`](../examples/random_and_text.velo)).
- Declarations without `pub` are strictly private (`E0206`). Cyclic imports are rejected with `E0205`.

---

## 5. Safe Collections (`Vec<T>`), `for` Loops, Dynamic `String`, `Percentage`, and `DynamicMoney` (`VELO-SPEC-013`)

- **`Vec<T>` with mandatory bounds checking:** Create with `[a, b, c]` or `Vec::<T>::new()`, mutate with `.push(v)`, `.pop()`, `v[i] = x` (requires `let mut` / `&mut`), or inspect safely with `.get(i) -> Option<T>`. Out-of-bounds `v[i]` traps deterministically with `AbiStatus::IndexOutOfBounds (9)` on both WASM and LLVM Native.
- **`for` loops & iterator-invalidation safety:** Supports `for i in start..end` (half-open `[start, end)`) and `for item in col` / `for item in &col`. Mutating `col` inside `for item in col` is statically rejected (`E0403`).
- **Dynamic `String`, `Percentage`, and `DynamicMoney`:**

```velo
let mut prices = [19.99, 5.50]
prices.push(4.51)

let mut subtotal = 0.00
for p in &prices {
    subtotal = subtotal + p
}

let code = "INV-" + "2026"
assert(code.len() == 8 && code.contains("2026"))

let vat = Percentage::new(18.0)
let tax = vat.of(subtotal, 2, RoundingMode::HALF_EVEN)?

let net = DynamicMoney::new("USD", subtotal)
let gross = net.add(DynamicMoney::new("USD", tax))?
// Cross-currency addition returns Err (AbiStatus::CurrencyMismatch)
assert(gross.add(DynamicMoney::new("EUR", 1.00)).is_err())
```

---

## 6. Level-1 & Level-2 Interoperability: `extern "C"`, `#[repr(C)]`, `VeloDecimal`, C Headers & Web Bindings (`VELO-SPEC-014`, `VELO-SPEC-019`)

- **Strict Boundaries (`E0601`/`E0602`):** `extern "C"` boundaries accept Level-1 scalars (`Int64`, `Float64`, `Bool`, `Unit`) and Level-2 exact 128-bit **`Decimal` (`VeloDecimal`)** + flat non-generic **`#[repr(C)]` structs**. Non-FFI-safe types (`String`, `Vec<T>`, `HashMap<K, V>`, `Result`, non-`#[repr(C)]` structs, empty or generic `#[repr(C)]` structs) are rejected at compile time with `E0602`.
- **Default-Deny FFI Capability (`E0501`/`E0502`):** Calling imported `extern "C"` functions requires `effects [ffi.unsafe]` and compiling with `--profile systems`.
- **Exporting `#[repr(C)]` structs and 128-bit exact `Decimal` to C99 and Web/JS (`--emit-c-header` / `--emit-web-bindings`):**

```velo
/// A single invoice line laid out with C-compatible ABI fields.
#[repr(C)]
pub struct InvoiceLine {
    pub unit_price: Decimal,
    pub quantity: Int64,
    pub taxable: Bool,
}

#[repr(C)]
pub struct InvoiceTotals {
    pub net: Decimal,
    pub tax: Decimal,
    pub gross: Decimal,
}

pub extern "C" fn velo_price_line(line: InvoiceLine, tax_rate: Decimal) -> InvoiceTotals {
    let net = line.unit_price * Decimal::from_i64(line.quantity)
    let tax = if line.taxable { (net * tax_rate).round(2, RoundingMode::HALF_EVEN).unwrap() } else { 0.00 }
    return InvoiceTotals { net, tax, gross: net + tax }
}
```

---

## 7. Monomorphized Generics, `trait` / `impl Trait for Type`, and Trait Bounds (`VELO-SPEC-015`)

- **Zero-overhead compile-time monomorphization:** Generic `struct`, `enum`, `fn`, and `impl` blocks specialize into concrete inline types before IR lowering (preserving structural Copy/Move ownership, exact 128-bit base-10 decimals, and exhaustive `match`).
- **Traits & conditional generic impls:** Declare nominal `trait` contracts, implement them for user structs/enums or built-in core types (`Decimal`, `Int64`), and constrain type parameters with `+`-separated bounds (`T: Valued + Labelled`). Missing/mismatched trait implementations fail statically (`E0320`–`E0323`).

```velo
trait Valued {
    fn value(&self) -> Decimal
}

impl Valued for Decimal {
    fn value(&self) -> Decimal {
        return *self
    }
}

struct Boxed<T> { inner: T }

impl<T: Valued> Valued for Boxed<T> {
    fn value(&self) -> Decimal {
        return self.inner.value()
    }
}

fn sum_values<T: Valued, U: Valued>(a: &T, b: &U) -> Decimal {
    return a.value() + b.value()
}
```

---

## 8. First-Class Functions, Capturing Closures, Combinators & Safe Slices (`VELO-SPEC-016`)

- **Uniform function values (`fn(P1, ...) -> R`):** Pass named functions or by-value capturing closures (`|x| ...`, `|| ...`) as arguments, store them in variables, or return them from higher-order functions. Closures move non-`Copy` captures (`E0402`), forbid capturing references/slices (`E0312`), and are pure by default (`E0501`).
- **Bounds-checked immutable slices (`&[T]`):** Slice vectors (`v[1..4]`, `v.as_slice()`) and sub-slice (`s[0..2]`) without copying elements; out-of-bounds ranges or indices trap deterministically with `AbiStatus::IndexOutOfBounds (9)`, and NLL borrow provenance prevents mutating the backing `Vec` while a slice is live (`E0403`) or returning a dangling slice (`E0404`).
- **Functional combinators:** Chain `.filter()`, `.map()`, and `.fold()` over both `Vec<T>` and `&[T]` with left-to-right determinism.
- **Several cores in native code (`VELO-SPEC-049`):** `.map()` and `.filter()` share large work among the cores, with the same result. `VELO_THREADS=n` sets the maximum number of threads.

```velo
fn make_tax_multiplier(rate: Decimal) -> fn(Decimal) -> Decimal {
    return |net: Decimal| -> Decimal { return net * (1.00 + rate) }
}

let add_vat = make_tax_multiplier(0.18)
let prices = [100.00, 50.00, 200.00, 25.00]
let window: &[Decimal] = prices[1..3]
let total = window.filter(|p| p >= 50.00).map(add_vat).fold(0.00, |acc, x| acc + x)
assert(total == 295.0000)
```

---

## 9. Deterministic `HashMap<K, V>`, `String` Primitives, Safe Parsing & `std::text` (`VELO-SPEC-017`)

- **Deterministic insertion-ordered `HashMap<K, V>`:** Uses identical 64-bit FNV-1a hashing in WASM and LLVM Native over `String`, `Int64`, `Bool`, and canonical normalized `Decimal` keys (`1.0 == 1.00`), rejecting unsupported keys like `Float64` statically (`E0313`). `.keys()` and `.values()` always preserve exact insertion order across rehashes.
- **Safe explicit parsing & `std::text`:** `Decimal::parse(s)` and `Int64::parse(s)` return `Result<T, Error>` (`AbiStatus::InvalidFormat` / `Overflow`) with zero silent conversions; `std::text` builds pure-VELO helpers (`parse_decimal`, `parse_i64`, `normalize_code`, `join`, `split_csv_line`, `parse_decimal_csv`, `replace`, `index_of`, `substring`, `pad_left`, `format_thousands`…) over `.trim()`, `.to_upper()`, `.to_lower()`, `.starts_with()`, `.ends_with()`, and `.split()`.

```velo
import std::text { parse_decimal, normalize_code, join }

let mut balances = HashMap::<String, Decimal>::new()
let code = normalize_code("  usd  ")
let amt = parse_decimal(" 150.25 ")?
balances.insert(code, amt)
assert(balances.get("USD").unwrap() == 150.25)
assert(join(balances.keys().as_slice(), ", ") == "USD")
```

---

## 10. Structured Concurrency: `TaskGroup<T>`, `CancelToken` & `TaskReport<T>` (`VELO-SPEC-018`)

- **Default `fail_fast` policy:** `TaskGroup::<T>::new()` cancels sibling tasks immediately on the first unrecovered error (`AbiStatus::TaskCancelled = 11`), waits for every registered cleanup hook (`spawn_with_cleanup`), and preserves all secondary sibling/cleanup errors in `TaskReport<T>`.
- **Default-Deny effect (`E0501`):** Creating, spawning into, cancelling, or running a `TaskGroup<T>` requires `effects [concurrency.task]` (or parent `effects [concurrency]`), and `.run()` consumes ownership of the group (`E0402` on reuse). Cancellation never silently rolls back already-completed external effects.
- **Several cores in native code (`VELO-SPEC-049`):** tasks without effects run in parallel when that saves time. The result is the same as with one thread.

```velo
fn run_quotes() -> Result<Decimal, Error> effects [concurrency.task] {
    let mut group = TaskGroup::<Decimal>::new()
    group.spawn_with_cleanup(|tok| {
        tok.check()?
        return Ok(118.00)
    }, || Ok(()))
    let report = group.run()
    let values = report.results()?
    return Ok(values.fold(0.00, |acc, x| acc + x))
}
```

---

## 11. Fixed-Width Integers, Bitwise Ops, `Bytes`/UTF-8 & `std::hash` (`VELO-SPEC-020`)

- **All 8 fixed-width integer types:** `Int8`, `Int16`, `Int32`, `Int64`, `UInt8`, `UInt16`, `UInt32`, `UInt64` with checked overflow (`+`, `-`, `*`, `/`, `%`, `<<`, `>>`), bitwise operators (`&`, `|`, `^`, `~`, `<<`, `>>` binding tighter than comparisons), explicit modular ops (`.wrapping_add/sub/mul`, `.rotate_left/right`), and zero-silent-loss explicit conversions (`Dst::from_<src>`, `Dst::try_from_<src> -> Result<Dst, Error>`, `.wrapping_to_<dst>()`).
- **`Bytes` (`Vec<UInt8>`), strict RFC 3629 UTF-8 & pure-VELO SHA-256:**

```velo
import std::hash { sha256_hex }

let raw: Bytes = "abc".as_bytes()
let text = String::from_utf8(raw)?
assert(sha256_hex(&text) == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
let word: UInt32 = (UInt32::from_u8(0xABu8) << 8) | UInt32::from_u8(0xCDu8)
assert(word.rotate_right(8).wrapping_to_u8() == 0xABu8)
```

---

## 12. Controlled Heap (`Box<T>`), Recursive ADTs, Mutable Slices `&mut [T]` & `HashSet<T>` (`VELO-SPEC-021`)

- **`Box<T>` & safe recursive types:** Single-owner heap indirection (`Box::new`, `.as_ref()`, `.as_mut()`, `.set()`, `.into_inner()`, `*b` on `Copy`, Move semantics `E0402`) breaks infinite inline recursion cycles (`E0311`) cleanly for recursive `enum` ASTs and `struct` linked lists.
- **One owner per collection (`VELO-SPEC-047`):** two variables never share a `Vec`, `HashMap`, `HashSet` or `Box`. Reading an element (`let row = table[0]`) copies nothing; to change it, do it in place (`table[0].push(5)`, `&mut table[0]`) or ask for a copy with `table[0].clone()`. Any other way of sharing it is `E0402` or `E0403`.
- **Mutable slices `&mut [T]`:** Zero-copy bounds-checked mutable views (`v.as_mut_slice()`, `v.slice_mut(a, b)`, `ms[a..b]`, `ms[i] = val`, `ms.swap(i, j)`, `v.swap(i, j)`, `ms.as_slice()`) guarded by CFG/NLL borrow exclusivity (`E0401`/`E0402`/`E0403`/`E0404`) and deterministic `AbiStatus::IndexOutOfBounds (9)` traps.
- **Deterministic `HashSet<T>`:** Insertion-ordered FNV-1a set over `String`, all 8 integer types, `Bool`, and canonical `Decimal` (`1.0 == 1.00`) with `.insert()`, `.contains()`, `.remove()`, `.to_vec()`, and `for` iteration (`E0313` rejects unsupported elements like `Float64`).

```velo
enum Expr {
    Lit(Decimal),
    Add(Box<Expr>, Box<Expr>),
}

fn eval(e: &Expr) -> Decimal {
    match e {
        Expr::Lit(v) => v,
        Expr::Add(a, b) => eval(a.as_ref()) + eval(b.as_ref()),
    }
}

let mut nums: Vec<Int64> = [30, 10, 20]
let mut view = nums.as_mut_slice()
view.swap(0, 1)
view[2] = 25
// After NLL release, `nums` holds [10, 30, 25]

let mut tags = HashSet::<String>::new()
assert(tags.insert("core"))
assert(!tags.insert("core"))
```

---

## 13. Real OS/WASI I/O & Cryptographic Entropy (`VELO-SPEC-022`)

- **Files in parts (`VELO-SPEC-050`):** `fs::open_read(path)?` gives a reader (`read_line`, `read`, `close`); `fs::create(path)?` and `fs::append(path)?` give a writer (`write_line`, `write`, `flush`, `close`). `io::output()` groups what is printed. Call `close()` at the end, or pending data is lost.
- **Standard modules:** `std::fs` (`read_bytes`, `read_to_string`, `write_bytes`, `write_string`, `exists`), `std::io` (`eprint`, `read_line`), `std::env` (`args`, `var`), `std::process` (`exit`), and `std::crypto` (`random_bytes`).
- **Dual-layer Default Deny:** Every operation requires explicit compile-time `effects [...]` (`fs.read`, `fs.write`, `io.stderr`, `io.stdin`, `env.read`, `process.exit`, `crypto.random`, `clock.read` → `E0501`) AND explicit runtime capability flags in `velo run` (`--allow-fs <dir>`, `--allow-env`, `--env K=V`, `--allow-random`, `--allow-clock`, `-- <args>`), returning `AbiStatus::PermissionDenied (14)` otherwise in both WASM/WASI and LLVM Native.
- **Dates (`std::time`):** `Date` handles leap years, month ends and due dates without any permission. `now()` and `today()` read the clock (UTC) and need `clock.read` and `--allow-clock` (`VELO-SPEC-044`, [`examples/due_dates.velo`](../examples/due_dates.velo)).

```velo
import std::fs { write_string, read_to_string }
import std::io { eprint }
import std::env { var }
import std::crypto { random_bytes }

fn main() -> Result<Unit, Error> effects [io.stdout, io.stderr, fs, env.read, crypto.random] {
    eprint("starting secure job")
    write_string("/tmp/note.txt", "VELO 0.1+0.2=0.3")?
    let text = read_to_string("/tmp/note.txt")?
    let app = var("VELO_APP")?
    let entropy = random_bytes(32)?
    assert(entropy.len() == 32)
    print(app + ": " + text)
    return Ok(())
}
```

---

## 14. `VELO SYSTEMS` (`unsafe`, Raw Pointers, `Arena`) & Cryptographic Primitives (`VELO-SPEC-023`)

- **Auditable `unsafe { ... }` blocks:** Require both `effects [sys.unsafe]` (`E0501`) and `--profile systems` (`E0502`). Raw pointer dereference/arithmetic (`.read()`, `.write()`, `.offset()`, `.add()`, `.sub()`) outside `unsafe` is rejected statically with `E0503`.
- **Deterministic `Arena` allocator:** Usable in any profile with O(1) `.reset()` / `.reset_zeroize()` and CFG/NLL borrow provenance (`E0403`/`E0404`, `AbiStatus::OutOfMemory = 15`).
- **Cryptographic primitives (`std::crypto`):** Volatile `zeroize(&mut [UInt8])`, branchless `ct_eq(&[UInt8], &[UInt8])`, and `ct_select_u8` / `ct_select_i16` / `ct_select_u32`.

```velo
import std::crypto { zeroize, ct_eq, ct_select_i16 }

fn systems_demo() -> Result<Unit, Error> effects [sys.unsafe] {
    let mut arena = Arena::new(64)?
    let mut buf = arena.alloc_bytes(16, 8)?
    buf[0] = 0xAAu8
    arena.reset_zeroize()

    let mut xs: Vec<Int64> = [10, 20]
    let p: *mut Int64 = xs.as_mut_ptr()
    let v = unsafe {
        p.add(1).write(42)
        p.add(1).read()
    }
    assert(v == 42)

    let mut secret: Bytes = [1u8, 2u8, 3u8]
    assert(ct_eq(secret.as_slice(), secret.as_slice()))
    assert(ct_select_i16(true, 71i16, 3400i16) == 71i16)
    zeroize(secret.as_mut_slice())
    return Ok(())
}
```

---

## 15. Post-Quantum Cryptography Suite: `std::sha3` (FIPS 202), `std::crypto::aead` (RFC 8439), `std::crypto::pqc` `ML-KEM-768` (FIPS 203) & `std::crypto::pqc_dsa` `ML-DSA-65` (FIPS 204) (`VELO-SPEC-025`–`027`)

- **Pure-VELO NIST FIPS 202 (`std::sha3`):** `sha3_256`, `sha3_512`, `sha3_256_hex`, `sha3_512_hex`, `shake128`, and `shake256` built directly on `Keccak-f[1600]` (`UInt64` + `.rotate_left`).
- **Pure-VELO RFC 8439 AEAD (`std::crypto::aead`):** `chacha20_xor`, `poly1305_mac`, `chacha20_poly1305_encrypt` / `decrypt`, and `chacha20_poly1305_seal` / `open` using branchless 26-bit limb Poly1305, `ct_eq`, `ct_select_u32`, and volatile `zeroize`.
- **Pure-VELO NIST FIPS 203 & `VPQ\x01` Envelopes (`std::crypto::pqc`):** `ML-KEM-768` (`ek` 1,184 B, `dk` 2,400 B, `ciphertext` 1,088 B, `shared_secret` 32 B) plus end-to-end authenticated `pqc_seal` / `pqc_open` envelopes binding header, KEM ciphertext, and AAD via `SHAKE256` + `ChaCha20-Poly1305`, gated by Default-Deny `effects [crypto.random]` (`--allow-random`).
- **Pure-VELO NIST FIPS 204 Digital Signatures (`std::crypto::pqc_dsa`):** `ML-DSA-65` (`pk` 1,952 B, `sk` 4,032 B, `signature` 3,309 B) with domain context separation (`ctx <= 255 B`), deterministic (`ml_dsa_65_sign_deterministic`) and CSPRNG hedged (`ml_dsa_65_sign`) signing, plus constant-time `ml_dsa_65_verify`.

```velo
import std::crypto { zeroize }
import std::crypto::pqc { ml_kem_768_keygen, pqc_seal, pqc_open }
import std::crypto::pqc_dsa { ml_dsa_65_keygen, ml_dsa_65_sign, ml_dsa_65_verify }

fn pqc_signed_and_sealed() -> Result<Unit, Error> effects [io.stdout, crypto.random] {
    let mut recipient = ml_kem_768_keygen()?
    let mut signer = ml_dsa_65_keygen()?
    let payload = "TRANSFER|USD|12500.75|ACC-9001".as_bytes()
    let aad = "tx-2026-0001".as_bytes()
    let ctx = "velo-tx-v1".as_bytes()

    // Sign with ML-DSA-65 (FIPS 204) and seal with ML-KEM-768 + ChaCha20-Poly1305 (FIPS 203 + RFC 8439)
    let sig = ml_dsa_65_sign(signer.sk.as_slice(), payload.as_slice(), ctx.as_slice())?
    let envelope = pqc_seal(recipient.ek.as_slice(), payload.as_slice(), aad.as_slice())?

    let opened = pqc_open(recipient.dk.as_slice(), envelope.as_slice(), aad.as_slice())?
    assert(ml_dsa_65_verify(signer.pk.as_slice(), opened.as_slice(), sig.as_slice(), ctx.as_slice())?)
    print(String::from_utf8(opened)?)

    zeroize(recipient.dk.as_mut_slice())
    zeroize(signer.sk.as_mut_slice())
    return Ok(())
}
```

---

## 16. Ownership, Borrowing (NLL), `Result<T, E>`, and Default-Deny Effects

- **Immutability by default:** `let` is immutable (`E0401`); use `let mut` for mutation.
- **Move vs Copy:** Composites are `Copy` iff all fields are `Copy`. Structs/enums containing `String` move on transfer (`E0402`); borrow via `&x` or `&mut x` (checked by CFG NLL exclusivity `E0403` and dangling-return protection `E0404`).
- **Mandatory `Result` handling:** Ignoring a `Result` emits `W0101` (or error in `--profile pro` / `--deny unused-result`). Handle via `?`, `match`, `.unwrap()`, or explicitly discard with `discard(expr)` / `.discard()`.
- **Default-Deny Effects:** Side effects (such as `effects [io.stdout]`) must be declared explicitly and propagate transitively across functions, methods, and modules (`E0501`).

---

## 17. Self-Hosting Compiler `veloc` Stage 1–Stage 3 (`VELO-SPEC-031`–`VELO-SPEC-036`)

`veloc/` is VELO's 16-module self-hosting compiler written in 100% pure VELO (`span`, `diag`, `token`, `lexer`, `ast`, `parser`, `generics`, `checker`, `ir`, `wasm_bin`, `codegen_rt_col`, `codegen_rt_wasi`, `codegen_rt_sys`, `codegen_rt_task`, `codegen_wasm`, `main`). Stage 1 parses and type/effect-checks VELO programs, Stage 2 lowers to typed SSA/CFG `VELO IR` + `verify_ir` (`E0901`) with integer-only `BigU512`/`Decimal128` WASM codegen (`VELO-SPEC-033`, `VELO-SPEC-034`), Stage 3 Part 1 (`VELO-SPEC-035`) adds monomorphized generics, `trait` & conditional `impl Trait for Type`, first-class `fn(...)` values + capturing closures (`call_indirect`) + `.filter`/`.map`/`.fold`, `Box<T>` with recursive ADTs, and `--profile systems` (`unsafe`, raw pointers, `Arena`, `std::crypto`), and Stage 3 Part 2 (`VELO-SPEC-036`) completes `extern "C"` FFI, cooperative `TaskGroup<T>`/`CancelToken`/`TaskReport<T>` concurrency, and pure-VELO `std::*` loading while sustaining **bit-for-bit fixed-point self-hosting (`veloc2.wasm == veloc3.wasm`)** under Wasmtime:

```zsh
# Built-in exact-decimal, IR verifier & WASM emitter self-check suite
./target/debug/velo run veloc/src/main.velo

# Multi-file static, exact-decimal, mutability & Default-Deny effect check via pure-VELO `veloc`
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- check veloc/src/checker.velo
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- check --deny unused-result examples/decimal_exact.velo

# Stage 2 & Stage 3: emit verified VELO IR, compile apps (including `--profile systems`), and run fixed-point bootstrap (`veloc2.wasm == veloc3.wasm`)
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- emit-ir examples/decimal_exact.velo
./target/debug/velo run --allow-fs . --allow-fs /tmp --allow-env veloc/src/main.velo -- build examples/generics_and_traits.velo -o /tmp/generics.wasm
./target/debug/velo run --allow-fs . --allow-fs /tmp --allow-env veloc/src/main.velo -- build --profile systems examples/systems_arena_and_crypto.velo -o /tmp/systems.wasm
wasmtime /tmp/generics.wasm
```
