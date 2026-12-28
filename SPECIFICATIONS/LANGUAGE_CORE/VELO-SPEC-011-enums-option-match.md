# VELO-SPEC-011: Enums con Datos (ADTs), `Option<T>` y `match` Exhaustivo (`v0.2.0`)

- **ID:** `VELO-SPEC-011`
- **Versión:** `0.2.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-SPEC-002`, `VELO-SPEC-003`, `VELO-SPEC-005`, `VELO-SPEC-008`, `VELO-SPEC-010`, `VELO-ADR-006`

## 1. Propósito

Especificar tipos algebraicos de suma (`enum` con variantes unitarias y con payload), `Option<T>` ejecutable de primera clase, `match` sobre `enum`/`Option`/`Result`/primitivos con verificación estática de exhaustividad obligatoria, igualdad de cadenas (`String == String`) y representación determinista en VELO IR v0.2 con paridad bit-a-bit entre WebAssembly/WASI y LLVM Nativo.

## 2. Gramática Formal (Extensión a `VELO-SPEC-002` y `VELO-SPEC-010`)

```ebnf
EnumDecl       ::= [ "pub" ] "enum" Ident "{" { VariantDecl [ "," ] } "}" ;
VariantDecl    ::= Ident [ "(" TypeExpr { "," TypeExpr } [ "," ] ")" ] ;

MatchExpr      ::= "match" ExprNoStructLit "{" { MatchArm } "}" ;
MatchArm       ::= Pattern "=>" Expr [ "," ] ;

Pattern        ::= "_"
                 | "true" | "false"
                 | [ "-" ] IntLiteral
                 | StringLiteral
                 | "None"
                 | "Some" "(" PatternBind ")"
                 | "Ok" "(" PatternBind ")"
                 | "Err" "(" PatternBind ")"
                 | Ident "::" Ident [ "(" PatternBind { "," PatternBind } [ "," ] ")" ]
                 | Ident ;
PatternBind    ::= "_" | Ident ;
```

- La expresión discriminada de `match <scrutinee> { ... }` deshabilita literales de struct de nivel superior (`allow_struct_lit = false`), eliminando toda ambigüedad entre `match status { ... }` y `Status { ... }`.
- `match` es una expresión tipada: todos los brazos no divergentes deben producir el mismo tipo (las ramas con `return`/`break`/`continue` tipan como `Never`).

## 3. Reglas Semánticas y de Tipos

1. **Enums nominales y bloques `impl`:**
   - Las variantes de `enum E` pueden ser unitarias (`E::Pending`) o transportar uno o más valores posicionales (`E::Settled(Money<USD>)`, `E::Split(Money<USD>, Money<USD>)`).
   - Los bloques `impl E { ... }` permiten funciones asociadas y métodos `self`, `&self`, `&mut self` sobre enums, igual que sobre structs (`VELO-SPEC-010`).
   - Variantes duplicadas se rechazan con `E0202`; payloads con referencias `&T`/`&mut T` con `E0312`; recursión de tamaño infinito entre structs y enums con `E0311`.
2. **`Option<T>` de primera clase:**
   - Constructores: `Some(expr)` y `None` (con inferencia contextual desde anotación de tipo, retorno de función, parámetro o campo de struct).
   - Métodos integrados: `.is_some() -> Bool`, `.is_none() -> Bool`, `.unwrap() -> T` (trap determinista con `AbiStatus::UnwrapNone = 10` si es `None`), y `.unwrap_or(default: T) -> T`.
3. **Verificación de Exhaustividad Obligatoria (`E0310`) y Brazos Inalcanzables (`W0102`):**
   - Cualquier brazo colocado después de un comodín `_` o un enlace general `ident` (o un patrón de variante/literal ya cubierto) emite la advertencia **`W0102`** (*unreachable match arm*).
   - `match` sobre `enum E`: debe cubrir todas las variantes declaradas en `E` o terminar en `_`/binding; si falta alguna variante, emite error **`E0310`** indicando explícitamente las variantes faltantes.
   - `match` sobre `Option<T>`: debe cubrir `Some(...)` y `None` (o `_`/binding), de lo contrario **`E0310`**.
   - `match` sobre `Result<T, E>`: debe cubrir `Ok(...)` y `Err(...)` (o `_`/binding), de lo contrario **`E0310`**.
   - `match` sobre `Bool`: debe cubrir `true` y `false` (o `_`/binding), de lo contrario **`E0310`**.
   - `match` sobre tipos de dominio abierto (`Int*`, `String`, `Decimal`): requiere un brazo comodín `_` o binding general, de lo contrario **`E0310`**.
4. **Igualdad exacta de cadenas (`String`):**
   - `==` y `!=` sobre `String` comparan contenido UTF-8 byte a byte en ambos backends (nunca direcciones de puntero).

## 4. Ownership y Borrowing sobre ADTs

- Un `enum` es *Copy* si y solo si **todos** los campos de **todas** sus variantes son *Copy*.
- `Option<T>` es *Copy* si y solo si `T` es *Copy*.
- Un `enum` o `Option<T>` con algún payload no-*Copy* (p. ej., `String`) sigue semántica *Move* verificada por `velo-ownership` (`E0402`, `E0403`).
- Hacer `match` sobre una referencia `&E` / `&mut E` (auto-deref de discriminante y payload) no mueve al propietario.

## 5. VELO IR v0.2 y Paridad Dual (WASM + LLVM)

- `IrModule` añade `enums: Vec<IrEnumDef>` (`EnumId(u32)`).
- `IrType` añade `Enum(EnumId)` y `Option(Box<IrType>)` (ambos agregados con semántica de valor).
- Nuevas instrucciones de IR verificadas en `verify_module`:
  - `EnumNew { enum_id: EnumId, variant: u32, fields: Vec<ValueId> }`
  - `EnumTag(ValueId)` -> `I64` / `i32` (tag `0..variants.len()`)
  - `EnumField { base: ValueId, variant: u32, field_index: u32 }`
  - `MakeSome(ValueId)`, `MakeNone`, `OptionIsSome(ValueId)`, `OptionUnwrap(ValueId)`
  - `StrEq(ValueId, ValueId)` -> `Bool`
- **Layout determinista:**
  - **WASM/WASI:** bloque lineal plano inline `(tag: i32 @ 0, payload alineado desde offset 4/8)`. Copias por valor usan `mem_clone`; préstamos pasan el puntero directo sin clonar. `StrEq` compara longitudes y bytes en memoria lineal.
  - **LLVM Nativo:** cada enum define `%VeloEnum_<id> = type { i32, i32, [W x i64] }` y structs de variante `%VeloEnum_<id>_v<k> = type { i32, i32, ... }` con payload alineado a 8 bytes; `Option<T>` usa `{ i32, T }` (`0 = None`, `1 = Some`). `StrEq` invoca `velo_abi_v0_2_str_eq` en `velo-rt-ffi`.
- **ABI aditiva (`VELO_ABI_V0_2`):**
  - `AbiStatus::UnwrapNone = 10` (mantiene congelados `0..=9`).

## 6. Diagnósticos Nuevos

| Código | Severidad | Significado |
|---|---|---|
| `E0310` | Error | Expresión `match` no exhaustiva (faltan variantes o brazo comodín `_`) |
| `W0102` | Warning | Brazo `match` inalcanzable (sombreado por un brazo anterior o comodín) |
