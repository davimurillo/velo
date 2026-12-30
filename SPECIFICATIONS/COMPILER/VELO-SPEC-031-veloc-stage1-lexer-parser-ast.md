# VELO-SPEC-031: Compilador *Self-Hosting* `veloc` Etapa 1 (Parte 1: Lexer, Parser, AST y Diagnósticos JSON en 100% VELO Puro)

- **ID:** `VELO-SPEC-031`
- **Versión:** `0.6.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-SPEC-001`, `VELO-SPEC-002`, `VELO-SPEC-004`, `VELO-SPEC-006`, `VELO-SPEC-012`, `VELO-SPEC-020`, `VELO-SPEC-022`, `VELO-SPEC-024`

## 1. Propósito

Iniciar la construcción real del compilador **self-hosted `veloc`** escrito **100% en VELO puro** (cero código Rust en `veloc/`), estructurado como un proyecto VELO multi-archivo canónico (`veloc/velo.toml` + `veloc/src/*.velo`) capaz de:

1. **Analizar léxicamente (Lexer completo `VELO-SPEC-001`)** cualquier archivo fuente `.velo` real preservando los literales decimales exactos en texto base-10 (sin jamás pasar por `Float64`), enteros con prefijos `0x`/`0b`/`0o` y sufijos `i8..u64`, flotantes explícitos `f32`/`f64`, strings con escapes UTF-8, comentarios `//` y `/* ... */` anidados, todos los operadores/delimitadores y spans exactos `(start, end, line, col)`.
2. **Analizar sintácticamente (Parser Pratt + Descenso Recursivo completo `VELO-SPEC-002`–`023`)** en un **AST tipado indexado en arena** (`Ast`) que representa todas las construcciones reales del lenguaje VELO `v0.5.0`/`v0.6.0` y queda listo para ser consumido directamente por el verificador de tipos y decimales exactos en **M29 (`VELO-SPEC-032`)**.
3. **Reportar diagnósticos estructurados deterministas** (texto y JSON RFC 8259) con códigos exactos de VELO (`E0001`–`E0005` en lexer, `E0101`–`E0103` en parser), recuperación multi-error sin bucles infinitos y paridad bit-a-bit entre los backends **WASM/WASI** y **LLVM Nativo**.
4. **Demostrar *self-parsing* real:** el binario `veloc` compilado debe lexear y parsear con **0 errores** tanto **todos sus propios archivos fuente (`veloc/src/*.velo`)** como programas reales complejos del repositorio (`examples/pqc_financial_vault.velo`, `examples/systems_arena_and_crypto.velo`, `examples/generics_and_traits.velo`, `examples/closures_and_slices.velo`, `examples/property_testing_financial.velo`, `standard_library/core/testing.velo`).

## 2. Arquitectura Modular de `veloc/`

```text
veloc/
├── velo.toml             # Manifiesto VPM del compilador self-hosted (`veloc` v0.6.0)
└── src/
    ├── span.velo         # `Span`, `LineIndex` (offset UTF-8 -> línea/columna 1-based)
    ├── diag.velo         # `DiagBag` (códigos `E0001..E0103`, salida texto y JSON RFC 8259)
    ├── token.velo        # Constantes `TK_*` (31 keywords, literales, 37 ops/puntuación) y `TokenStream` SoA
    ├── lexer.velo        # Lexer determinista `VELO-SPEC-001` sobre `Bytes`
    ├── ast.velo          # AST indexado en arena (`Ast`: ítems, parámetros, efectos, tipos, stmts, exprs, decimales) + serializador JSON
    ├── parser.velo       # Parser Pratt + descenso recursivo completo con recuperación multi-error y desambiguación `>>` / struct literals
    └── main.velo         # CLI ejecutable (`lex`, `parse`, `parse --ast`, `self-check`) + pruebas unitarias `fn test_*()`
```

## 3. Contratos Técnicos

### 3.1 Lexer (`veloc/src/lexer.velo`)
- Preserva los literales decimales (`0.1`, `19.99`, `1e-4`, `100_000.50`) exactamente como texto decimal limpio (`TK_DEC_LIT`) sin conversión a punto flotante binario.
- No consume `.` en `1.div_round(...)` ni en `0..10` salvo que el siguiente byte sea un dígito ASCII (`0..=9`).
- Soporta comentarios de línea `//` (incluidos docstrings `///`) y comentarios de bloque anidados `/* ... /* ... */ ... */`.
- Códigos de error exactos:
  - `E0001`: literal de cadena sin cerrar.
  - `E0002`: comentario de bloque `/*` sin cerrar.
  - `E0003`: secuencia de escape inválida en cadena.
  - `E0004`: carácter inesperado.
  - `E0005`: literal numérico o sufijo inválido (dígitos faltantes en `0x`/`0b`/`0o` o exponente, sufijo entero sobre decimal, sufijo desconocido).

### 3.2 AST (`veloc/src/ast.velo`) y Parser (`veloc/src/parser.velo`)
- **Ítems de nivel superior soportados:**
  - Atributos `#[repr(C)]`
  - `import path::mod`, `import path::mod as alias`, `import path::mod { Sym1, Sym2 }` (incluyendo listas multilínea)
  - `pub`, `extern "C" fn ...`, `extern "C" { fn ... }`
  - `fn nombre<T: B1 + B2>(params) -> Ret effects [e1.s1, e2] { ... }`
  - `struct Nombre<T> { pub campo: Tipo, ... }`
  - `enum Nombre<T> { VarUnit, VarTuple(T1, T2), ... }`
  - `trait Nombre<T> { fn firma(&self) -> Ret effects [...] }`
  - `impl<T: B> Target<T> { ... }` y `impl<T: B> Trait for Target<T> { ... }`
  - `const NOMBRE: Tipo = expr` y `type Alias = Tipo`
- **Tipos soportados:** rutas con genéricos (`Vec<Vec<UInt8>>` dividiendo `>>` correctamente, `Decimal<18, 2>`, `Money<USD>`), referencias (`&T`, `&mut T`), slices (`&[T]`, `&mut [T]`), punteros crudos (`*const T`, `*mut T`), tuplas `(A, B)` / `()`, funciones `fn(P1, P2) -> R`.
- **Sentencias soportadas:** `let [mut] nombre [: Tipo] = expr`, `return [expr]`, `if`/`else if`/`else`, `while`, `loop`, `for x in expr`, `break`, `continue`, `discard expr`, `assert(cond [, msg])`, `unsafe { ... }`, asignación `lhs = rhs` y sentencias de expresión.
- **Expresiones Pratt soportadas:** todos los niveles de precedencia (`||`, `&&`, `|`, `^`, `&`, `==`/`!=`, `<`/`<=`/`>`/`>=`, `<<`/`>>`, `+`/`-`, `*`/`/`/`%`, unarios `-`/`!`/`~`/`*`/`&`/`&mut`), postfijos (`.campo`, `.0` tupla, `.metodo(args)`, `::ruta::<T>`, `(args)`, `[idx]`, `[a..b]`, `?`), literales de struct con desambiguación en cabeceras `if`/`while`/`for`/`match`, literales de array/tupla, `match` con patrones (wildcard, literal, identificador, ruta/enum con payloads y tuplas), *closures* `|a, b: T| -> R { ... }` / `|| expr`, `if` expresión y `unsafe { ... }` expresión.
- **Códigos de error exactos del parser:** `E0101` (token esperado ausente), `E0102` (token inesperado), `E0103` (construcción/expresión/ítem inválido).

### 3.3 Interfaz CLI de `veloc` (`veloc/src/main.velo`)
- `veloc self-check` (o sin argumentos): ejecuta autocomprobación determinista interna (exactitud decimal, parseo completo y casos negativos `E0001`/`E0002`/`E0004`/`E0005`/`E0101`) sin requerir `--allow-fs`.
- `veloc lex <archivo.velo>`: requiere `--allow-fs` y `--allow-env` (o `--env`), lee el archivo con `std::fs::read_to_string`, calcula SHA-256 (`std::hash::sha256_hex`) y emite JSON determinista con conteo de tokens, decimales preservados y diagnósticos.
- `veloc parse [--ast] <archivo.velo>`: lexea y parsea el archivo completo al `Ast`, emite JSON determinista con conteos por categoría (`items`, `functions`, `structs`, `enums`, `traits`, `impls`, `imports`, `consts`, `type_aliases`, `externs`, `stmts`, `exprs`, `decimal_literals`, `diagnostics`, `ok`), más la lista de declaraciones con firmas y efectos cuando se pasa `--ast`. Si hay errores de lex/parse, finaliza con código de salida `1` (`std::process::exit(1)`).

## 4. Criterios de Aceptación (`AT-35a..d`)

- `AT-35a`: Compilación limpia (`velo check`, `velo build`, `velo build --target native`), formateo canónico (`velo fmt --check veloc/src`), documentación (`velo doc veloc/src`), ejecución de `velo test veloc/src/main.velo` y ejecución de `veloc self-check` con paridad bit-a-bit entre **WASM/WASI** y **LLVM Nativo**.
- `AT-35b` (**Self-Parsing Real**): `veloc parse --ast` (tanto en `.wasm` como en binario nativo LLVM) lexea y parsea con **0 errores** (`"ok":true`) **los 7 archivos fuente propios de `veloc/src/*.velo`** (`span`, `diag`, `token`, `lexer`, `ast`, `parser`, `main`), produciendo JSON bit-a-bit idéntico en ambos backends.
- `AT-35c` (**Cobertura del Lenguaje Real**): `veloc parse` en WASM y LLVM Nativo lexea y parsea con **0 errores** programas reales de producción del repositorio: `examples/decimal_exact.velo`, `examples/generics_and_traits.velo`, `examples/closures_and_slices.velo`, `examples/structured_concurrency.velo`, `examples/systems_arena_and_crypto.velo`, `examples/pqc_financial_vault.velo`, `examples/property_testing_financial.velo` y `standard_library/core/testing.velo`.
- `AT-35d` (**Casos Negativos y Recuperación Multi-Error**): `veloc` detecta con códigos, líneas y columnas exactas y código de salida `1` errores léxicos (`E0001` cadena sin cerrar, `E0002` comentario de bloque sin cerrar, `E0003` escape inválido, `E0004` carácter ilegal, `E0005` sufijo entero sobre decimal) y errores sintácticos (`E0101`/`E0102`/`E0103`), recuperándose para reportar múltiples errores en una sola pasada y emitiendo JSON válido idéntico en WASM y LLVM Nativo.
