<p align="center">
  <img src="assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="200" />
</p>

# Recorrido del Lenguaje VELO — Lenguaje Versátil de Ingeniería y Operaciones (`v0.9.0`)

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
import std::math { abs, clamp }
import std::finance as fin
import billing::pricing { gross_usd }
```

- `n.to_string()` convierte enteros, `Decimal` y `Bool` en texto. `std::math` y `std::random` cubren raíces, potencias, medias, trigonometría ([`examples/trigonometry.velo`](../examples/trigonometry.velo)), dados y barajado (`VELO-SPEC-043`, [`examples/random_and_text.velo`](../examples/random_and_text.velo)).
- Toda declaración sin `pub` es estrictamente privada (`E0206`). Los ciclos de importación se rechazan con `E0205`.

---

## 5. Colecciones Seguras (`Vec<T>`), Bucles `for`, `String` Dinámico, `Percentage` y `DynamicMoney` (`VELO-SPEC-013`)

- **`Vec<T>` con verificación obligatoria de límites:** Construye con `[a, b, c]` o `Vec::<T>::new()`, muta con `.push(v)`, `.pop()`, `v[i] = x` (requiere `let mut` / `&mut`), o consulta sin trap mediante `.get(i) -> Option<T>`. Cualquier `v[i]` fuera de rango detiene determinísticamente con `AbiStatus::IndexOutOfBounds (9)` en ambos backends (WASM y LLVM Nativo).
- **Bucles `for` y protección contra invalidación de iteradores:** Soporta `for i in start..end` (rango semiabierto `[start, end)`) y `for item in col` / `for item in &col`. Mutar `col` dentro de `for item in col` se rechaza estáticamente (`E0403`).
- **`String` dinámico, `Percentage` y `DynamicMoney`:**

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
// Sumar monedas distintas retorna Err (AbiStatus::CurrencyMismatch)
assert(gross.add(DynamicMoney::new("EUR", 1.00)).is_err())
```

---

## 6. Interoperabilidad Nivel 1 y Nivel 2: `extern "C"`, `#[repr(C)]`, `VeloDecimal`, Headers C y Bindings Web (`VELO-SPEC-014`, `VELO-SPEC-019`)

- **Fronteras Estrictas (`E0601`/`E0602`):** Las fronteras `extern "C"` admiten escalares Nivel 1 (`Int64`, `Float64`, `Bool`, `Unit`) y tipos Nivel 2 **`Decimal` exacto de 128 bits (`VeloDecimal`)** + **structs planos `#[repr(C)]`** no genéricos. Cualquier tipo no FFI-safe (`String`, `Vec<T>`, `HashMap<K, V>`, `Result`, structs sin `#[repr(C)]`, o `#[repr(C)]` vacíos/genéricos) se rechaza en compilación con `E0602`.
- **Capacidad FFI *Default Deny* (`E0501`/`E0502`):** Llamar a funciones importadas vía `extern "C"` exige declarar `effects [ffi.unsafe]` y compilar con `--profile systems`.
- **Exportando structs `#[repr(C)]` y `Decimal` exacto de 128 bits a C99 y Web/JS (`--emit-c-header` / `--emit-web-bindings`):**

```velo
/// Una línea de factura con disposición ABI compatible con C.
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

## 7. Generics Monomorfizados, `trait` / `impl Trait for Type` y Trait Bounds (`VELO-SPEC-015`)

- **Monomorfización determinista sin overhead:** Los bloques genéricos `struct`, `enum`, `fn` e `impl` se especializan en tipos concretos inline antes de bajar a `VELO IR` (preservando Ownership estructural Copy/Move, decimales exactos de 128 bits y `match` exhaustivo).
- **Traits e implementaciones genéricas condicionales:** Declara contratos nominales `trait`, impleméntalos sobre structs/enums o tipos núcleo (`Decimal`, `Int64`), y restringe parámetros de tipo con *bounds* combinables (`T: Valued + Labelled`). Los contratos incumplidos se rechazan estáticamente (`E0320`–`E0323`).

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

## 8. Funciones de Primera Clase, Closures, Combinadores y Slices Seguros (`VELO-SPEC-016`)

- **Valores funcionales uniformes (`fn(P1, ...) -> R`):** Pasa funciones nombradas o *closures* con captura por valor (`|x| ...`, `|| ...`) como argumentos, almacénalos en variables o retórnalos desde funciones de orden superior. Los *closures* mueven capturas no-`Copy` (`E0402`), prohíben capturar referencias o slices (`E0312`) y son puros por defecto (`E0501`).
- **Slices inmutables verificados por límites (`&[T]`):** Extrae vistas (`v[1..4]`, `v.as_slice()`) y sub-slices (`s[0..2]`) sin copiar elementos; cualquier rango o índice fuera de límites dispara determinísticamente `AbiStatus::IndexOutOfBounds (9)`, y la procedencia de préstamos NLL impide mutar el `Vec` subyacente mientras el slice esté vivo (`E0403`) o retornar un slice colgante (`E0404`).
- **Combinadores funcionales:** Encadena `.filter()`, `.map()` y `.fold()` sobre `Vec<T>` y `&[T]` con evaluación determinista izquierda-a-derecha.
- **Varios núcleos en nativo (`VELO-SPEC-049`):** `.map()` y `.filter()` reparten el trabajo grande entre los núcleos, con el mismo resultado. `VELO_THREADS=n` fija el máximo de hilos.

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

## 9. `HashMap<K, V>` Determinista, Primitivas de `String`, Parsing Seguro y `std::text` (`VELO-SPEC-017`)

- **`HashMap<K, V>` determinista en orden de inserción:** Utiliza hash FNV-1a de 64 bits idéntico en WASM y LLVM Nativo sobre claves `String`, `Int64`, `Bool` y `Decimal` canónico (`1.0 == 1.00`), rechazando estáticamente claves no soportadas como `Float64` (`E0313`). `.keys()` y `.values()` preservan siempre el orden exacto de inserción tras rehashes.
- **Parsing explícito seguro y `std::text`:** `Decimal::parse(s)` e `Int64::parse(s)` retornan `Result<T, Error>` (`AbiStatus::InvalidFormat` / `Overflow`) sin conversiones silenciosas; `std::text` provee utilidades en VELO puro (`parse_decimal`, `parse_i64`, `normalize_code`, `join`, `split_csv_line`, `parse_decimal_csv`, `replace`, `index_of`, `substring`, `pad_left`, `format_thousands`…) sobre `.trim()`, `.to_upper()`, `.to_lower()`, `.starts_with()`, `.ends_with()` y `.split()`.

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

## 10. Concurrencia Estructurada: `TaskGroup<T>`, `CancelToken` y `TaskReport<T>` (`VELO-SPEC-018`)

- **Política `fail_fast` por defecto:** `TaskGroup::<T>::new()` cancela tareas hermanas de inmediato ante el primer fallo no recuperado (`AbiStatus::TaskCancelled = 11`), espera obligatoriamente cada *hook* de limpieza (`spawn_with_cleanup`) y preserva todos los errores secundarios en `TaskReport<T>`.
- **Efecto *Default Deny* (`E0501`):** Crear, agregar tareas, cancelar o ejecutar un `TaskGroup<T>` requiere `effects [concurrency.task]` (o `effects [concurrency]`), y `.run()` consume el Ownership del grupo (`E0402` si se reutiliza). La cancelación nunca revierte silenciosamente efectos externos ya ejecutados.
- **Varios núcleos en nativo (`VELO-SPEC-049`):** las tareas sin efectos se ejecutan en paralelo cuando eso ahorra tiempo. El resultado es el mismo que con un solo hilo.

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

## 11. Enteros de Ancho Fijo, Operadores Bit a Bit, `Bytes`/UTF-8 y `std::hash` (`VELO-SPEC-020`)

- **Los 8 tipos enteros de ancho fijo:** `Int8`, `Int16`, `Int32`, `Int64`, `UInt8`, `UInt16`, `UInt32`, `UInt64` con overflow verificado (`+`, `-`, `*`, `/`, `%`, `<<`, `>>`), operadores bit a bit (`&`, `|`, `^`, `~`, `<<`, `>>` con precedencia mayor que las comparaciones), operaciones modulares explícitas (`.wrapping_add/sub/mul`, `.rotate_left/right`) y conversiones explícitas sin pérdida silenciosa (`Dst::from_<src>`, `Dst::try_from_<src> -> Result<Dst, Error>`, `.wrapping_to_<dst>()`).
- **`Bytes` (`Vec<UInt8>`), UTF-8 estricto RFC 3629 y SHA-256 en VELO puro:**

```velo
import std::hash { sha256_hex }

let raw: Bytes = "abc".as_bytes()
let text = String::from_utf8(raw)?
assert(sha256_hex(&text) == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
let word: UInt32 = (UInt32::from_u8(0xABu8) << 8) | UInt32::from_u8(0xCDu8)
assert(word.rotate_right(8).wrapping_to_u8() == 0xABu8)
```

---

## 12. Heap Controlado (`Box<T>`), ADTs Recursivos, Slices Mutables `&mut [T]` y `HashSet<T>` (`VELO-SPEC-021`)

- **`Box<T>` y tipos recursivos seguros:** Propiedad única en heap (`Box::new`, `.as_ref()`, `.as_mut()`, `.set()`, `.into_inner()`, `*b` sobre `Copy`, semántica Move `E0402`) que rompe limpiamente los ciclos de recursión inline (`E0311`) para árboles AST `enum` y listas enlazadas `struct`.
- **Un solo dueño por colección (`VELO-SPEC-047`):** dos variables nunca comparten un `Vec`, `HashMap`, `HashSet` o `Box`. Leer un elemento (`let fila = tabla[0]`) no copia nada; para cambiarlo, hazlo en su sitio (`tabla[0].push(5)`, `&mut tabla[0]`) o pide una copia con `tabla[0].clone()`. Cualquier otra forma de compartirlo es `E0402` o `E0403`.
- **Slices mutables `&mut [T]`:** Vistas mutables cero-copia verificadas por límites (`v.as_mut_slice()`, `v.slice_mut(a, b)`, `ms[a..b]`, `ms[i] = val`, `ms.swap(i, j)`, `v.swap(i, j)`, `ms.as_slice()`) protegidas por exclusividad CFG/NLL (`E0401`/`E0402`/`E0403`/`E0404`) y traps deterministas `AbiStatus::IndexOutOfBounds (9)`.
- **`HashSet<T>` determinista:** Conjunto con orden de inserción preservado y hash FNV-1a sobre `String`, los 8 tipos enteros, `Bool` y `Decimal` canónico (`1.0 == 1.00`) con `.insert()`, `.contains()`, `.remove()`, `.to_vec()` e iteración `for` (`E0313` rechaza tipos no soportados como `Float64`).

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
// Tras la liberación NLL, `nums` contiene [10, 30, 25]

let mut tags = HashSet::<String>::new()
assert(tags.insert("core"))
assert(!tags.insert("core"))
```

---

## 13. E/S Real OS/WASI y Entropía Criptográfica (`VELO-SPEC-022`)

- **Archivos por partes (`VELO-SPEC-050`):** `fs::open_read(path)?` da un lector (`read_line`, `read`, `close`); `fs::create(path)?` y `fs::append(path)?` dan un escritor (`write_line`, `write`, `flush`, `close`). `io::output()` agrupa lo que se imprime. Llama a `close()` al final, o se pierde lo pendiente.
- **Módulos estándar:** `std::fs` (`read_bytes`, `read_to_string`, `write_bytes`, `write_string`, `exists`), `std::io` (`eprint`, `read_line`), `std::env` (`args`, `var`), `std::process` (`exit`) y `std::crypto` (`random_bytes`).
- **Doble barrera *Default Deny*:** Cada operación exige efectos declarados en compilación (`fs.read`, `fs.write`, `io.stderr`, `io.stdin`, `env.read`, `process.exit`, `crypto.random`, `clock.read` → `E0501`) Y capacidades explícitas en `velo run` (`--allow-fs <dir>`, `--allow-env`, `--env K=V`, `--allow-random`, `--allow-clock`, `-- <args>`), retornando `AbiStatus::PermissionDenied (14)` en caso contrario tanto en WASM/WASI como en LLVM Nativo.
- **Fechas (`std::time`):** `Date` resuelve años bisiestos, finales de mes y vencimientos sin ningún permiso. `now()` y `today()` leen el reloj (UTC) y exigen `clock.read` y `--allow-clock` (`VELO-SPEC-044`, [`examples/due_dates.velo`](../examples/due_dates.velo)).

```velo
import std::fs { write_string, read_to_string }
import std::io { eprint }
import std::env { var }
import std::crypto { random_bytes }

fn main() -> Result<Unit, Error> effects [io.stdout, io.stderr, fs, env.read, crypto.random] {
    eprint("iniciando tarea segura")
    write_string("/tmp/nota.txt", "VELO 0.1+0.2=0.3")?
    let text = read_to_string("/tmp/nota.txt")?
    let app = var("VELO_APP")?
    let entropy = random_bytes(32)?
    assert(entropy.len() == 32)
    print(app + ": " + text)
    return Ok(())
}
```

---

## 14. Perfil `VELO SYSTEMS` (`unsafe`, Punteros Crudos, `Arena`) y Primitivas Criptográficas (`VELO-SPEC-023`)

- **Bloques auditables `unsafe { ... }`:** Exigen tanto `effects [sys.unsafe]` (`E0501`) como `--profile systems` (`E0502`). Leer, escribir o desplazar punteros crudos (`.read()`, `.write()`, `.offset()`, `.add()`, `.sub()`) fuera de `unsafe` se rechaza estáticamente con `E0503`.
- **Allocator `Arena` determinista:** Usable en cualquier perfil con `.reset()` / `.reset_zeroize()` en O(1) y procedencia CFG/NLL (`E0403`/`E0404`, `AbiStatus::OutOfMemory = 15`).
- **Primitivas criptográficas (`std::crypto`):** `zeroize(&mut [UInt8])` volátil, `ct_eq(&[UInt8], &[UInt8])` en tiempo constante y `ct_select_u8` / `ct_select_i16` / `ct_select_u32` sin ramas.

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

## 15. Suite de Criptografía Poscuántica: `std::sha3` (FIPS 202), `std::crypto::aead` (RFC 8439), `std::crypto::pqc` `ML-KEM-768` (FIPS 203) y `std::crypto::pqc_dsa` `ML-DSA-65` (FIPS 204) (`VELO-SPEC-025`–`027`)

- **NIST FIPS 202 en VELO puro (`std::sha3`):** `sha3_256`, `sha3_512`, `sha3_256_hex`, `sha3_512_hex`, `shake128` y `shake256` construidos directamente sobre `Keccak-f[1600]` (`UInt64` + `.rotate_left`).
- **AEAD RFC 8439 en VELO puro (`std::crypto::aead`):** `chacha20_xor`, `poly1305_mac`, `chacha20_poly1305_encrypt` / `decrypt` y `chacha20_poly1305_seal` / `open` usando Poly1305 en extremidades de 26 bits sin ramas, `ct_eq`, `ct_select_u32` y borrado volátil `zeroize`.
- **NIST FIPS 203 y Sobres `VPQ\x01` en VELO puro (`std::crypto::pqc`):** `ML-KEM-768` (`ek` 1,184 B, `dk` 2,400 B, `ciphertext` 1,088 B, `shared_secret` 32 B) más sobres autenticados extremo a extremo `pqc_seal` / `pqc_open` que vinculan cabecera, ciphertext KEM y AAD vía `SHAKE256` + `ChaCha20-Poly1305`, protegidos por `effects [crypto.random]` (`--allow-random`).
- **Firmas Digitales NIST FIPS 204 en VELO puro (`std::crypto::pqc_dsa`):** `ML-DSA-65` (`pk` 1,952 B, `sk` 4,032 B, `signature` 3,309 B) con separación por contexto (`ctx <= 255 B`), firma determinista (`ml_dsa_65_sign_deterministic`) y protegida *hedged* con CSPRNG (`ml_dsa_65_sign`), más verificación en tiempo constante `ml_dsa_65_verify`.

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

    // Firma con ML-DSA-65 (FIPS 204) y sella con ML-KEM-768 + ChaCha20-Poly1305 (FIPS 203 + RFC 8439)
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

## 16. Ownership, Borrowing (NLL), `Result<T, E>` y Efectos *Default Deny*

- **Inmutabilidad por defecto:** `let` es inmutable (`E0401`); usa `let mut` para mutar.
- **Move vs Copy:** Un tipo compuesto es `Copy` si y solo si todos sus campos son `Copy`. Structs/enums con `String` se mueven al transferirse (`E0402`); préstamos `&x` y `&mut x` se verifican en CFG con NLL (`E0403` exclusividad, `E0404` referencias colgantes).
- **Manejo obligatorio de `Result`:** Descartar un `Result` sin gestionarlo emite `W0101` (o error en `--profile pro` / `--deny unused-result`). Gestiónalo con `?`, `match`, `.unwrap()`, o descártalo explícitamente con `discard(expr)` / `.discard()`.
- **Efectos *Default Deny*:** Los efectos secundarios (como `effects [io.stdout]`) deben declararse explícitamente y se verifican transitivamente entre funciones, métodos y módulos (`E0501`).

---

## 17. Compilador *Self-Hosting* `veloc` Etapa 1–Etapa 3 (`VELO-SPEC-031`–`VELO-SPEC-036`)

`veloc/` contiene los 16 módulos del compilador *self-hosting* escrito 100% en VELO puro (`span`, `diag`, `token`, `lexer`, `ast`, `parser`, `generics`, `checker`, `ir`, `wasm_bin`, `codegen_rt_col`, `codegen_rt_wasi`, `codegen_rt_sys`, `codegen_rt_task`, `codegen_wasm`, `main`). La Etapa 1 parsea y verifica tipos, decimales y efectos; la Etapa 2 reduce a `VELO IR` tipada SSA/CFG + `verify_ir` (`E0901`) con codegen WASM entero exacto `BigU512`/`Decimal128` (`VELO-SPEC-033`, `VELO-SPEC-034`); la Etapa 3 Parte 1 (`VELO-SPEC-035`) añade generics monomorfizados, `trait` e `impl Trait for Type` condicional, funciones `fn(...)` + *closures* capturantes (`call_indirect`) + `.filter`/`.map`/`.fold`, `Box<T>` con ADTs recursivos y `--profile systems` (`unsafe`, punteros crudos, `Arena`, `std::crypto`); y la Etapa 3 Parte 2 (`VELO-SPEC-036`) completa `extern "C"` FFI, concurrencia cooperativa `TaskGroup<T>`/`CancelToken`/`TaskReport<T>` y carga de módulos `std::*` en VELO puro manteniendo **autocompilación de punto fijo bit-a-bit (`veloc2.wasm == veloc3.wasm`)** en Wasmtime:

```zsh
# Suite integrada de decimales exactos, verificador IR y emisor WASM
./target/debug/velo run veloc/src/main.velo

# Verificación estática, decimal exacta, mutabilidad y efectos Default Deny multi-archivo vía `veloc`
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- check veloc/src/checker.velo
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- check --deny unused-result examples/decimal_exact.velo

# Etapa 2 y Etapa 3: emitir VELO IR verificada, compilar apps (incluyendo `--profile systems`) y ejecutar bootstrap de punto fijo (`veloc2.wasm == veloc3.wasm`)
./target/debug/velo run --allow-fs . --allow-env veloc/src/main.velo -- emit-ir examples/decimal_exact.velo
./target/debug/velo run --allow-fs . --allow-fs /tmp --allow-env veloc/src/main.velo -- build examples/generics_and_traits.velo -o /tmp/generics.wasm
./target/debug/velo run --allow-fs . --allow-fs /tmp --allow-env veloc/src/main.velo -- build --profile systems examples/systems_arena_and_crypto.velo -o /tmp/systems.wasm
wasmtime /tmp/generics.wasm
```
