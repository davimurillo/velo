# VELO-SPEC-023: Perfil `VELO SYSTEMS` (`unsafe`, Punteros Crudos `*const T`/`*mut T`, `Arena`) y Primitivas Criptográficas (`zeroize`, `ct_*`)

- **ID:** `VELO-SPEC-023`
- **Versión:** `0.4.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-008`, `VELO-SPEC-008`, `VELO-SPEC-013`, `VELO-SPEC-020`, `VELO-SPEC-021`, `VELO-SPEC-022`

## 1. Propósito

Completar los fundamentos del perfil **`VELO SYSTEMS`** sobre el mismo núcleo semántico e IR del lenguaje, incorporando además las primitivas criptográficas de memoria y tiempo constante requeridas para la futura capa poscuántica (`std::crypto::pqc` — ML-KEM / ML-DSA):
1. **Bloques `unsafe { ... }`** explícitos y auditables, sujetos a **Default Deny** (`effects [sys.unsafe]` → `E0501`) y restringidos exclusivamente a `--profile systems` (`E0502`).
2. **Punteros crudos `*const T` y `*mut T`** con creación segura y operaciones de lectura/escritura/aritmética estrictamente restringidas a bloques `unsafe { ... }` (`E0503`).
3. **Allocator `Arena` determinista** con liberación por lote en O(1) (`.reset()` y `.reset_zeroize()`) y protección de tiempo de vida CFG/NLL sobre slices asignados (`&mut [UInt8]`, `E0403`/`E0404`).
4. **Primitivas criptográficas en `std::crypto`** (`zeroize`, `ct_eq`, `ct_select_u8`, `ct_select_i16`, `ct_select_u32`) implementadas con escrituras volátiles / barreras opacas anti-optimización en LLVM Nativo y operaciones sin ramificación en WebAssembly.

## 2. Bloques `unsafe { ... }`

- Sintaxis: `unsafe { <sentencias> [expr_final] }` (válido tanto como sentencia o como expresión con valor).
- Toda función que contenga un bloque `unsafe { ... }` (o llame transitivamente a una función con `effects [sys.unsafe]`) **debe** declarar `effects [sys.unsafe]` (`E0501` si se omite).
- Compilar funciones con `effects [sys.unsafe]` bajo `--profile easy` o `--profile pro` se rechaza estáticamente con **`E0502`**. Solo `--profile systems` habilita `sys.unsafe`.
- Las verificaciones de tipos, decimales exactos, mutabilidad y Ownership siguen activas dentro de `unsafe { ... }`; únicamente se desbloquean operaciones explícitas de punteros crudos.

## 3. Punteros Crudos `*const T` y `*mut T`

### 3.1 Tipos y Representación
- Sintaxis: `*const T` (solo lectura) y `*mut T` (lectura/escritura).
- Semántica `Copy` (dirección de máquina: `i32` 4 bytes en WASM, `ptr` 8 bytes en LLVM Nativo).
- Prohibido almacenar referencias dentro de punteros crudos (`*const &T`, `E0312`).

### 3.2 Operaciones Seguras (permitidas fuera de `unsafe`)
- `Ptr::null::<T>() -> *const T`, `Ptr::null_mut::<T>() -> *mut T`.
- `v.as_ptr() -> *const T` (sobre `Vec<T>`, `&[T]`, `&mut [T]`, `Box<T>`).
- `v.as_mut_ptr() -> *mut T` (sobre `mut Vec<T>`, `&mut [T]`, `mut Box<T>`; `E0401` si inmutable).
- `p.is_null() -> Bool`.
- `p.as_const() -> *const T` (conversión segura de `*mut T` a `*const T`).

### 3.3 Operaciones `unsafe` (exigen bloque `unsafe { ... }`, si no → **`E0503`**)
- `p.read() -> T`: lee un valor `Copy` desde la dirección `p` (`E0402` si `T` no es `Copy`).
- `p.write(val: T) -> Unit`: escribe un valor `Copy` en `p` (exige `*mut T`; sobre `*const T` emite **`E0401`**).
- `p.offset(delta: Int64) -> *const T | *mut T`: aritmética de puntero escalada por el stride de `T`.
- `p.add(count: Int64)` / `p.sub(count: Int64)`: equivalentes a `offset(count)` y `offset(-count)`.

## 4. Allocator `Arena` Determinista

- Tipo incorporado `Arena` (semántica Move, `E0402` tras moverlo; respaldado en arquitectura por `runtime/memory::BumpArena`).
- API segura (usable en `easy`, `pro` y `systems` sin `unsafe`):
  - `Arena::new(capacity_bytes: Int64) -> Result<Arena, Error>` (`InvalidFormat = 5` si `< 0` o `> 64 MiB`).
  - `a.capacity() -> Int64`, `a.used() -> Int64`, `a.remaining() -> Int64`.
  - `a.alloc_bytes(size: Int64, align: Int64) -> Result<&mut [UInt8], Error>`: asigna un slice mutable alineado e inicializado en cero (`InvalidFormat = 5` si `align` no es potencia de 2 o `size < 0`; `OutOfMemory = 15` si no cabe; exige `let mut a` → `E0401`).
    - El préstamo mutable del slice queda trazado por CFG/NLL: llamar `a.reset()` mientras el slice siga vivo emite **`E0403`**; retornar el slice desde un `Arena` local emite **`E0404`**.
  - `a.alloc_raw(size: Int64, align: Int64) -> Result<*mut UInt8, Error>`: asignación alineada retornando puntero crudo para código `VELO SYSTEMS`.
  - `a.reset() -> Unit`: reinicia el cursor a `0` en O(1) (`E0401` si `a` es inmutable).
  - `a.reset_zeroize() -> Unit`: borra con escritura volátil los bytes usados del arena antes de reiniciar el cursor a `0` (ideal para buffers scratch criptográficos).

## 5. Primitivas Criptográficas en `std::crypto`

Añadidas a `standard_library/core/crypto.velo` (puras, sin efecto privilegiado requerido):
- `pub fn zeroize(buf: &mut [UInt8]) -> Unit`: sobrescribe todo el slice con `0x00` usando escrituras volátiles + `compiler_fence(SeqCst)` en LLVM Nativo (inmune a eliminación de tiendas muertas en `-O2`) y bucle de limpieza en WASM.
- `pub fn ct_eq(a: &[UInt8], b: &[UInt8]) -> Bool`: igualdad en tiempo constante sobre el contenido (sin salida temprana por diferencia de byte; `false` si difieren longitudes).
- `pub fn ct_select_u8(choice: Bool, a: UInt8, b: UInt8) -> UInt8`: selección sin ramas (`a` si `choice`, `b` si `!choice`).
- `pub fn ct_select_i16(choice: Bool, a: Int16, b: Int16) -> Int16`: selección sin ramas para coeficientes ML-KEM (`Int16`).
- `pub fn ct_select_u32(choice: Bool, a: UInt32, b: UInt32) -> UInt32`: selección sin ramas para coeficientes ML-DSA / SHA (`UInt32`).

## 6. Criterios de Aceptación (`AT-27a..d`)

- `AT-27a`: Paridad bit-a-bit WASM vs LLVM Nativo (`O0`/`O1`) bajo `--profile systems` para bloques `unsafe { ... }` (sentencia y expresión), `*const T`/`*mut T` (`Ptr::null`, `as_ptr`, `as_mut_ptr`, `is_null`, `as_const`, `offset`/`add`/`sub`, `read`/`write` sobre `Int64`, `UInt8`, `Decimal` y `struct` `Copy`).
- `AT-27b`: Paridad bit-a-bit WASM vs LLVM Nativo (`O0`/`O1`) para `Arena` (`Arena::new`, `alloc_bytes` con alineación 1/4/8/16, `OutOfMemory = 15`, `InvalidFormat = 5` en alineación no potencia de 2, `reset()`, `reset_zeroize()`, `alloc_raw()` + lectura/escritura en `unsafe`) y verificación NLL tras liberación del slice.
- `AT-27c`: Paridad bit-a-bit WASM vs LLVM Nativo (`O0`/`O1`) para `std::crypto::{zeroize, ct_eq, ct_select_u8, ct_select_i16, ct_select_u32}` (incluyendo `zeroize` sobre buffer real verificado en `-O1`/`-O2`, `ct_eq` igual/distinto/distinta longitud/vacío, y `ct_select_*` con extremos con y sin signo) + `velo fmt --check` sobre `standard_library/core/crypto.velo` y `examples/systems_arena_and_crypto.velo`.
- `AT-27d`: Casos negativos estáticos: `unsafe { ... }` sin `effects [sys.unsafe]` (`E0501`), `unsafe { ... }` en `--profile easy` / `--profile pro` (`E0502`), `ptr.read()`/`ptr.write()`/`ptr.offset()` fuera de `unsafe` (`E0503`), `const_ptr.write(...)` (`E0401`), `a.reset()` con slice de `Arena` aún vivo (`E0403`), retorno colgante de slice de `Arena` local (`E0404`), y uso tras Move de `Arena` (`E0402`).
