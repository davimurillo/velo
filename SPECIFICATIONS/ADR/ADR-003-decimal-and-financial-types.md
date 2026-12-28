# VELO-ADR-003: Motor Decimal Financiero Nativo, Literales `{decimal}`, División Explícita y `Money`

- **ID:** `VELO-ADR-003`
- **Versión:** `1.0.0`
- **Estado:** Aprobado
- **Fecha:** 2026-12-28

## Contexto

El motor decimal financiero es obligatorio desde VELO 0.1 (§6) y debe coexistir con la prohibición absoluta de conversiones implícitas (§5) y el requisito `0.1 + 0.2 == 0.3` sin `Float64` implícito.

## Decisión

1. **Familia de tipos decimales nativos:**
   - **`{decimal}` (compile-time):** Tipo abstracto de literal decimal sin anotación (`0.1`, `12.50`). Nunca pasa por `f32`/`f64`. Se unifica con `Decimal<P, S>`, `Decimal` o `BigDecimal` según contexto; sin anotación explícita se materializa a `Decimal`.
   - **`Decimal` (tipo decimal exacto por defecto):** Entero con signo base-10 de 128 bits (`mantissa: i128`, máx. 38 dígitos significativos, `|m| <= 10^38 - 1`) + `scale: u8` (`0..=38`). Valor exacto = `mantissa * 10^(-scale)`. La suma, resta y multiplicación calculan la escala exacta requerida sin pérdida silenciosa y detectan overflow explícitamente.
   - **`Decimal<P, S>` (precisión y escala fijas):** Tipo parametrizado estáticamente (`1 <= P <= 38`, `0 <= S <= P`) compatible con SQL `DECIMAL(P, S)` y COBOL `COMP-3`. Cualquier cambio que reduzca escala o pueda exceder `P` exige conversión explícita con modo de redondeo.
   - **`BigDecimal`:** Precisión arbitraria en heap (modelo especificado en `VELO-SPEC-004`, implementado progresivamente sobre `runtime/decimal` con allocators).
   - **`Float32` y `Float64`:** Únicamente por anotación o constructor/sufijo explícito; prohibida cualquier mezcla implícita con tipos decimales o enteros.

2. **División decimal no terminante (`DEC-03`):**
   - El operador `/` **está prohibido** sobre tipos decimales para eliminar cualquier ambigüedad de truncamiento o redondeo implícito.
   - Operaciones obligatorias explícitas:
     - `a.div_exact(b) -> Result<Decimal, DecimalError>` (retorna `Err(DecimalError::NonTerminating)` si la expansión base-10 no termina dentro de la precisión máxima, o `Err(DecimalError::DivisionByZero)`).
     - `a.div_round(b, scale, mode) -> Result<Decimal, DecimalError>` con `mode: RoundingMode` obligatorio entre `HALF_UP`, `HALF_EVEN`, `DOWN`, `UP`, `FLOOR`, `CEILING`.

3. **Tipos semánticos financieros (`DEC-06`):**
   - `Money<C: Currency>`: Moneda verificada en tiempo de compilación (p. ej. `Money<USD>`, `Money<EUR>`). Sumar o comparar monedas distintas es **error de compilación**. La conversión requiere una tasa explícita `Rate<From, To>` y modo de redondeo explícito.
   - `DynamicMoney`: Moneda conocida en tiempo de ejecución (`CurrencyCode` ISO-4217); las operaciones entre monedas distintas retornan `Result<DynamicMoney, MoneyError>`.
   - `Percentage` y `Rate`: Tipos nominales diferenciados sobre `Decimal` (no intercambiables implícitamente con `Decimal` crudo).

4. **Fuente única de verdad:** `runtime/decimal` implementa toda la aritmética decimal exacta en `#![no_std]` y es reutilizada directamente por el compilador para constant folding, garantizando cero divergencia compile-time vs runtime.
