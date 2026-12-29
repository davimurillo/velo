# VELO-ADR-008: Enteros de Ancho Fijo, Conversiones Sin Pérdida Silenciosa y Evolución Aditiva `VELO_ABI_V0_4`

- **ID:** `VELO-ADR-008`
- **Versión:** `1.0.0`
- **Estado:** Aprobado (`v0.4.0` — Hito M17)
- **Fecha:** 2026-12-29
- **Dependencias:** `VELO-ADR-003`, `VELO-ADR-006`, `VELO-ADR-007`

## Contexto

Para que VELO pueda implementar herramientas de sistemas, codecs binarios (WebAssembly, formatos de red/disco), criptografía verificable (SHA-256 FIPS 180-4) y, en fases posteriores, su propio runtime y compilador (*self-hosting*), el lenguaje necesita:
1. Ejecución real en ambos backends de los 8 tipos enteros de ancho fijo (`Int8`, `Int16`, `Int32`, `Int64`, `UInt8`, `UInt16`, `UInt32`, `UInt64`).
2. Operadores bit a bit (`&`, `|`, `^`, `~`, `<<`, `>>`) y aritmética modular explícita (`wrapping_*`, `rotate_*`).
3. Buffers contiguos de bytes (`Bytes` = `Vec<UInt8>`, 1 byte por elemento) y conversión UTF-8 verificada (`String::as_bytes`, `String::from_utf8`).
4. Códigos de estado ABI estables para I/O real del sistema operativo, memoria y UTF-8 (`v0.4.0`).

Al mismo tiempo, las Reglas Fundamentales #5 y #6 prohíben conversiones implícitas y conversiones truncantes silenciosas que puedan perder información.

## Decisión

### 1. Evolución Aditiva de ABI: `VELO_ABI_V0_4` (`0x0000_0400`) y `VELO IR v0.4.0`
- `VELO_ABI_MAJOR = 0`, `VELO_ABI_MINOR = 4`, `VELO_ABI_PATCH = 0` (`VELO_ABI_VERSION = 0x0000_0400`).
- Todos los códigos `AbiStatus 0..=12` permanecen congelados bit-a-bit desde `v0.1.0`–`v0.3.0`.
- Se reservan de forma estrictamente aditiva:
  - `AbiStatus::NotFound = 13`
  - `AbiStatus::PermissionDenied = 14`
  - `AbiStatus::OutOfMemory = 15`
  - `AbiStatus::ProcessFailed = 16`
  - `AbiStatus::InvalidUtf8 = 17`

### 2. Conversiones Explícitas Entre Enteros Sin Operador `as` Truncante
Se rechaza incorporar un operador `as` que trunque silenciosamente bits o cambie signos. En su lugar, VELO ofrece tres familias explícitas y auto-documentadas:
1. **Ensanchamiento sin pérdida (infallible):** `Dst::from_<src>(x) -> Dst` (permitido únicamente cuando `[src::MIN, src::MAX] ⊆ [dst::MIN, dst::MAX]`; cualquier par con posible pérdida se rechaza estáticamente con `E0302`).
2. **Conversión verificada con rango (`Result`):** `Dst::try_from_<src>(x) -> Result<Dst, Error>` para cualquier par de tipos enteros; retorna `Err(Error::from_code(1))` (`AbiStatus::Overflow`) si el valor cae fuera de `[dst::MIN, dst::MAX]`.
3. **Truncamiento / reinterpretación modular explícita:** `x.wrapping_to_<dst>() -> Dst`, reservado para algoritmos de bits, hashes y codecs binarios donde conservar los `N` bits inferiores en complemento a dos es la intención explícita.

### 3. Semántica Determinista Multi-Backend de Anchos Fijos y Bits
- En `VELO IR v0.4.0`, cada tipo entero conserva su ancho y signo exactos (`I8`, `I16`, `I32`, `I64`, `U8`, `U16`, `U32`, `U64`).
- `Vec<UInt8>` (`Bytes`) almacena exactamente **1 byte por elemento** en memoria lineal WASM y en memoria nativa LLVM (`elem_size = 1`), garantizando compatibilidad directa con UTF-8 y buffers C/WASI.
- Los operadores aritméticos estándar (`+`, `-`, `*`, `/`, `%`) son verificados en todos los anchos (trapean con `AbiStatus::Overflow (1)` o `AbiStatus::DivisionByZero (2)`).
- Los desplazamientos `<<` y `>>` toman un conteo `UInt32` y trapean determinísticamente con `AbiStatus::Overflow (1)` si el desplazamiento es `>= bit_width` (cero comportamiento indefinido).
- `wrapping_add`, `wrapping_sub`, `wrapping_mul`, `rotate_left` y `rotate_right` operan exactamente sobre `N` bits en complemento a dos.

### 4. Gobernanza *Default Deny* para `v0.4.0`
- Toda operación futura de sistema de archivos (`std::fs`) y entorno (`std::env`) en `velo run` permanecerá bajo *Default Deny* estricto (denegado por defecto; habilitado únicamente mediante flags explícitos `--allow-fs` / `--allow-env`).

## Consecuencias

- Ninguna conversión numérica en VELO puede perder datos silenciosamente.
- Algoritmos de sistemas y criptografía (como FIPS 180-4 SHA-256 en `std::hash`) corren con semántica bit-a-bit idéntica en WebAssembly y código máquina nativo LLVM (`arm64` / `x86_64`).
