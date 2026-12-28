# VELO-SPEC-013: Colecciones Seguras (`Vec<T>`), `String` Dinámico, Bucle `for`, `Percentage`, `DynamicMoney` y `runtime/memory` (`v0.2.0`)

- **ID:** `VELO-SPEC-013`
- **Versión:** `0.2.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-SPEC-004`, `VELO-SPEC-005`, `VELO-SPEC-008`, `VELO-SPEC-010`, `VELO-SPEC-011`, `VELO-ADR-006`

## 1. Propósito

Especificar colecciones dinámicas seguras con verificación obligatoria de límites (*bounds checking*), operaciones de cadenas dinámicas, el bucle `for ... in`, los tipos financieros `Percentage` y `DynamicMoney`, y el núcleo `#![no_std]` de `runtime/memory` (Arena determinista + crecimiento geométrico de Owned Heap) con paridad bit-a-bit entre WebAssembly/WASI y LLVM Nativo.

## 2. Gramática Formal (Extensión a `VELO-SPEC-002`)

```ebnf
Stmt          ::= ... | ForStmt ;
ForStmt       ::= "for" Ident "in" Expr [ ".." Expr ] Block ;

AssignTarget  ::= Ident { "." ( Ident | IntIndex ) }
                | Ident "[" Expr "]" ;

Expr          ::= ...
                | "[" [ Expr { "," Expr } [ "," ] ] "]"   (* Array/Vec literal *)
                | Expr "[" Expr "]" ;                      (* Bounds-checked index *)
```

Nuevos tokens en `VELO-SPEC-001`: `for` (`KwFor`), `in` (`KwIn`) y `..` (`DotDot`).

## 3. Colecciones Seguras (`Vec<T>`) y Bounds Checking Obligatorio

1. **Construcción:**
   - Literal homogéneo `[e1, e2, ...]` infiere `Vec<T>` evaluando elementos estrictamente de izquierda a derecha.
   - Literal vacío `[]` infiere `Vec<T>` desde anotación contextual (`let mut xs: Vec<Decimal> = []`), o mediante `Vec::<T>::new()`.
2. **Propiedad y Mutabilidad (`VELO-SPEC-008`):**
   - `Vec<T>` tiene semántica **Move** (no-*Copy*). Transferir `v` por valor invalida usos posteriores (`E0402`).
   - Mutar mediante `v.push(x)`, `v.pop()` o `v[i] = x` requiere `let mut v` o `&mut Vec<T>` (`E0401`) y se rechaza si existe un préstamo activo sobre `v` (`E0403`).
3. **Métodos y Acceso Seguro:**
   - `.len() -> Int64`, `.is_empty() -> Bool` (prestan el vector sin moverlo).
   - `.push(val: T) -> Unit` (crecimiento geométrico determinista en Owned Heap).
   - `.pop() -> Option<T>` (`None` si vacío, `Some(elem)` en caso contrario).
   - `.get(idx: Int64) -> Option<T>` (`None` si `idx < 0 || idx >= len`, sin trap).
   - Indexación `v[idx]` y asignación `v[idx] = val`: verificación obligatoria `0 <= idx < len`; cualquier acceso fuera de rango detiene determinísticamente con **`AbiStatus::IndexOutOfBounds` (`9`)** en ambos backends.

## 4. Bucle `for` (`Range` y Colecciones)

- `for i in start..end { ... }`: `start` y `end` deben ser `Int64` y se evalúan una sola vez de izquierda a derecha; itera el rango semiabierto `[start, end)`.
- `for item in collection { ... }`: itera elementos de `Vec<T>` / `&Vec<T>` / `&mut Vec<T>` prestando la colección durante el bucle (sin moverla y bloqueando mutaciones concurrentes vía `E0403`).
- `break` sale inmediatamente del bucle; `continue` avanza el índice antes de evaluar la condición del encabezado.

## 5. `String` Dinámico

- Concatenación explícita `a + b` sobre `String` (presta ambos operandos sin moverlos y asigna una nueva cadena UTF-8 exacta).
- `.len() -> Int64` (longitud en bytes UTF-8).
- `.is_empty() -> Bool`.
- `.contains(sub: String) -> Bool` (búsqueda exacta de subcadena UTF-8).

## 6. Tipos Financieros `Percentage` y `DynamicMoney`

- **`Percentage`:**
  - `Percentage::new(value: Decimal)` (p. ej. `18.0` para `18%`).
  - `.value() -> Decimal`, `.as_ratio() -> Decimal` (`value / 100` exacto), `.of(amount: Decimal, scale: Int64, mode: RoundingMode) -> Result<Decimal, DecimalError>`.
- **`DynamicMoney`:**
  - `DynamicMoney::new(currency: String, amount: Decimal)`.
  - `.currency() -> String`, `.amount() -> Decimal`.
  - `.add(other: DynamicMoney) -> Result<DynamicMoney, DecimalError>` y `.sub(other: DynamicMoney) -> Result<DynamicMoney, DecimalError>`: verifican igualdad exacta de código de moneda en runtime; si difieren, retornan `Err` con estado **`AbiStatus::CurrencyMismatch` (`6`)**.

## 7. `runtime/memory` (`#![no_std]`) y ABI `VELO_ABI_V0_2`

- `velo-rt-memory` implementa `BumpArena` determinista sin `unsafe` y la política de crecimiento geométrico `next_capacity`.
- `velo-rt-ffi` expone las primitivas aditivas `VELO_ABI_V0_2`:
  - `velo_abi_v0_2_vec_new`, `velo_abi_v0_2_vec_len`, `velo_abi_v0_2_vec_push`, `velo_abi_v0_2_vec_elem_ptr`, `velo_abi_v0_2_vec_pop_ptr`.
  - `velo_abi_v0_2_str_concat`, `velo_abi_v0_2_str_contains`.
