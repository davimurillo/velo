# VELO-SPEC-016: Funciones como Valores, Closures (`|x| ...`), Combinadores y Slices Seguros (`&[T]`) (`v0.3.0`)

- **ID:** `VELO-SPEC-016`
- **Versión:** `0.3.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-007`, `VELO-SPEC-002`, `VELO-SPEC-003`, `VELO-SPEC-005`, `VELO-SPEC-008`, `VELO-SPEC-013`, `VELO-SPEC-015`

## 1. Propósito

Especificar funciones de primera clase (`fn(P1, P2) -> R`), expresiones *closure* con captura de entorno (`|x| ...`), combinadores funcionales sobre colecciones (`.map()`, `.filter()`, `.fold()`) y vistas contiguas inmutables verificadas por límites (*slices* `&[T]`, `v[a..b]`, `.as_slice()`), preservando *Default Deny* de efectos, seguridad de préstamos (NLL) y paridad bit-a-bit entre WebAssembly/WASI y LLVM Nativo.

## 2. Gramática Formal (Extensión a `VELO-SPEC-001` y `VELO-SPEC-002`)

Nuevo token en `VELO-SPEC-001`: `|` (`TokenKind::Pipe`).

```ebnf
TypeExpr        ::= ...
                  | "&" "[" TypeExpr "]"                                (* Immutable slice `&[T]` *)
                  | "fn" "(" [ TypeExpr { "," TypeExpr } ] ")" [ "->" TypeExpr ] ;

Expr            ::= ...
                  | "|" [ ClosureParam { "," ClosureParam } ] "|" [ "->" TypeExpr ] ( Expr | Block )
                  | "||" [ "->" TypeExpr ] ( Expr | Block )
                  | Expr "[" Expr ".." Expr "]" ;                       (* Bounds-checked slice *)

ClosureParam    ::= Ident [ ":" TypeExpr ] ;
```

## 3. Slices Seguros (`&[T]`) y Verificación Obligatoria de Límites

1. **Construcción:**
   - `v[start..end]` sobre `Vec<T>`, `&Vec<T>`, `&mut Vec<T>` o `&[T]` produce un slice `&[T]` representando el subrango semiabierto `[start, end)`.
   - `v.as_slice()` sobre `Vec<T>`, `&Vec<T>` o `&mut Vec<T>` produce `&[T]` cubriendo `[0, v.len())`.
   - `start` y `end` deben ser `Int64`, evaluados estrictamente de izquierda a derecha.
2. **Verificación de límites obligatoria:**
   - En `v[start..end]` o `s[start..end]`: si `start < 0 || end < start || end > len`, la ejecución se detiene determinísticamente con **`AbiStatus::IndexOutOfBounds` (`9`)** en ambos backends.
   - En `s[idx]`: si `idx < 0 || idx >= s.len()`, trap determinista **`AbiStatus::IndexOutOfBounds` (`9`)**.
3. **Operaciones en `&[T]`:**
   - `.len() -> Int64`, `.is_empty() -> Bool`, `.get(idx: Int64) -> Option<T>` (sin trap).
   - Iteración `for item in slice { ... }`.
   - Combinadores `.map(...)`, `.filter(...)`, `.fold(...)`.
4. **Seguridad de Ownership y Borrowing (`VELO-SPEC-008`):**
   - Un slice `&[T]` derivado de un `Vec<T>` local hereda la procedencia de préstamo inmutable sobre dicho `Vec<T>` (incluyendo sub-slices encadenados `s[a..b]`).
   - Mutar el `Vec<T>` mientras un slice derivado siga vivo (NLL) se rechaza estáticamente con **`E0403`**.
   - Retornar un slice que presta un `Vec<T>` local se rechaza estáticamente con **`E0404`**.

## 4. Funciones como Valores (`fn(P1, ...) -> R`) y Closures (`|x| ...`)

1. **Representación uniforme:**
   - Todo valor de tipo `fn(P1, ...) -> R` (tanto una función nombrada `fn f(...)` como un *closure* con o sin capturas) se representa como un par `{ fn_ref, env_ptr }`:
     - En WebAssembly: entero empaquetado `i64` con índice de tabla `funcref` (`call_indirect`) + puntero de entorno en memoria lineal.
     - En LLVM Nativo: `{ ptr, ptr }` con puntero de función y puntero de entorno (`velo_abi_v0_3_alloc`).
2. **Inferencia de parámetros de *closure*:**
   - Los parámetros de un *closure* sin anotación (`|x| x * 2`) se infieren desde el tipo esperado `fn(P...) -> R` (anotación de variable, parámetro de función o combinador `.map`/`.filter`/`.fold`).
   - Si no existe contexto suficiente para inferir un parámetro, se emite **`E0301`** solicitando anotación explícita.
3. **Semántica de captura y memoria:**
   - Las variables externas capturadas por un *closure* se capturan por valor: los tipos `Copy` se copian; los tipos `Move` (`String`, `Vec<T>`, structs no-Copy) se transfieren al entorno del *closure* (`E0402` si se reutilizan después).
   - Capturar una referencia `&T` o `&mut T` dentro de un *closure* está prohibido (`E0312`) para garantizar que ningún *closure* que escape de su ámbito pueda contener referencias colgantes.
4. **Pureza y Efectos *Default Deny*:**
   - En `v0.3.0`, los valores `fn(...) -> ...` son puros por defecto (`effects []`).
   - Intentar ejecutar un efecto no declarado (p. ej. `io.stdout`) dentro de un *closure* o pasar una función con efectos como `fn(...) -> ...` se rechaza estáticamente con **`E0501`**.

## 5. Combinadores Funcionales sobre `Vec<T>` y `&[T]`

- `col.map(f: fn(T) -> U) -> Vec<U>`: aplica `f` de izquierda a derecha a cada elemento y retorna un nuevo `Vec<U>`.
- `col.filter(pred: fn(T) -> Bool) -> Vec<T>`: selecciona elementos para los que `pred(elem)` es `true`, preservando el orden.
- `col.fold(init: A, f: fn(A, T) -> A) -> A`: reduce los elementos de izquierda a derecha a partir de `init`.

## 6. Primitivas Aditivas `VELO_ABI_V0_3` (`runtime/ffi`)

- `velo_abi_v0_3_alloc(size: i64, align: i64) -> *mut u8` (asignación de entorno de *closure* en LLVM Nativo).
- `velo_abi_v0_3_vec_data_ptr(v: *const AbiVec) -> *const u8`.
- `velo_abi_v0_3_slice_check_bounds(len: i64, start: i64, end: i64)`.
- `velo_abi_v0_3_slice_elem_ptr(data: *const u8, len: i64, elem_size: i64, idx: i64) -> *const u8`.
