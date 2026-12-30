# VELO-SPEC-033: Compilador *Self-Hosting* `veloc` Etapa 2 (Parte 1: `VELO IR` Tipado, Verificador de Invariantes IR, Emisor Binario WebAssembly 1.0 y Compilación Autónoma `veloc build` en VELO Puro)

- **ID:** `VELO-SPEC-033`
- **Versión:** `0.7.0-dev`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-SPEC-004`, `VELO-SPEC-005`, `VELO-SPEC-007`, `VELO-SPEC-022`, `VELO-SPEC-031`, `VELO-SPEC-032`

## 1. Propósito

Evolucionar a **`veloc`** desde un frontend/verificador estático (Etapa 1) hacia un **compilador real generador de código ejecutable en 100% VELO puro**, sin invocar al compilador Rust para compilar programas de usuario dentro de su alcance soportado:

1. **VELO IR en VELO Puro (`veloc/src/ir.velo`):** representación intermedia SSA sobre grafo de bloques básicos (`BasicBlock`) fiel a `VELO-SPEC-005`, con tipo `Decimal` de primera clase (128 bits base-10 parseados verbatim con aritmética entera `(hi, lo): (UInt64, UInt64)` sin jamás pasar por `Float32`/`Float64`), efectos preservados por función, lowering determinista AST→IR izquierda-a-derecha y verificador estricto **`verify_ir`**.
2. **Emisor Binario WebAssembly 1.0 (`veloc/src/wasm_bin.velo`):** codificador puro cero-dependencias que produce módulos `.wasm` válidos según WebAssembly Core Specification 1.0 (LEB128, secciones `Type`, `Import`, `Function`, `Memory`, `Global`, `Export`, `Code`, `Data`).
3. **Backend WebAssembly + WASI Preview 1 (`veloc/src/codegen_wasm.velo`):** traduce `IrModule` verificado a `.wasm` ejecutable directamente por **`wasmtime`**, incluyendo máquina de estados CFG multi-bloque (`loop` + `block` + `br_table`), gestión de heap lineal y motor exacto **`BigU512` / `Decimal128`** implementado íntegramente en instrucciones enteras WASM (`i32`/`i64`, cero floats) con los 6 modos de redondeo (`HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`).
4. **CLI Real `veloc build` / `veloc emit-ir` (`veloc/src/main.velo`):** compila archivos `.velo` directamente desde `veloc` (en WASM/WASI o LLVM Nativo) escribiendo binarios `.wasm` ejecutables y garantizando paridad de salida frente a Stage 0 (`velo run`).

## 2. Arquitectura Modular Ampliada (`veloc/src/`)

```text
veloc/src/
├── span.velo         # Spans y LineIndex (M28)
├── diag.velo         # Diagnósticos E/W y JSON RFC 8259 (M28–M29)
├── token.velo        # Léxico y TokenStream SoA (M28)
├── lexer.velo        # Lexer VELO-SPEC-001 (M28)
├── ast.velo          # AST tipado en arena (M28–M29)
├── parser.velo       # Parser Pratt + descenso recursivo (M28–M29)
├── checker.velo      # Verificador estático, decimal, mutabilidad y efectos (M29)
├── ir.velo           # [M30] VELO IR tipado, parser decimal 128b exacto, verify_ir y lower_ast_to_ir
├── wasm_bin.velo     # [M30] Codificador binario WebAssembly 1.0 en VELO puro
├── codegen_wasm.velo # [M30] Backend VELO IR -> .wasm WASI + runtime Decimal128/512b exacto
└── main.velo         # CLI: self-check, lex, parse, check, emit-ir, build
```

## 3. Contratos Técnicos

### 3.1 `veloc/src/ir.velo` — IR Tipada, Decimales Exactos, Verificador y Lowering
- **Tipos IR soportados:** `Unit`, `Bool`, `Int64`, `UInt64`, `UInt32`, `Decimal` (128-bit exacto), `String`, `Result<T, E>`, `Money`, `RoundingMode`, `DecimalError`, `Error`.
- **Literales decimales exactos:** `parse_decimal_literal_128(raw)` convierte texto decimal (incluyendo notación científica y separadores `_`) a `(lo: UInt64, hi: UInt64, scale: Int64, neg: Int64)` en aritmética entera pura base-10 hasta 38 dígitos; nunca invoca `Float64`.
- **Invariantes verificados por `verify_ir(&IrModule, &mut DiagBag) -> Bool` (`E0901`):**
  - Cada función tiene al menos un bloque (`bb0`).
  - Todo bloque básico finaliza con un terminador válido (`RETURN`, `JUMP`, `BRANCH`, `TRAP`) cuyos bloques destino existen dentro de esa función.
  - Todo `ValueId` referenciado pertenece a una instrucción emitida válida y de tipo exactamente compatible con el operador consumidor.
  - Ninguna operación decimal (`DEC_*`) acepta operandos no decimales ni flotantes.
  - El tipo de `IR_TERM_RETURN(v)` coincide exactamente con el tipo de retorno declarado de la función.
- **Alcance AST→IR de Parte 1 y Diagnóstico Explícito (`E0701`):**
  - Cubre constantes `const`, funciones y llamadas directas (incluyendo recursión), variables `let` / `let mut`, reasignaciones, `if` / `else if` / `else` (expresión y sentencia), bucles `while` / `loop` / `for i in start..end`, `break` / `continue`, `return`, enteros `Int64`/`UInt64` y operaciones bit a bit, aritmética y comparación `Decimal` (`+`, `-`, `*`, `.div_exact`, `.div_round`, `.round`, `Decimal::from_i64`), `Money::<C>::new` y `.amount()`, `RoundingMode::*`, cadenas (`+`, `==`, `!=`, `.len()`), `Result<T, E>` (`Ok`, `Err`, `?`, `.is_ok()`, `.is_err()`, `.unwrap()`), `assert`, `discard` y `print`.
  - Si el programa contiene características planificadas para M31 (`struct` de usuario, `enum` definidos por usuario, `Vec<T>`, `HashMap`, *closures*, `extern "C"`), `lower_ast_to_ir` emite explícitamente **`E0701`** sin generar código silenciosamente incorrecto.

### 3.2 `veloc/src/wasm_bin.velo` y `veloc/src/codegen_wasm.velo`
- Emite encabezados WASM `\0\x61\x73\x6d\x01\x00\x00\x00` y las secciones estándar `1..11` sin dependencias externas.
- Memoria lineal WASI compatible con `VELO-SPEC-007` (región scratch `0x0000..0x03FF` con `POW10_TABLE` `10^0..10^18` y registros `BigU512` `S0..S7`, datos estáticos UTF-8 desde `0x0400`, puntero dinámico `__heap_ptr`).
- Runtime embebido exacto en opcodes `i32`/`i64` (cero `f32`/`f64`): `alloc`, `mem_copy`, `str_eq`, `str_concat`, `write_fd`, `trap`, `print_str`, `print_i64`, `print_u64`, `print_bool`, `print_dec`, `big_*` (512 bits), `dec_*` (128 bits + 6 modos de redondeo), `res_ok`/`res_err`/`res_unwrap`.

### 3.3 Interfaz CLI (`veloc/src/main.velo`)
- `veloc emit-ir <archivo.velo>`: valida sintaxis/tipos y emite JSON determinista con versión IR, conteo de funciones, bloques básicos, instrucciones, decimales y estado `ir_verified`.
- `veloc build <archivo.velo> [-o <salida.wasm>] [--emit-ir]`: requiere `--allow-fs` y `--allow-env`; compila de extremo a extremo y escribe `<salida.wasm>` (por defecto `<base>.wasm`) mediante `std::fs::write_bytes`, retornando código `0` y resumen JSON RFC 8259 con `sha256_wasm` y `wasm_bytes` si todo fue exitoso, o código `1` ante errores semánticos/IR/codegen sin escribir binario corrupto.

## 4. Criterios de Aceptación (`AT-37a..d`)

- `AT-37a` (**Tests Unitarios, IR & Formato**): `velo check`/`test`/`fmt --check` sobre `veloc/src/` pasa limpiamente; `veloc self-check` verifica lowering, `verify_ir` positivo y rechazo de IR corrupta (`E0901`), `wasm_bin.velo` válido y emisión `.wasm` con paridad WASM vs Nativo.
- `AT-37b` (**Compilación Real Ejecutable bajo `wasmtime` y Paridad Stage 0**): binarios `veloc` (tanto en WASM como en LLVM Nativo) ejecutan `veloc build` sobre múltiples programas VELO reales (Hola Mundo, aritmética decimal exacta `0.1 + 0.2 == 0.3` + `div_round HALF_EVEN`/`HALF_UP` + `Money<USD>`, bucles `for`/`while`, recursión `fibonacci`, cadenas y propagación `Result` con `?`), y los `.wasm` generados por `veloc` ejecutan directamente bajo `wasmtime` produciendo `stdout` y códigos de salida **idénticos bit-a-bit** a `velo run` (Stage 0), sin instrucciones `f32`/`f64` en código decimal.
- `AT-37c` (**Casos Negativos y Fronteras Explícitas**): errores semánticos (`E0305`, `E0306`, `E0401`) abortan con salida `1` sin producir `.wasm`; construcciones de Etapa 2 Parte 2 reportan `E0701` explícito; `veloc build` sin `--allow-fs` falla limpiamente bajo *Default Deny*.
- `AT-37d` (**Documentación Bilingüe y Privacidad**): `SPECIFICATIONS/REGISTRY.md`, `README.{md,es.md}`, `docs/GETTING_STARTED.{md,es.md}`, `docs/LANGUAGE_TOUR.{md,es.md}` y `CHANGELOG.{md,es.md}` actualizados sin referencias personales.
