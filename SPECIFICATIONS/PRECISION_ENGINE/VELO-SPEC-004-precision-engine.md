# VELO-SPEC-004: Motor Decimal Financiero Nativo y Tipos Semánticos

- **ID:** `VELO-SPEC-004`
- **Versión:** `0.1.0`
- **Estado:** `SPECIFIED`
- **Dependencias:** `VELO-ADR-003`

## 1. Principio de Cero Punto Flotante

Ninguna ruta de cálculo, parseo, comparación, redondeo ni formateo del motor decimal puede emplear `f32`, `f64` ni instrucciones IEEE-754 binarias. Toda la aritmética se ejecuta en enteros exactos base 10 y es determinista bit-a-bit entre plataformas.

## 2. Representación de `Decimal` (Exacto 128 bits)

- **Estructura:**
  - `mantissa: i128` con restricción estricta `|mantissa| <= MAX_MANTISSA = 10^38 - 1`.
  - `scale: u8` con restricción `0 <= scale <= 38`.
- **Valor matemático:** $v = \text{mantissa} \times 10^{-\text{scale}}$.
- **Normalización de cero:** Si `mantissa == 0`, el signo es siempre no negativo; `scale` se conserva para trazabilidad contable (`0.00` conserva escala `2`).
- **Igualdad y orden (`==`, `!=`, `<`, `<=`, `>`, `>=`):** Basados en valor matemático exacto tras alineación sin pérdida de escala (`0.3 == 0.30` es `true`, `-0.0 == 0.0` es `true`).

## 3. Reglas de Operaciones Exactas

| Operación | Comportamiento exacto | Condición de error |
|---|---|---|
| `add(a, b)` / `sub(a, b)` | Alinea ambos operandos a `max(a.scale, b.scale)`. Si la alineación o suma supera `MAX_MANTISSA`, reduce únicamente ceros decimales exactos al final si es lossless; si aún desborda, falla sin truncar. | `DecimalError::Overflow` |
| `mul(a, b)` | Producto exacto en 256 bits con escala `a.scale + b.scale`. Reduce únicamente ceros finales exactos si `scale > 38` o producto > `MAX_MANTISSA`. Si siguen quedando dígitos significativos fuera de rango, falla sin redondear. | `DecimalError::Overflow` |
| `div_exact(a, b)` | Calcula cociente exacto en base 10. Si el divisor tiene factores primos distintos de `2` y `5` que impiden terminación exacta (p. ej. `1 / 3`), o excede 38 dígitos exactos, falla explícitamente. | `DivisionByZero`, `NonTerminatingDivision`, `Overflow` |
| `div_round(a, b, target_scale, mode)` | División exacta en base 10 hasta `target_scale` con resto exacto, aplicando `mode: RoundingMode` deterministamente. | `DivisionByZero`, `InvalidScale`, `Overflow` |
| `round(a, target_scale, mode)` | Re-escala `a` a `target_scale` aplicando `mode` de forma exacta sobre los dígitos descartados. | `InvalidScale`, `Overflow` |

## 4. Modos de Redondeo Obligatorios (`RoundingMode`)

Dado un valor con fracción descartada $r \in (0, 1)$ y punto medio exacto $r = 0.5$:

| Modo | Regla | `2.5` | `3.5` | `-2.5` | `-3.5` | `2.1` | `-2.1` |
|---|---|---|---|---|---|---|---|
| `HALF_UP` | Empates alejan del cero | `3` | `4` | `-3` | `-4` | `2` | `-2` |
| `HALF_EVEN` | Empates al dígito par más cercano (banquero) | `2` | `4` | `-2` | `-4` | `2` | `-2` |
| `DOWN` | Hacia cero (truncamiento) | `2` | `3` | `-2` | `-3` | `2` | `-2` |
| `UP` | Alejando del cero | `3` | `4` | `-3` | `-4` | `3` | `-3` |
| `FLOOR` | Hacia $-\infty$ | `2` | `3` | `-3` | `-4` | `2` | `-3` |
| `CEILING` | Hacia $+\infty$ | `3` | `4` | `-2` | `-3` | `3` | `-2` |

## 5. `Decimal<P, S>` y `BigDecimal`

- **`Decimal<P, S>`:** Invariantes estáticos `1 <= P <= 38` y `0 <= S <= P`. Garantiza que todo valor almacenado cabe en exactamente `P` dígitos totales con `S` decimales. Compatible con:
  - **SQL `DECIMAL(P, S)`**: misma definición de precisión `P` y escala `S`.
  - **COBOL `COMP-3` (Packed BCD)**: serialización determinista de $\lfloor P/2 \rfloor + 1$ bytes (2 dígitos BCD por byte + nibble de signo `0xC` positivo / `0xD` negativo).
- **`BigDecimal`:** Representación de mantisa entera en base $10^9$ (palabras `u32`) + signo + escala `i32` para precisión arbitraria superior a 38 dígitos (definida en `VELO-SPEC-004`, vinculada a `runtime/memory` en evolución posterior).

## 6. Tipos Semánticos Financieros

- **`Currency`:** Identificadores nominales ISO-4217 (`USD`, `EUR`, `PEN`, `GBP`, `JPY`, y monedas definidas por usuario).
- **`Money<C: Currency>`:** Encapsula `amount: Decimal` etiquetado estáticamente por la moneda `C`.
  - `Money<C> + Money<C> -> Money<C>` (válido).
  - `Money<USD> + Money<EUR>` (**error de compilación `E0306`**).
  - Conversión explícita: `money.convert(rate: Rate<From, To>, scale: UInt8, mode: RoundingMode) -> Result<Money<To>, DecimalError>`.
- **`DynamicMoney`:** Encapsula `(amount: Decimal, currency: CurrencyCode)`. La suma/resta verifica igualdad de moneda en runtime y retorna `Result<DynamicMoney, MoneyError>`.
- **`Percentage`:** Valor porcentual exacto (`Percentage::from_percent(18.0)` equivale al factor `0.18`).
- **`Rate<From, To>`:** Tasa de conversión positiva estricta entre dos monedas o unidades.
