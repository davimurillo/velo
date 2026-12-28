# VELO-SPEC-003: Sistema de Tipos y Reglas Semánticas v0.1

- **ID:** `VELO-SPEC-003`
- **Versión:** `0.1.0`
- **Estado:** `SPECIFIED`
- **Dependencias:** `VELO-SPEC-002`, `VELO-SPEC-004`, `VELO-ADR-003`, `VELO-ADR-004`

## 1. Principios del Sistema de Tipos

1. **Tipado estático fuerte y nominal:** Dos tipos con distinta identidad nominal nunca son intercambiables aunque compartan representación interna (p. ej., `Money<USD>` vs `Money<EUR>`, `Percentage` vs `Decimal`).
2. **Cero conversiones implícitas:** Ningún tipo numérico se convierte automáticamente a otro, incluso si parece seguro (p. ej., `Int32` NO se convierte implícitamente a `Int64`, `Int64` NO se convierte a `Decimal`, `Decimal` NO se convierte a `Float64`, `Float32` NO se convierte a `Float64`).
3. **Inferencia local segura y bidireccional:**
   - Los literales enteros sin sufijo poseen tipo compile-time `{integer}`, que unifica con un tipo entero esperado en contexto o se materializa por defecto a `Int64` tras verificar rango.
   - Los literales decimales sin sufijo poseen tipo compile-time `{decimal}`, que unifica con `Decimal`, `Decimal<P, S>` o `BigDecimal` esperado en contexto, o se materializa por defecto a `Decimal`.
   - Un literal `{decimal}` **nunca** se materializa a `Float32` ni `Float64`.

## 2. Tipos Primitivos y Predefinidos v0.1

| Familia | Tipos |
|---|---|
| Enteros con signo | `Int8`, `Int16`, `Int32`, `Int64` |
| Enteros sin signo | `UInt8`, `UInt16`, `UInt32`, `UInt64` |
| Decimales financieros (nativos) | `Decimal`, `Decimal<P, S>`, `BigDecimal` |
| Flotantes (solo explícitos) | `Float32`, `Float64` |
| Financieros semánticos | `Money<C>`, `DynamicMoney`, `Currency`, `Percentage`, `Rate<From, To>` |
| Lógicos y texto | `Bool`, `String` |
| Estructurales de control | `Unit` (valor `()`), `Never`, `Result<T, E>`, `Option<T>`, `Error`, `DecimalError`, `RoundingMode` |

## 3. Reglas Semánticas Obligatorias

### 3.1 Inmutabilidad y Mutabilidad
- `let x = expr` declara una variable **inmutable**. Toda asignación `x = new_expr` emite error `E0401`.
- `let mut x = expr` declara una variable **mutable**. Las asignaciones deben preservar exactamente el tipo de `x`.

### 3.2 Orden de Evaluación Determinista
- Todos los operandos binarios `lhs op rhs` evalúan primero `lhs` por completo y luego `rhs` (excepto cortocircuito en `&&` y `||`, que igualmente evalúan `lhs` primero).
- En llamadas `f(a, b, c)` y métodos `recv.m(a, b)`, la evaluación es estrictamente izquierda a derecha: `recv`, luego `a`, luego `b`, luego `c`.
- La precedencia de operadores controla únicamente el agrupamiento aritmético, nunca el orden de evaluación de efectos: en `f() + g() * h()`, primero se ejecuta `f()`, luego `g()`, luego `h()`, luego la multiplicación y por último la suma.

### 3.3 Gestión de `Result<T, E>`
- Toda sentencia expresión cuyo tipo sea `Result<T, E>` y no se asigne, retorne ni descarte explícitamente emite advertencia `W0101`.
- `let _ = expr` sobre un `Result<T, E>` **también** emite `W0101` para impedir descartes silenciosos accidentales.
- `discard(expr)` o `expr.discard()` indica descarte intencional explícito y suprime `W0101`.
- Con `--deny unused-result`, `W0101` se eleva a error de compilación.

### 3.4 Conversión Explícita
- Las conversiones explícitas entre enteros o hacia `Decimal` requieren invocación explícita (`Decimal::from_i64(n)`, `Int64::from_i32(n)`, o `expr as TargetType` únicamente para conversiones declaradas válidas en esta especificación).
- Mezclar `Decimal` con `Float32`/`Float64` en operadores binarios es siempre error `E0302`.
- Usar `/` sobre `Decimal`, `Decimal<P, S>`, `BigDecimal` o `Money` es siempre error `E0305` (debe usarse `div_exact` o `div_round` con `RoundingMode`).
