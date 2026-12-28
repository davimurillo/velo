# VELO-SPEC-001: Estructura Léxica y Tokens

- **ID:** `VELO-SPEC-001`
- **Versión:** `0.1.0`
- **Estado:** `SPECIFIED`
- **Dependencias:** `VELO-ADR-003`, `VELO-ADR-004`

## 1. Codificación y Espacios en Blanco

- Todo archivo fuente `.velo` debe ser UTF-8 válido.
- Espacios en blanco horizontales: espacio (`U+0020`), tabulador (`U+0009`), retorno de carro (`U+000D`).
- Saltos de línea (`\n` o `\r\n`) son significativos para la terminación implícita de sentencias (`Newline`), salvo dentro de delimitadores `(...)`, `[...]` o tras operadores binarios pendientes (ver `VELO-SPEC-002`).

## 2. Comentarios

- Comentario de línea: `//` hasta el final de la línea (no consume el salto de línea).
- Comentario de bloque anidado: `/* ... */` (soporta anidamiento arbitrario; un bloque sin cerrar produce error léxico `E0002`).

## 3. Palabras Clave Reservadas

```text
fn        let       mut       return    if        else
while     loop      break     continue  match     struct
enum      trait     impl      type      pub       mod
import    as        true      false     effects   discard
assert    const     unsafe    profile
```

## 4. Identificadores

- Inicio: letra ASCII `[A-Za-z]` o `_`.
- Continuación: `[A-Za-z0-9_]`.
- `_` aislado es el token comodín (`Underscore`).

## 5. Literales Numéricos (Regla de Exactitud Decimal)

1. **Enteros (`IntLiteral`):**
   - Base 10: `[0-9]([0-9_]*[0-9])?` (p. ej. `0`, `42`, `1_000_000`).
   - Base 16: `0x[0-9a-fA-F_]+`, Base 2: `0b[01_]+`, Base 8: `0o[0-7_]+`.
   - Sufijos explícitos opcionales: `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`.
2. **Decimales exactos por defecto (`DecimalLiteral`):**
   - Sintaxis: `[0-9][0-9_]* '.' [0-9][0-9_]* ([eE] [+-]? [0-9][0-9_]*)?` o `[0-9][0-9_]* [eE] [+-]? [0-9][0-9_]*`.
   - **Invariante obligatorio:** El lexer almacena la secuencia textual exacta sin separadores `_` (nunca convierte el literal a `f32`/`f64`).
   - Ejemplo: `0.1` produce `DecimalLiteral("0.1")`; `12_345.6700` produce `DecimalLiteral("12345.6700")`.
3. **Flotantes explícitos (`Float32Literal`, `Float64Literal`):**
   - Requieren sufijo explícito obligatorio `f32` o `f64`: `0.1f32`, `3.14159f64`, `1e5f64`.
   - Un literal con punto decimal sin sufijo `f32`/`f64` **siempre** es `DecimalLiteral`.

## 6. Literales de Cadena (`StringLiteral`)

- Delimitados por `"..."`. No se permiten saltos de línea crudos sin escape.
- Secuencias de escape soportadas: `\n`, `\r`, `\t`, `\\`, `\"`, `\0`.
- Cadena sin cerrar produce `E0001`; escape inválido produce `E0003`.

## 7. Operadores y Delimitadores

| Categoría | Tokens |
|---|---|
| Aritméticos | `+`, `-`, `*`, `/`, `%` |
| Comparación | `==`, `!=`, `<`, `<=`, `>`, `>=` |
| Lógicos | `&&`, `||`, `!` |
| Asignación y flechas | `=`, `->`, `=>` |
| Referencia y propagación | `&`, `?` |
| Separadores | `:`, `::`, `,`, `.`, `;` |
| Delimitadores | `(`, `)`, `{`, `}`, `[`, `]` |

## 8. Diagnósticos Léxicos

- `E0001`: Literal de cadena sin cerrar.
- `E0002`: Comentario de bloque sin cerrar.
- `E0003`: Secuencia de escape inválida en cadena.
- `E0004`: Carácter inesperado en el archivo fuente.
- `E0005`: Literal numérico mal formado o sufijo desconocido.
