# VELO-ADR-004: Sintaxis Núcleo, Tipo `Unit`, Efectos en Firmas y Descarte Explícito de `Result`

- **ID:** `VELO-ADR-004`
- **Versión:** `1.0.0`
- **Estado:** Aprobado
- **Fecha:** 2026-12-28

## Contexto

Es necesario armonizar la ergonomía de escritura, la claridad del sistema de tipos, el modelo de seguridad *Default Deny* (§12) y la gestión obligatoria de `Result<T, E>` (§5) antes de congelar la gramática `VELO-SPEC-001/002`.

## Decisión

1. **Tipo unitario (`DEC-04`):**
   - El tipo unitario (un único habitante) se denomina `Unit` y su valor literal es `()`.
   - El tipo vacío / divergente (funciones que nunca retornan) se denomina `Never`.
   - Se descarta `Void` para evitar ambigüedad entre tipo unitario y tipo vacío.

2. **Terminación de sentencias (`DEC-04`):**
   - Terminación basada en salto de línea con `;` opcional (permite múltiples sentencias en una misma línea separadas por `;`).
   - Continuación multilínea determinista: un salto de línea no termina sentencia cuando ocurre dentro de `(...)`, `[...]`, tras un operador binario pendiente o antes de un token de continuación explícito (`.` o bloque `{`).

3. **Efectos explícitos en firmas (`DEC-04`):**
   - Toda función que realiza efectos observables los declara explícitamente en su firma:
     ```velo
     fn main() -> Result<Unit, Error> effects [io.stdout] {
         let message = "Hello from VELO"
         print(message)
         return Ok(())
     }
     ```
   - La ausencia de cláusula `effects [...]` significa función **pura** (sin efectos externos).
   - En M2/M3 el parser, AST, resolve y VELO IR representan y preservan íntegramente las cláusulas `effects [...]`; la verificación estricta transitiva de capacidades *Default Deny* se activa completamente en M5 (`velo-effects`), sin ocultar nunca qué verificaciones están activas en cada hito.

4. **Gestión y descarte explícito de `Result<T, E>` (`DEC-05`):**
   - Descartar una expresión de tipo `Result<T, E>` (incluyendo `let _ = expr`) emite la advertencia obligatoria `W0101` (*unused Result value*).
   - El flag `--deny unused-result` (o configuración en `velo.toml`) eleva `W0101` a error de compilación.
   - El descarte intencional se realiza únicamente mediante la operación explícita `discard(expr)` (o método `expr.discard()`), auditable sintáctica y semánticamente.
