# VELO-SPEC-019: Interoperabilidad Nivel 2 (`VeloDecimal` 128-bit, `#[repr(C)]`), `velo doc` y Cierre `v0.3.0`

- **ID:** `VELO-SPEC-019`
- **Versión:** `0.3.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-007`, `VELO-SPEC-004`, `VELO-SPEC-008`, `VELO-SPEC-009`, `VELO-SPEC-010`, `VELO-SPEC-014`

## 1. Propósito

Extender las fronteras de interoperabilidad universal (`VELO-INTEROP-DEC-001..003`) al **Nivel 2**, permitiendo que `Decimal` exacto de 128 bits (`VeloDecimal`) y `struct` planos con disposición C explícita (`#[repr(C)]`) crucen de forma segura y determinista fronteras `extern "C"`, cabeceras C99/C++11 (`--emit-c-header`) y bindings WebAssembly JS/TS (`--emit-web-bindings`), además de incorporar el generador de documentación `velo doc` y completar el lanzamiento **`v0.3.0`**.

## 2. Atributo `#[repr(C)]` y Tipos FFI Nivel 2

### 2.1 Gramática (`VELO-SPEC-001` / `VELO-SPEC-002`)
- Nuevo token léxico `#` (`TokenKind::Hash`).
- Atributo de representación C sobre declaraciones `struct`:
  ```ebnf
  StructDecl ::= [ "#" "[" "repr" "(" "C" ")" "]" ] [ "pub" ] "struct" Ident [ GenericParams ] "{" ... "}" ;
  ```

### 2.2 Contrato Estricto de Frontera FFI (`E0602`)
- Tipos válidos en campos de un `#[repr(C)] struct` y en parámetros/retornos de funciones `extern "C"`:
  - **Nivel 1 (conservado):** `Int64`, `Float64`, `Bool`, `Unit` (solo retorno).
  - **Nivel 2 (nuevo):** `Decimal` (`VeloDecimal`) y `struct` no genéricos marcados explícitamente con `#[repr(C)]` cuyos campos sean todos válidos para Nivel 2 (y no vacíos ni recursivos).
- Cualquier campo o firma `extern "C"` con `String`, `Vec<T>`, `HashMap<K, V>`, `Option<T>`, `Result<T, E>`, `enum`, `fn(...)`, `&[T]` o un `struct` sin `#[repr(C)]` se rechaza estáticamente con **`E0602`**.
- Las llamadas a funciones `extern "C"` importadas continúan exigiendo `effects [ffi.unsafe]` (`E0501`) bajo `--profile systems` (`E0502`).

## 3. Convención ABI Portable (`VELO_ABI_V0_3`)

### 3.1 Representación Exacta `VeloDecimal` (24 bytes, alineación 8)
```c
typedef struct VeloDecimal {
    uint64_t lo;     /* bits 0..63  de la magnitud entera sin signo de 128 bits */
    uint64_t hi;     /* bits 64..127 de la magnitud entera sin signo de 128 bits */
    uint32_t scale;  /* escala base-10 (0..=38) */
    uint32_t neg;    /* 0 = positivo/cero, 1 = negativo */
} VeloDecimal;
```
Idéntica bit-a-bit a `AbiDecimal` (`runtime/ffi`) y `%VeloDec = type { i64, i64, i32, i32 }` (LLVM IR).

### 3.2 Paso Portable en C-ABI Nativo (`arm64` / `x86_64`)
Para evitar divergencias de registros dependientes de arquitectura al pasar o retornar agregados de >16 bytes (`VeloDecimal` y `#[repr(C)] struct`):
- Todo parámetro `Decimal` o `#[repr(C)] struct` en `extern "C"` se pasa como puntero inmutable `const T*` (`ptr` en LLVM IR).
- Todo retorno `Decimal` o `#[repr(C)] struct` en `extern "C"` se escribe mediante un parámetro de salida final `T* out` con retorno `void`.
- Los tipos escalares Nivel 1 (`Int64`, `Float64`, `Bool`, `Unit`) conservan el paso/retorno directo por valor sin cambios de ABI.

### 3.3 Marshaling Automático en WebAssembly (`--emit-web-bindings`)
- Los módulos `.wasm` exportan `__velo_alloc(size: i32) -> i32` para reservar memoria lineal controlada desde el host JS/TS.
- El módulo `.mjs` + `.d.ts` generado convierte automáticamente:
  - `Decimal` ↔ `string` decimal exacto usando `BigInt` (cero `Number`/`Float64` en JavaScript).
  - `#[repr(C)] struct` ↔ interfaces TypeScript tipadas con codificación/decodificación exacta por desplazamiento de bytes.

## 4. Generador de Documentación `velo doc` (`VELO-SPEC-009`)

- Subcomando: `velo doc [ruta.velo | directorio] [-o <salida.md>]`
- Extrae comentarios de documentación (`///`) y declaraciones públicas (`pub struct` con `#[repr(C)]`, `pub enum`, `pub trait`, `pub fn`, `pub extern "C" fn`, bloques `extern "C"` e `impl`) generando documentación Markdown determinista con firmas, genéricos, *trait bounds* y `effects [...]`.
