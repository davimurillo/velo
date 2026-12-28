# VELO-SPEC-008: Ownership, Borrowing, Efectos y Perfiles del Lenguaje

- **ID:** `VELO-SPEC-008`
- **Versión:** `0.1.0`
- **Estado:** `SPECIFIED`
- **Dependencias:** `VELO-SPEC-003`, `VELO-SPEC-005`, `VELO-ADR-004`

## 1. Transparencia de Implementación Progresiva

En estricto cumplimiento de la Regla #8 y §13 Paso 6 (*"No simules garantías que todavía no estén implementadas"*), esta especificación declara explícitamente el contrato objetivo y el estado real de verificación por hito:

| Garantía | Hito de activación | Verificación real |
|---|---|---|
| Inmutabilidad por defecto (`let` vs `let mut`) | **M2** | Verificada en `velo-semantic` (`E0401`). |
| Gestión obligatoria de `Result<T, E>` (`W0101` / `--deny`) | **M2** | Verificada en `velo-semantic`. |
| Move semantics, use-after-move, borrow exclusivity y referencias colgantes | **M4** | Verificada sobre CFG en `velo-ownership` (`E0402–E0404`). |
| Verificación transitiva de efectos *Default Deny* | **M5** | Verificada sobre VELO IR en `velo-effects` (`E0501`). En M2–M3 las cláusulas `effects [...]` se parsean, preservan en AST/IR y se auditan sin fingir rechazo transitivo completo aún. |

## 2. Modelo de Ownership y Borrowing (Contrato M4)

- Todo valor no-`Copy` tiene un único propietario en cada punto del CFG.
- Los tipos primitivos pequeños (`Bool`, enteros, `Decimal`, `Float32`, `Float64`, `Unit`, `Money<C>`) implementan semántica de copia por valor (`Copy`) con tamaño fijo conocido en stack.
- Los tipos con recursos o propiedad exclusiva (p. ej. `String` en heap, buffers, handles) aplican semántica de movimiento (`Move`): usar una variable después de moverla produce `E0402`.
- Reglas de préstamo (*Aliasing XOR Mutability*):
  - Múltiples préstamos inmutables (`&T`) simultáneos permitidos.
  - Un único préstamo mutable (`&mut T`) exclusivo permitido; incompatible con cualquier otro préstamo activo (`E0403`).
  - Ninguna referencia puede sobrevivir al ámbito de su propietario (`E0404`).
- Regla de interacción con evaluación izquierda-a-derecha: en v0.1 se aplica rechazo estricto de conflictos de préstamo dentro de la misma llamada (sin *two-phase borrowing* implícito).

## 3. Modelo de Efectos y Seguridad *Default Deny* (Contrato M5)

- Una función sin cláusula `effects [...]` es pura y no puede invocar funciones con efectos.
- Los efectos forman rutas jerárquicas explícitas: `io.stdout`, `io.stderr`, `fs.read`, `fs.write`, `net.connect`, `hw.mmio`, `sys.unsafe`.
- Si una función `f` llama a `g` que declara efecto `e`, entonces `f` debe declarar `e` (o un efecto padre autorizado) o recibir la capacidad explícita correspondiente; en caso contrario se emite `E0501`.

## 4. Perfiles del Lenguaje (`VELO EASY`, `VELO PRO`, `VELO SYSTEMS`)

Los perfiles son **configuraciones del mismo compilador sobre la misma VELO IR**, nunca lenguajes distintos:
- **`VELO EASY`**: inferencia ergonómica habilitada; bloques `unsafe` y punteros crudos deshabilitados por defecto; seguridad de memoria y exactitud decimal 100% activas.
- **`VELO PRO`**: añade anotaciones explícitas de allocators, control fino de concurrencia estructurada (`fail_fast`) y perfiles de rendimiento.
- **`VELO SYSTEMS`**: habilita explícitamente bloques `unsafe`, punteros crudos, allocators manuales, intrinsics y targets bare-metal/embebidos, manteniendo las mismas reglas en todo código fuera de `unsafe`.
