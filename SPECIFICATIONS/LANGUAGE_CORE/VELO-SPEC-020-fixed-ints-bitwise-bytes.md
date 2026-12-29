# VELO-SPEC-020: Enteros de Ancho Fijo (`Int8..UInt64`), Operadores Bit a Bit, `Bytes` y `std::hash` (SHA-256)

- **ID:** `VELO-SPEC-020`
- **Versión:** `0.4.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-008`, `VELO-SPEC-001`, `VELO-SPEC-002`, `VELO-SPEC-003`, `VELO-SPEC-005`, `VELO-SPEC-013`, `VELO-SPEC-017`

## 1. Propósito

Habilitar ejecución completa, verificada y con paridad bit-a-bit (WASM/WASI y LLVM Nativo) de los 8 tipos enteros de ancho fijo (`Int8`, `Int16`, `Int32`, `Int64`, `UInt8`, `UInt16`, `UInt32`, `UInt64`), operadores bit a bit, aritmética modular explícita, conversiones seguras sin pérdida silenciosa, buffers de bytes (`Bytes` = `Vec<UInt8>`) con validación UTF-8 estricta y el módulo de biblioteca estándar `std::hash` (FIPS 180-4 SHA-256 en VELO puro).

## 2. Léxico, Precedencia y Disambiguación (`VELO-SPEC-001` / `VELO-SPEC-002`)

### 2.1 Nuevos Tokens
- `^` (`TokenKind::Caret`) — XOR bit a bit.
- `~` (`TokenKind::Tilde`) — NOT bit a bit (prefijo unario).
- `<<` (`TokenKind::Shl`) — desplazamiento a la izquierda.
- `>>` (`TokenKind::Shr`) — desplazamiento a la derecha (aritmético en tipos con signo, lógico en tipos sin signo).

### 2.2 Disambiguación de `>>` en Genéricos Anidados
El parser divide `TokenKind::Shr` en dos cierres `>` cuando cierra listas de argumentos/parámetros genéricos anidados (p. ej. `Vec<Vec<UInt8>>`, `HashMap<String, Vec<UInt8>>`), evitando cualquier conflicto entre genéricos y `a >> b`.

### 2.3 Precedencia (Pratt Parsing, mayor número = mayor prioridad)
| Nivel | Operadores | Asociatividad |
|---|---|---|
| 1 | `\|\|` | Izquierda |
| 2 | `&&` | Izquierda |
| 3 | `==`, `!=` | Izquierda |
| 4 | `<`, `<=`, `>`, `>=` | Izquierda |
| 5 | `\|` (bitwise OR) | Izquierda |
| 6 | `^` (bitwise XOR) | Izquierda |
| 7 | `&` (bitwise AND) | Izquierda |
| 8 | `<<`, `>>` | Izquierda |
| 9 | `+`, `-` | Izquierda |
| 10 | `*`, `/`, `%` | Izquierda |
| 11 | Prefijos: `-`, `!`, `~`, `*`, `&`, `&mut` | Derecha |

Los operadores bit a bit enlazan más fuerte que las comparaciones (`flags & 1u32 == 0` equivale a `(flags & 1u32) == 0`).

## 3. Reglas Semánticas de Enteros de Ancho Fijo

- **Literales tipados y contextuales:**
  - Sufijos explícitos: `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64` con soporte decimal, hexadecimal (`0x`), binario (`0b`) y octal (`0o`).
  - Los literales enteros sin sufijo adoptan el tipo entero esperado por contexto (`let x: UInt32 = 0x6a09e667`) y verifican rango en tiempo de compilación (`E0308` si desbordan o son negativos para tipos `UInt*`). Sin contexto explícito, el tipo por defecto sigue siendo `Int64`.
- **Cero conversiones implícitas (`E0302`):** mezclar dos tipos enteros distintos en operadores binarios, asignaciones o argumentos se rechaza con `E0302`.
- **Operadores verificados:**
  - `+`, `-`, `*` en cualquier `IntType`: aritmética verificada con trap determinista `AbiStatus::Overflow (1)`.
  - `-x` unario: permitido solo sobre tipos con signo (`Int8..Int64`); sobre `UInt*` es error de tipo (`E0301`); `-MIN` trapea con `AbiStatus::Overflow (1)`.
  - `/`, `%`: trapean con `AbiStatus::DivisionByZero (2)` si `rhs == 0`, y `AbiStatus::Overflow (1)` en `MIN / -1` o `MIN % -1` con signo.
  - `a << n`, `a >> n`: `a: T` (cualquier `IntType`), `n: UInt32`. Si `n >= bit_width(T)` trapea con `AbiStatus::Overflow (1)`.
  - `&`, `|`, `^`, `~`: requieren ambos operandos del mismo `IntType` (o único operando en `~x`).
- **Métodos explícitos sobre todo `IntType` `T`:**
  - `a.wrapping_add(b: T) -> T`
  - `a.wrapping_sub(b: T) -> T`
  - `a.wrapping_mul(b: T) -> T`
  - `a.rotate_left(n: UInt32) -> T` (módulo `bit_width(T)`)
  - `a.rotate_right(n: UInt32) -> T` (módulo `bit_width(T)`)
  - `a.wrapping_to_<dst>() -> Dst` (truncamiento/reinterpretación modular explícita a cualquiera de los 8 tipos: `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`).
- **Funciones asociadas de conversión segura:**
  - `Dst::from_<src>(x: Src) -> Dst`: solo para ensanchamientos 100% sin pérdida (`UInt8→UInt16/32/64/Int16/32/64`, `UInt16→UInt32/64/Int32/64`, `UInt32→UInt64/Int64`, `Int8→Int16/32/64`, `Int16→Int32/64`, `Int32→Int64`). Pares con riesgo de pérdida emiten `E0302`.
  - `Dst::try_from_<src>(x: Src) -> Result<Dst, Error>`: para cualquier par `(Src, Dst)`, retornando `Err` (`AbiStatus::Overflow (1)`) si `x` queda fuera del rango de `Dst`.
- **Impresión (`print`) y `HashMap`:**
  - `print(x)` soporta los 8 `IntType` respetando signo (p. ej. `UInt64` hasta `18446744073709551615`).
  - Todo `IntType` es clave válida en `HashMap<K, V>`.

## 4. `Bytes` (`Vec<UInt8>`) y Validación UTF-8

- `Bytes` es un alias integrado del tipo `Vec<UInt8>` (1 byte por elemento en ambos backends).
- `s.as_bytes() -> Bytes` (método `&self` sobre `String`, sin mover `s`): retorna un `Vec<UInt8>` con la secuencia exacta de bytes UTF-8 de `s`.
- `s.byte_at(index: Int64) -> Option<UInt8>` (método `&self` sobre `String`): acceso O(1) sin asignación al byte `index` (o `None` si está fuera de rango).
- `String::from_utf8(bytes: Bytes) -> Result<String, Error>`: valida estrictamente RFC 3629 UTF-8; retorna `Ok(String)` si es válido, o `Err` con `AbiStatus::InvalidUtf8 (17)` ante secuencias inválidas.

## 5. Biblioteca Estándar `std::hash` (FIPS 180-4 SHA-256 en VELO Puro)

Módulo `standard_library/core/hash.velo` escrito íntegramente en VELO:
- `pub fn sha256_bytes(data: &[UInt8]) -> Bytes`
- `pub fn sha256_hex(text: &String) -> String`
- `pub fn bytes_to_hex(bytes: &[UInt8]) -> String`

Debe producir los digests FIPS 180-4 exactos en ambos backends (WASM y LLVM Nativo) para los vectores NIST `""`, `"abc"` y `"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"`.

## 6. Criterios de Aceptación (`AT-24a..d`)

- `AT-24a`: Paridad bit-a-bit WASM vs LLVM (`O0` y `O1`) para los 8 tipos enteros, operadores bit a bit, desplazamientos, `wrapping_*`, `rotate_*`, `from_*`, `try_from_*` (éxito + `Overflow`), `wrapping_to_*`, `print` de `UInt64::MAX` / `Int8::MIN`, genéricos anidados `Vec<Vec<UInt8>>`, y `HashMap<UInt32, UInt8>`.
- `AT-24b`: Paridad bit-a-bit WASM vs LLVM para `Bytes`, `s.as_bytes()`, `s.byte_at()`, `String::from_utf8` (ASCII, UTF-8 multibyte y rechazo `AbiStatus::InvalidUtf8 (17)`), y **`std::hash` (SHA-256 en VELO puro)** contra los 3 vectores oficiales NIST + verificación de que `examples/bytes_and_sha256.velo` pasa `velo fmt --check`.
- `AT-24c`: Traps deterministas en ambos backends (`AbiStatus::Overflow (1)` en desbordamiento `UInt8` / `Int32` y desplazamiento `>= bit_width`, y `AbiStatus::DivisionByZero (2)` en división entera por 0).
- `AT-24d`: Casos negativos estáticos: mezcla implícita de anchos/signos (`E0302`), `from_*` con pérdida (`E0302`), literales fuera de rango (`E0308`), negación unaria en `UInt*` (`E0301`), bitwise en `Decimal`/`Float64` (`E0301`), shift con exponente no-`UInt32` (`E0302`), y descarte de `try_from_*`/`String::from_utf8` (`W0101`).
