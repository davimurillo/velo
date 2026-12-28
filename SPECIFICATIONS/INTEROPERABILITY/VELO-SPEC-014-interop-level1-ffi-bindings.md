# VELO-SPEC-014: Interoperabilidad Nivel 1 — `extern "C"`, Fronteras Estrictas (`ffi.unsafe`), `--emit-c-header` y `--emit-web-bindings` (`v0.2.0`)

- **ID:** `VELO-SPEC-014`
- **Versión:** `0.2.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-006`, `VELO-SPEC-002`, `VELO-SPEC-005`, `VELO-SPEC-008`, `VELO-SPEC-009`
- **Decisiones confirmadas:** `VELO-INTEROP-DEC-001` (universal), `VELO-INTEROP-DEC-002` (all_levels), `VELO-INTEROP-DEC-003` (strict_boundaries)

## 1. Propósito

Definir la capa fundacional de interoperabilidad **Nivel 1** de VELO (`v0.2.0`) con fronteras estrictas y auditables entre VELO, el ecosistema nativo C/C++/Rust (`extern "C"` y headers `.h`) y el ecosistema Web/JavaScript/TypeScript (WebAssembly + generador de bindings `.mjs` / `.d.ts`), manteniendo *Default Deny* de efectos y cero dependencias externas en el compilador.

## 2. Gramática Formal (Extensión a `VELO-SPEC-001` y `VELO-SPEC-002`)

Nuevo token palabra reservada: `extern` (`KwExtern`).

```ebnf
Item            ::= ...
                  | [ "pub" ] "extern" StringLit "{" { ExternFnDecl } "}"
                  | [ "pub" ] "extern" StringLit FunctionDecl ;

ExternFnDecl    ::= [ "pub" ] "fn" Ident "(" [ ParamList ] ")" [ "->" TypeExpr ] [ ";" ] ;
```

- En `v0.2.0` solo se admite la ABI `"C"`. Cualquier otra cadena ABI (por ejemplo `extern "Pascal"`) produce el diagnóstico de error **`E0601`**.
- Los bloques `extern "C" { ... }` importan símbolos externos que deben enlazarse en el destino (enlazador nativo `clang` vía `--link <archivo.c|.o|.a>` en `--target native`, o módulo de importación `"env"` en WebAssembly).
- Las funciones `pub extern "C" fn nombre(...) -> Ret { ... }` exportan funciones escritas en VELO con enlace C-ABI sin mangling (`@nombre` en LLVM IR y exportación `nombre` en `.wasm`). Si un módulo VELO no define `fn main()`, el backend LLVM omite `define i32 @main()` para permitir compilar bibliotecas `.o` enlazables desde hosts en C/C++/Rust.

## 3. Contrato Estricto de Tipos en Frontera FFI (`E0602`)

Conforme a `VELO-INTEROP-DEC-003` (*strict_boundaries*) y a la prohibición de conversiones implícitas con pérdida, en Nivel 1 (`v0.2.0`) únicamente pueden cruzar una frontera `extern "C"` tipos cuya representación física en registros sea **idéntica y verificable** en C99, LLVM Nativo (arm64/x86_64) y WebAssembly:

| Tipo VELO | Tipo C (`--emit-c-header`) | Tipo LLVM IR | Tipo WASM | Tipo TypeScript (`--emit-web-bindings`) |
|---|---|---|---|---|
| `Int64` | `int64_t` | `i64` | `i64` | `bigint` |
| `Float64` | `double` | `double` | `f64` | `number` |
| `Bool` | `velo_bool_t` (`int32_t`: `0`/`1`) | `i32` | `i32` | `number` (`0 \| 1`) |
| `Unit` *(solo retorno)* | `void` | `void` | `()` | `void` |

Cualquier otro tipo en parámetros o retorno de un bloque `extern "C"` o de una función `extern "C" fn` (`Vec<T>`, `String`, `Decimal`, `Money<C>`, `Result<T, E>`, `Option<T>`, `Struct`, `Enum`, `&T`, `&mut T`, enteros de ancho distinto a 64 bits o `Float32`) **se rechaza estáticamente con `E0602`**.

> **Nota arquitectónica:** El código interno de una `pub extern "C" fn` puede utilizar todo el motor financiero exacto de 128 bits (`Decimal`, `Money<C>`, `Percentage`, `Vec<T>`, etc.) y exponer resultados exactos escalados (p. ej. centavos o puntos básicos en `Int64`) a través de la frontera C-ABI. Los handles opacos y WIT Component Model quedan planificados para fases posteriores sobre esta misma base.

## 4. Frontera de Seguridad y Efectos *Default Deny* (`E0501` / `E0502`)

- Toda invocación a una función importada en `extern "C" { ... }` requiere el efecto primitivo **`ffi.unsafe`** (o su ancestro `ffi`).
- Llamar a una función `extern "C"` sin declarar `effects [ffi.unsafe]` (directa o transitivamente) produce **`E0501`**.
- El efecto `ffi.unsafe` (y cualquier subefecto `ffi.unsafe.*`) está restringido exclusivamente al perfil **`--profile systems`**. Declararlo bajo `--profile easy` o `--profile pro` produce **`E0502`**.
- Llamar desde VELO a una función `pub extern "C" fn` definida en VELO **no** requiere `ffi.unsafe` (solo propaga los efectos que su cuerpo VELO declare).

## 5. Generadores de Bindings y Toolchain (`velo build`)

1. **`--emit-c-header <ruta.h>`:**
   - Emite un archivo de cabecera C99/C++11 determinista con guardas `#ifndef`, `VELO_ABI_VERSION` (`0x00000200U`), `#include <stdint.h>`, `typedef int32_t velo_bool_t;`, bloque `#ifdef __cplusplus extern "C" {` y prototipos exactos para todas las funciones `pub extern "C" fn` del módulo.
2. **`--emit-web-bindings <prefijo_o_dir>`:**
   - Emite un par determinista `<nombre>.mjs` (ES Module cero dependencias compatible con navegador y Node.js con `instantiateVelo(wasmSource, envImports)`) y `<nombre>.d.ts` (declaraciones TypeScript tipadas) cubriendo las exportaciones `pub fn` / `pub extern "C" fn` del módulo y las importaciones `extern "C"` del namespace `env`.
3. **`--link <ruta>` y salida `.o` (backend `--target native`):**
   - `--link <ruta>` (repetible) pasa archivos `.c`, `.o` o `.a` adicionales al paso de enlazado de `clang` en `velo build` y `velo run`.
   - Si `-o <ruta.o>` termina en `.o`, `velo build --target native` invoca `clang -c` para producir un archivo objeto enlazable por sistemas de compilación externos en C/C++/Rust.
