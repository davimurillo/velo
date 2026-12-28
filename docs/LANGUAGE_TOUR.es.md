# Recorrido del Lenguaje VELO (`v0.2.0-dev` — Verificado hasta M9)

> 🌐 **Idioma / Language:** [English (`LANGUAGE_TOUR.md`)](LANGUAGE_TOUR.md) | **Español**

Cada fragmento de esta guía compila y ejecuta de forma idéntica tanto en **WebAssembly/WASI** como en **LLVM Nativo (`--target native`)**.

---

## 1. Decimales Financieros Exactos Base-10 (Por Defecto)

Los literales decimales **jamás** pasan por `Float64` binario. El operador `/` directo sobre decimales es error de compilación (`E0305`); usa `.div_exact(rhs)` o `.div_round(rhs, scale, mode)`.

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

### Tipos de Moneda Verificados Estáticamente (`Money<C>` y `Rate<From, To>`)

Combinar `Money<USD>` con `Money<EUR>` se rechaza en tiempo de compilación (`E0306`):

```velo
let usd = Money::<USD>::new(100.00)
let fx = Rate::<USD, PEN>::new(3.75)
let pen = usd.convert(fx, 2, RoundingMode::HALF_EVEN)?
```

---

## 2. Structs Nominales, Bloques `impl` y Tuplas (`VELO-SPEC-010`)

- Structs y tuplas tienen **semántica de valor plana inline** (copiar un struct nunca comparte mutaciones ocultas).
- Los bloques `impl` soportan funciones asociadas (`Self::new`), `self`, `&self` y mutación in-place vía `&mut self` (requiere `let mut` o `&mut`, sino `E0401`).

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

## 3. Enums Algebraicos (ADTs), `Option<T>` y `match` Exhaustivo (`VELO-SPEC-011`)

- Todo `match` verifica **exhaustividad obligatoria** (`E0310`) y detecta brazos inalcanzables (`W0102`).
- `Option<T>` ofrece `Some(v)`, `None`, `.is_some()`, `.is_none()`, `.unwrap()` (trap determinista `AbiStatus::UnwrapNone`) y `.unwrap_or(default)`.
- `==` y `!=` sobre `String` comparan bytes UTF-8 exactos y prestan sus operandos sin moverlos.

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

## 4. Módulos Multi-Archivo, Visibilidad `pub` y `std::core` (`VELO-SPEC-012`)

- Importaciones selectivas, calificadas y con alias:

```velo
import std::math { abs_dec, clamp_dec }
import std::finance as fin
import billing::pricing { gross_usd }
```

- Toda declaración sin `pub` es estrictamente privada (`E0206`). Los ciclos de importación se rechazan con `E0205`.

---

## 5. Ownership, Borrowing (NLL), `Result<T, E>` y Efectos *Default Deny*

- **Inmutabilidad por defecto:** `let` es inmutable (`E0401`); usa `let mut` para mutar.
- **Move vs Copy:** Un tipo compuesto es `Copy` si y solo si todos sus campos son `Copy`. Structs/enums con `String` se mueven al transferirse (`E0402`); préstamos `&x` y `&mut x` se verifican en CFG con NLL (`E0403` exclusividad, `E0404` referencias colgantes).
- **Manejo obligatorio de `Result`:** Descartar un `Result` sin gestionarlo emite `W0101` (o error en `--profile pro` / `--deny unused-result`). Gestiónalo con `?`, `match`, `.unwrap()`, o descártalo explícitamente con `discard(expr)` / `.discard()`.
- **Efectos *Default Deny*:** Los efectos secundarios (como `effects [io.stdout]`) deben declararse explícitamente y se verifican transitivamente entre funciones, métodos y módulos (`E0501`).
