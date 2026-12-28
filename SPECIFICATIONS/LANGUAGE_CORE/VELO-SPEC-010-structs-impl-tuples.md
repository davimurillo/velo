# VELO-SPEC-010: Structs Nominales, Bloques `impl` y Tuplas (`v0.2.0`)

- **ID:** `VELO-SPEC-010`
- **Versión:** `0.2.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-SPEC-002`, `VELO-SPEC-003`, `VELO-SPEC-005`, `VELO-SPEC-008`, `VELO-ADR-006`

## 1. Propósito

Especificar el contrato léxico, sintáctico, semántico, de ownership/borrowing, de representación intermedia (VELO IR v0.2) y de generación de código dual (WebAssembly/WASI + LLVM Nativo) para:

1. **Structs nominales** (`struct Name { ... }`), literales de struct, lectura y mutación de campos (incluyendo campos anidados).
2. **Bloques `impl`** con funciones asociadas (`Type::fn(...)`) y métodos de instancia (`self`, `&self`, `&mut self`).
3. **Tuplas tipadas** (`(T0, T1, ...)`), literales de tupla, indexación estática (`.0`, `.1`) y mutación de elementos en tuplas mutables.

## 2. Gramática Formal (Extensión a `VELO-SPEC-002`)

```ebnf
Item           ::= ... | ImplDecl ;
ImplDecl       ::= "impl" Ident "{" { FnDecl } "}" ;

Param          ::= SelfParam | Ident ":" TypeExpr ;
SelfParam      ::= "&" "mut" "self" | "&" "self" | "self" ;

AssignTarget   ::= Ident { "." ( Ident | IntIndex ) } ;
AssignStmt     ::= AssignTarget "=" Expr ;

StructLit      ::= Ident "{" [ StructFieldInit { "," StructFieldInit } [ "," ] ] "}" ;
StructFieldInit::= Ident [ ":" Expr ] ;

TupleExpr      ::= "(" Expr "," [ Expr { "," Expr } [ "," ] ] ")" ;
PostfixAccess  ::= "." Ident | "." IntIndex ;
```

### Desambiguación sintáctica obligatoria
- Dentro de la condición de `if <cond> { ... }` y `while <cond> { ... }`, los literales de struct de nivel superior sin paréntesis están deshabilitados (`allow_struct_lit = false`) para eliminar toda ambigüedad entre `if flag { ... }` y `Flag { ... }`.
- La indexación encadenada de tuplas (ej. `nested.0.1`) donde el lexer produce un token `DecimalLiteral("0.1")` tras `.` se descompone determinísticamente en dos accesos sucesivos `.0` y `.1`.

## 3. Reglas Semánticas y de Tipos

1. **Tipado nominal estricto:** Dos structs con los mismos campos pero nombres distintos son tipos incompatibles (`E0301`).
2. **Construcción completa de structs (`E0309`):**
   - Todo literal `S { f1: e1, f2: e2 }` debe especificar **todos** los campos declarados en `S`, exactamente una vez cada uno, sin campos desconocidos ni duplicados.
   - **Orden de evaluación determinista (regla obligatoria de VELO):** Las expresiones de campo se evalúan estrictamente de izquierda a derecha en el orden escrito en el código fuente, antes de ensamblar los valores en el layout canónico de `S`.
3. **Tamaño finito (`E0311`):** Un `struct` no puede contenerse directa ni indirectamente a sí mismo por valor (ciclo de tipos de tamaño infinito).
4. **Propiedad de campos en v0.2 (`E0312`):** Los campos de un `struct` deben ser tipos con propiedad (*owned*), prohibiendo referencias `&T` / `&mut T` dentro de definiciones de `struct` mientras no existan anotaciones explícitas de lifetimes.
5. **Mutabilidad estricta (`E0401`):**
   - `s.field = val` y `t.0 = val` requieren que la raíz sea `let mut` o un parámetro/variable de tipo `&mut T`.
   - Llamar un método `fn m(&mut self, ...)` sobre `obj` requiere que `obj` sea mutable (`let mut` o `&mut T`); sobre una variable inmutable se rechaza con `E0401`.
6. **Bloques `impl` y `Self`:**
   - Dentro de `impl T`, el identificador de tipo `Self` resuelve a `T`.
   - Los métodos con receptor `self`, `&self` o `&mut self` se invocan mediante `obj.method(args)`.
   - Las funciones sin receptor `self` dentro de `impl T` son funciones asociadas y se invocan mediante `T::func(args)`.
   - Los efectos declarados en un método (`effects [...]`) participan de forma transitiva en `velo-effects` (*Default Deny*, `E0501`).
7. **Auto-dereferencia en lectura de campos y métodos:**
   - Si `r: &S` o `r: &mut S`, la expresión `r.field` lee el campo de `S` directamente.
   - Si `r: &mut S`, `r.field = val` escribe directamente en la instancia referenciada por `r`.

## 4. Ownership y Borrowing sobre Tipos Compuestos (Extensión a `VELO-SPEC-008`)

1. **Regla *Copy vs Move* por composición:**
   - Un `struct` o una tupla tiene semántica *Copy* si y solo si **todos** sus campos son *Copy*.
   - Si al menos un campo es no-*Copy* (por ejemplo, `String`), el tipo compuesto completo es **Move**: transferir su propiedad (asignación `let b = a`, paso por valor `consume(a)`, o método `fn consume(self)`) invalida usos posteriores de `a` con `E0402`.
2. **Exclusividad de préstamos (`E0403`):**
   - Invocar un método `&mut self` genera un préstamo mutable `InstKind::Borrow { local, mutable: true }` (o `BorrowField` en campos anidados). Si existe un préstamo activo sobre el dueño, `velo-ownership` emite `E0403`.
   - `FieldSet` sobre un local cuenta como escritura sobre dicho local: se rechaza con `E0403` si el local está prestado activamente y con `E0402` si fue movido.
3. **Semántica de valor sin aliasing oculto:**
   - Copiar o pasar por valor un `struct` o tupla produce una copia independiente (incluyendo structs anidados). Mutar `a.x` nunca muta una copia previa `b = a`.
   - Solo `&mut T` / `&mut self` comparte ubicación de memoria para mutación in-place controlada por el borrow checker.

## 5. VELO IR v0.2 (`VELO_IR_VERSION = (0, 2, 0)`)

- `IrModule` incorpora `structs: Vec<IrStructDef>` con `StructId(u32)` y la lista ordenada de campos `(name, IrType)`.
- `IrType` incorpora `Struct(StructId)` y `Tuple(Vec<IrType>)`.
- Nuevas instrucciones de IR:
  - `StructNew { struct_id: StructId, fields: Vec<ValueId> }`
  - `TupleNew(Vec<ValueId>)`
  - `FieldGet { base: ValueId, field_index: u32 }`
  - `FieldSet { local: LocalId, path: Vec<u32>, value: ValueId }`
  - `BorrowField { local: LocalId, path: Vec<u32>, mutable: bool }`
- El verificador obligatorio `verify_module` valida:
  - Aridad y tipo exacto de cada campo en `StructNew` y `TupleNew`.
  - Índice válido y tipo coincidente en `FieldGet`, `FieldSet` y `BorrowField`.
  - Mutabilidad del destino en `FieldSet` y `BorrowField { mutable: true }`.

## 6. Paridad de Backends (WASM/WASI y LLVM Nativo)

- **Layout determinista plano inline:** En ambos backends, los structs y tuplas anidan sus campos inline en el orden de declaración (sin punteros internos compartidos para sub-structs).
- **WASM/WASI:** Los valores compuestos residen en memoria lineal; las transferencias por valor clonan los bytes planos mediante el helper modular `mem_clone`, mientras que `Borrow`/`BorrowField` pasan el puntero lineal exacto sin clonar.
- **LLVM Nativo:** Cada `IrStructDef` emite un tipo nombrado `%VeloStruct_<id> = type { ... }`; las tuplas usan tipos agregados `{ ... }`; los valores viven en stack (`alloca`) y `&T`/`&mut T` de compuestos pasan `ptr` nativo con `getelementptr` directo. `Result<T, E>` soporta cualquier tipo `T` (incluyendo structs y tuplas) mediante `{ i32, i32, <llvm_T> }`.

## 7. Diagnósticos Nuevos

| Código | Severidad | Significado |
|---|---|---|
| `E0309` | Error | Error en construcción o acceso de campo de `struct` / índice de tupla (faltante, duplicado, desconocido o fuera de rango) |
| `E0311` | Error | Definición recursiva de `struct` con tamaño infinito |
| `E0312` | Error | Referencia `&T`/`&mut T` dentro de un campo de `struct` (no permitido en v0.2) |
