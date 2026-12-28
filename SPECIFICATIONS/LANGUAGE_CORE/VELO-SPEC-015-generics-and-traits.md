# VELO-SPEC-015: Generics Monomorfizados, `trait`, `impl Trait for Type` y Trait Bounds (`v0.3.0`)

- **ID:** `VELO-SPEC-015`
- **Versión:** `0.3.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-007`, `VELO-SPEC-002`, `VELO-SPEC-003`, `VELO-SPEC-008`, `VELO-SPEC-010`, `VELO-SPEC-011`, `VELO-SPEC-012`

## 1. Propósito

Especificar la sintaxis, reglas de tipado estático, validación de contratos `trait` / `impl Trait for Type`, *trait bounds* en parámetros de tipo y monomorfización determinista para funciones, `struct`, `enum` y bloques `impl` genéricos con paridad bit-a-bit entre WebAssembly/WASI y LLVM Nativo.

## 2. Gramática Formal (Extensión a `VELO-SPEC-002`)

```ebnf
Item            ::= ...
                  | TraitDecl
                  | ImplDecl ;

TypeParamList   ::= "<" TypeParam { "," TypeParam } [ "," ] ">" ;
TypeParam       ::= Ident [ ":" Ident { "+" Ident } ] ;

TraitDecl       ::= [ "pub" ] "trait" Ident [ TypeParamList ] "{" { TraitMethodSig } "}" ;
TraitMethodSig  ::= "fn" Ident "(" [ ParamList ] ")" [ "->" TypeExpr ] [ EffectsClause ] [ ";" ] ;

ImplDecl        ::= "impl" [ TypeParamList ]
                    ( Ident "for" Ident [ TypeArgList ]
                    | Ident [ TypeArgList ] )
                    "{" { FunctionDecl } "}" ;
```

## 3. Reglas Semánticas de `trait` e `impl Trait for Type`

1. **Declaración de `trait`:**
   - Un `trait` declara un conjunto nominal de firmas de métodos (instancia con `self` / `&self` / `&mut self` o asociados sin receptor).
   - Dentro de las firmas de un `trait`, `Self` representa al tipo concreto que implementará el `trait`.
   - Métodos duplicados dentro de un mismo `trait` producen `E0202`.
2. **Implementación explícita `impl Trait for Type`:**
   - Tanto `Trait` como `Type` (que puede ser un `struct`, `enum` o tipo núcleo como `Int64`, `Decimal`, `Bool`, `String`, o un tipo genérico `Boxed<T>`) deben estar definidos (`E0203`).
   - No se permiten implementaciones duplicadas del mismo `Trait` para el mismo `Type` (`E0322`).
   - **Completitud (`E0320`):** Toda implementación debe proveer todos los métodos requeridos por el `trait`.
   - **Conformidad de firma y efectos (`E0321`):**
     - No se permiten métodos extra que no pertenezcan al `trait`.
     - El receptor (`self`, `&self`, `&mut self` o asociado), aridad, tipos de parámetros y tipo de retorno (con `Self` sustituido por el tipo objetivo) deben coincidir exactamente.
     - Los efectos declarados por la implementación deben ser un subconjunto cubierto por los efectos permitidos en la firma del `trait` (respetando *Default Deny*).
3. **Despacho estático:**
   - Los métodos implementados mediante `impl Trait for Type` son invocables con sintaxis `valor.metodo(...)` o `Tipo::metodo(...)` sin *vtable* ni indirección dinámica.

## 4. Generics Monomorfizados y Trait Bounds

1. **Entidades genéricas admitidas:**
   - `struct Nombre<T, U: Bound> { ... }`
   - `enum Nombre<L, R> { ... }`
   - `fn nombre<T: Bound1 + Bound2>(...) -> ... { ... }`
   - `impl<T: Bound> Nombre<T> { ... }` y `impl<T: Bound> Trait for Nombre<T> { ... }`
2. **Instanciación explícita e inferida:**
   - Tipos explícitos: `Pair<Int64, Decimal>`, `Either<String, Decimal>`.
   - Constructores y llamadas explícitas (*turbofish*): `identity::<Decimal>(19.99)`, `Pair::<Int64, Decimal>::new(1, 2.5)`, `Either::<String, Decimal>::Right(10.0)`.
   - Inferencia local determinista en llamadas genéricas (`identity(19.99)` infiere `T = Decimal`; `total_weight(&inv1, &inv2)` infiere `T = Invoice`) y en patrones `match` sobre `enum` genéricos (`Either::Left(x)`).
   - Cuando un parámetro de tipo no pueda inferirse unívocamente, el compilador exige anotación explícita con **`E0324`**.
3. **Verificación de *Trait Bounds* (`E0323`):**
   - Cada restricción `T: TraitA + TraitB` se valida contra los tipos concretos instanciados (incluyendo `impl` genéricos con sus propios *bounds* transitivos).
   - Si un tipo concreto no implementa un `trait` exigido por un *bound*, se emite **`E0323`** señalando el tipo concreto, el `trait` faltante y el sitio de instanciación.
4. **Propiedad, Recursión y Fronteras:**
   - La clasificación `Copy` vs `Move` de toda instanciación genérica es estructural (p. ej. `Pair<Int64, Decimal>` es `Copy`; `Pair<String, Decimal>` es `Move` bajo `E0402`).
   - La profundidad de monomorfización recursiva está acotada (`MAX_MONO_DEPTH = 32`, diagnóstico **`E0325`**).
   - La aridad incorrecta de argumentos de tipo en una instanciación emite **`E0303`**.

## 5. Diagnósticos de `VELO-SPEC-015`

| Código | Descripción |
|---|---|
| `E0320` | Método requerido de `trait` faltante en `impl Trait for Type` |
| `E0321` | Método inexistente en el `trait` o firma/receptor/efectos incompatibles en `impl Trait for Type` |
| `E0322` | Implementación duplicada de `impl Trait for Type` |
| `E0323` | Tipo concreto no satisface el *trait bound* `T: Trait` requerido |
| `E0324` | No se puede inferir parámetro de tipo genérico; especificar argumentos explícitamente |
| `E0325` | Profundidad máxima de monomorfización excedida (instanciación genérica recursiva infinita) |
