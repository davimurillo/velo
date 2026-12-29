# VELO-SPEC-021: Heap Controlado (`Box<T>`), ADTs Recursivos, Slices Mutables (`&mut [T]`) y `HashSet<T>` Determinista

- **ID:** `VELO-SPEC-021`
- **Versión:** `0.4.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-008`, `VELO-SPEC-008`, `VELO-SPEC-010`, `VELO-SPEC-011`, `VELO-SPEC-013`, `VELO-SPEC-016`, `VELO-SPEC-017`

## 1. Propósito

Incorporar las tres estructuras de memoria y colecciones clave para construir árboles sintácticos (AST), grafos CFG, algoritmos in-place y tablas de símbolos en VELO puro rumbo al *self-hosting*:
1. **`Box<T>`** — propiedad única sobre un valor ubicado en heap con tamaño de puntero fijo, habilitando `enum` y `struct` recursivos seguros sin relajar `E0311` sobre recursión inline.
2. **`&mut [T]`** — vistas contiguas mutables cero-copia con verificación obligatoria de límites (`AbiStatus::IndexOutOfBounds = 9`) y exclusividad de préstamos verificada por el CFG/NLL (`E0403`/`E0404`).
3. **`HashSet<T>`** — conjunto determinista con orden de inserción preservado y hash FNV-1a de 64 bits sobre las mismas claves seguras que `HashMap<K, V>`.

## 2. `Box<T>` y Tipos Recursivos Seguros

### 2.1 Semántica de Propiedad y Layout
- `Box<T>` posee un valor único de tipo `T` en memoria heap (4 bytes en WASM, 8 bytes `ptr` en LLVM Nativo).
- `Box<T>` es **siempre no-`Copy` (semántica Move)**, incluso si `T` es `Copy` (`E0402` si se reutiliza tras moverlo).
- `Box<T>` **rompe ciclos de tamaño infinito** en `struct` y `enum`:
  - Válido: `enum Expr { Lit(Decimal), Add(Box<Expr>, Box<Expr>) }` y `struct Node { val: Int64, next: Option<Box<Node>> }`.
  - Prohibido (`E0311`): `enum Bad { SelfRec(Bad) }` y `struct Bad { next: Option<Bad> }`.
- Prohibido (`E0312`): almacenar referencias o slices dentro de `Box<T>` (ej. `Box<&Int64>`, `Box<&[T]>`).

### 2.2 API de `Box<T>`
- `Box::new(value: T) -> Box<T>` (o `Box::<T>::new(value)`).
- `b.as_ref() -> &T`: préstamo inmutable del contenido (trazado por procedencia CFG/NLL → `E0403` ante mutación/movimiento concurrente, `E0404` si se retorna referencia a un `Box` local).
- `b.as_mut() -> &mut T`: préstamo mutable del contenido (exige `let mut b` o `&mut Box<T>`, `E0401` si `b` es inmutable).
- `b.set(value: T) -> Unit`: reemplaza el contenido in-place en el heap (exige `let mut b` o `&mut Box<T>`, `E0401` si `b` es inmutable).
- `b.into_inner() -> T`: extrae el valor `T` consumiendo el Ownership de `b` (`E0402` si se vuelve a usar `b`).
- `*b -> T`: desreferencia por valor cuando `T` es `Copy` sin mover `b`; si `T` no es `Copy`, emite `E0402` sugiriendo `.as_ref()` o `.into_inner()`.

## 3. Slices Mutables `&mut [T]`

### 3.1 Sintaxis y Construcción
- Tipo: `&mut [T]` (`TypeExprKind::MutSlice` / `Type::MutSlice`).
- `&mut [T]` es **no-`Copy` (semántica Move)** para evitar aliasing mutable, y no puede almacenarse dentro de structs/enums/closures (`E0312`).
- Construcción:
  - `v.as_mut_slice() -> &mut [T]` sobre `let mut v: Vec<T>` o `&mut Vec<T>` (`E0401` si `v` es inmutable).
  - `v.slice_mut(start: Int64, end: Int64) -> &mut [T]` (bounds-checked → `AbiStatus::IndexOutOfBounds = 9`).
  - `ms[start..end] -> &mut [T]` (sub-slice mutable con verificación de límites).
- Re-préstamo inmutable: `ms.as_slice() -> &[T]`.

### 3.2 Operaciones y Seguridad CFG/NLL
- Lectura: `ms.len() -> Int64`, `ms.is_empty() -> Bool`, `ms.get(i) -> Option<T>`, `ms[i] -> T`, `for x in ms`.
- Mutación in-place:
  - `ms[i] = val` (escribe directamente en el buffer del `Vec` subyacente; trap `AbiStatus::IndexOutOfBounds = 9` si `i < 0 || i >= ms.len()`).
  - `ms.swap(i: Int64, j: Int64) -> Unit` (intercambia in-place dos elementos tras verificar límites de ambos índices; disponible también sobre `mut Vec<T>`).
  - Asignar `s[i] = val` o llamar `s.swap(i, j)` sobre un slice inmutable `&[T]` se rechaza estáticamente con **`E0401`**.
- Préstamos NLL:
  - Mientras `ms: &mut [T]` está vivo, leer o mutar el `Vec` original o crear un segundo `&mut [T]` emite **`E0403`**.
  - Retornar un `&mut [T]` que presta un `Vec` local emite **`E0404`**.
  - Tras el último uso de `ms` (NLL), el `Vec` original vuelve a ser utilizable y conserva las mutaciones in-place.

## 4. `HashSet<T>` Determinista

- Tipo genérico `HashSet<T>` (semántica Move, respaldado en `VELO IR` por la tabla determinista FNV-1a de 64 bits sin duplicar motores de hash).
- Tipos de elemento permitidos: `String`, los 8 tipos enteros (`Int8..UInt64`), `Bool` y `Decimal` canónico (`1.0 == 1.00`). Otros tipos (ej. `Float64`, structs) se rechazan con **`E0313`**.
- API:
  - `HashSet::<T>::new()` / `HashSet::new()` (con tipo contextual).
  - `s.insert(val: T) -> Bool` (`true` si era nuevo, `false` si ya existía; exige `let mut s`, `E0401`).
  - `s.contains(val: T) -> Bool` (presta `String` sin moverlo).
  - `s.remove(val: T) -> Bool` (`true` si existía y se eliminó; exige `let mut s`, `E0401`).
  - `s.len() -> Int64`, `s.is_empty() -> Bool`.
  - `s.to_vec() -> Vec<T>` y `for item in &s` / `for item in s` en orden estricto de inserción.

## 5. Criterios de Aceptación (`AT-25a..d`)

- `AT-25a`: Paridad bit-a-bit WASM vs LLVM (`O0`/`O1`) para `Box<T>` (primitivos, `Decimal`, structs con `as_mut`/`set`, `into_inner`, `*b`), `enum Expr` recursivo con evaluador de AST financiero exacto y lista enlazada `struct Node { val, next: Option<Box<Node>> }`.
- `AT-25b`: Paridad bit-a-bit WASM vs LLVM (`O0`/`O1`) para `&mut [T]` (`as_mut_slice`, `slice_mut`, sub-slicing `ms[a..b]`, `ms[i] = x`, `ms.swap(i, j)` con ordenamiento *in-place* reflejado en el `Vec` tras NLL) y `HashSet<T>` (`String`, `UInt32`, `Decimal` canónico `1.0 == 1.00`, `insert`/`contains`/`remove`/`to_vec`/`for`).
- `AT-25c`: Traps deterministas `AbiStatus::IndexOutOfBounds (9)` en ambos backends para `ms[i] = x`, `ms.swap(i, j)` y `v.slice_mut(a, b)` fuera de límites.
- `AT-25d`: Casos negativos estáticos: recursión directa sin `Box` (`E0311`), mutación de slice inmutable `&[T]` o `Box`/`HashSet` inmutable (`E0401`), uso tras `into_inner`/Move (`E0402`), aliasing mutable `&mut [T]` / `b.as_ref()` (`E0403`), retorno colgante de `&mut [T]` o `b.as_ref()` (`E0404`), `Box<&Int64>` / struct con `&mut [T]` (`E0312`) y `HashSet<Float64>` (`E0313`).
