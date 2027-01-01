# VELO-SPEC-044: `std::time`, Fechas y Reloj del Sistema

- **ID:** `VELO-SPEC-044`
- **Versión:** `0.9.0`
- **Estado:** `TESTED`
- **Dependencias:** `VELO-SPEC-008` (efectos), `VELO-SPEC-012` (`std`), `VELO-SPEC-022` (sandbox)

## 1. `Date`

Fecha del calendario gregoriano entre los años 1 y 9999. No se puede construir una fecha inexistente: `Date::new(2026, 2, 30)` y `Date::parse("2026-02-30")` devuelven `Err(InvalidFormat)`, igual que cualquier cálculo que salga del rango.

- **Datos:** `year()`, `month()`, `day()`, `weekday()` (`1` lunes, `7` domingo), `is_weekend()` y `to_string()` (`2026-12-31`).
- **Cálculo:** `add_days(n)`, `add_months(n)`, `add_years(n)`, `next_weekday()` y `days_until(&other)`.
- **Comparación:** `is_before(&other)`, `is_after(&other)` e `is_same(&other)`.
- **Funciones:** `is_leap_year(year)` y `days_in_month(year, month)`.

`add_months` usa el último día del mes si el día no existe: 31 de enero más un mes es 28 o 29 de febrero. Los vencimientos mensuales se calculan siempre desde la primera fecha (`start.add_months(i)`); si se encadenan, un mes corto cambia los siguientes.

`next_weekday()` pasa sábado y domingo al lunes. No conoce los días festivos.

## 2. `DateTime`

Momento en UTC con precisión de milisegundos: `DateTime::new(&date, hour, minute, second)`, `from_millis(ms)`, `to_millis()`, `date()`, `hour()`, `minute()`, `second()`, `millisecond()`, `millis_until(&other)` y `to_string()` (`2026-12-31T23:59:59.000Z`).

## 3. Reloj del Sistema

`now()` y `today()` son las únicas funciones que leen el reloj, con la doble barrera de `VELO-SPEC-022`:

- **Compilación:** efecto `clock.read` (`E0501` si falta).
- **Ejecución:** `--allow-clock` en `velo run` y `velo test`. Sin él devuelven `Err(PermissionDenied = 14)`.

WASM usa `wasi_snapshot_preview1::clock_time_get`, importada solo si el programa lee el reloj. Nativo usa `velo_abi_v0_9_clock_now_ms`.

## 4. Límites conocidos

- Solo UTC: no hay zonas horarias, y `today()` puede diferir de la fecha local.
- El reloj del sistema puede ajustarse mientras el programa corre, así que `millis_until` no es una medida fiable de rendimiento.
- Los *bindings* web (`--emit-web-bindings`) no proporcionan el reloj.
- `velo test` no tiene un reloj simulado. Para probar código con fechas, conviene que reciba la `Date` como parámetro.

## 5. Criterios de Aceptación

`tests/semantics/std_time_acceptance.rs`: 1.244 valores calculados con el módulo `datetime` de Python, lectura del reloj, y denegación sin efecto o sin permiso, en WASM, nativo y programas compilados con `veloc`.
