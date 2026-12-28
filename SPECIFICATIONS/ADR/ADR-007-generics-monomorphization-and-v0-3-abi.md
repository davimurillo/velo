# VELO-ADR-007: Estrategia de Monomorfización de Generics, Traits y Evolución Aditiva `VELO_ABI_V0_3`

- **ID:** `VELO-ADR-007`
- **Versión:** `1.0.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-002`, `VELO-ADR-006`, `VELO-SPEC-005`, `VELO-SPEC-010`, `VELO-SPEC-011`

## 1. Contexto

Para la serie **`VELO v0.3.0`** (hitos `M12–M16`), el lenguaje incorpora polimorfismo paramétrico (*generics*), `trait` / interfaces con verificación estática, funciones como valores y closures, colecciones asociativas (`HashMap<K, V>`), concurrencia estructurada (`fail_fast`) e interoperabilidad Nivel 2. Se requiere definir:
1. La estrategia de compilación de genéricos y *traits* sin penalización en tiempo de ejecución ni pérdida de garantías de memoria o decimales.
2. La evolución aditiva de la ABI de runtime hacia **`VELO_ABI_V0_3` (`0x0000_0300`)**.

## 2. Decisiones Confirmadas

### DEC-07-01: Monomorfización Determinista en Tiempo de Compilación (Cero *Type Erasure*)
- Toda función, `struct`, `enum`, `impl` e `impl Trait for Type` parametrizado por tipos (`<T, U>`) se **monomorfiza determinísticamente** en entidades nominales concretas antes de la generación de `VELO IR`.
- **Justificación técnica:**
  - Conserva layout plano inline sin boxing oculto tanto en memoria lineal WebAssembly como en registros/stack de LLVM Nativo.
  - Preserva la precisión financiera exacta: `Boxed<Decimal>` contiene un `Decimal` de 128 bits base-10 sin conversión ni empaquetado polimórfico.
  - Preserva intactas las garantías de Ownership/Borrowing (`Pair<Int64, Decimal>` es automáticamente `Copy`; `Pair<String, Decimal>` es automáticamente `Move` bajo `E0402`), exhaustividad de `match` (`E0310`) y efectos *Default Deny* (`E0501`/`E0502`).
  - Se impone un límite estático de profundidad de instanciación (`MAX_MONO_DEPTH = 32`, diagnóstico `E0325`) para impedir recursión polimórfica infinita en compilación.

### DEC-07-02: Evolución Aditiva de ABI `VELO_ABI_V0_3` (`0x0000_0300`)
- `VELO_ABI_MAJOR = 0`, `VELO_ABI_MINOR = 3`, `VELO_ABI_PATCH = 0` → `VELO_ABI_VERSION = 0x0000_0300`.
- `VELO_IR_VERSION = (0, 3, 0)`.
- Los códigos `AbiStatus` congelados en `v0.1.0` (`0..=8`) y `v0.2.0` (`9..=10`) **permanecen inmutables**.
- Se reservan de forma estrictamente aditiva:
  - `AbiStatus::TaskCancelled = 11` (cancelación cooperativa de tareas hermanas bajo `fail_fast`, M15).
  - `AbiStatus::TaskFailed = 12` (fallo de grupo de tareas estructurado, M15).
- Todas las primitivas `velo_abi_v0_1_*` y `velo_abi_v0_2_*` continúan intactas; futuras primitivas C-ABI de `v0.3.0` (`HashMap`, `Task`, FFI Nivel 2) usarán el prefijo `velo_abi_v0_3_*`.
