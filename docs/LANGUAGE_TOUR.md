# VELO Language Tour (`v0.2.0-dev` — Verified through M9)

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
import std::math { abs_dec, clamp_dec }
import std::finance as fin
import billing::pricing { gross_usd }
```

- Declarations without `pub` are strictly private (`E0206`). Cyclic imports are rejected with `E0205`.

---

## 5. Ownership, Borrowing (NLL), `Result<T, E>`, and Default-Deny Effects

- **Immutability by default:** `let` is immutable (`E0401`); use `let mut` for mutation.
- **Move vs Copy:** Composites are `Copy` iff all fields are `Copy`. Structs/enums containing `String` move on transfer (`E0402`); borrow via `&x` or `&mut x` (checked by CFG NLL exclusivity `E0403` and dangling-return protection `E0404`).
- **Mandatory `Result` handling:** Ignoring a `Result` emits `W0101` (or error in `--profile pro` / `--deny unused-result`). Handle via `?`, `match`, `.unwrap()`, or explicitly discard with `discard(expr)` / `.discard()`.
- **Default-Deny Effects:** Side effects (such as `effects [io.stdout]`) must be declared explicitly and propagate transitively across functions, methods, and modules (`E0501`).
