# VELO-SPEC-006: Modelo de Errores, `Result<T, E>` y Diagnósticos Estructurados

- **ID:** `VELO-SPEC-006`
- **Versión:** `0.1.0`
- **Estado:** `SPECIFIED`
- **Dependencias:** `VELO-ADR-004`

## 1. Modelo de Errores en Tiempo de Ejecución

- El mecanismo primario de errores recuperables es `Result<T, E>` con constructores `Ok(T)` y `Err(E)`.
- Los errores no recuperables (p. ej. fallo de `assert(...)` o desbordamiento decimal no capturado en un operador infijo exacto) terminan la ejecución de forma determinista con código `AbiStatus` explícito (sin comportamiento indefinido ni corrupción de memoria).
- La propagación ergonómica `?` y la cancelación estructurada `fail_fast` se integran sobre el mismo tipo `Result<T, E>`.

## 2. Esquema de Diagnósticos del Compilador

Todo diagnóstico emitido por cualquier fase del compilador contiene:
- `severity`: `Error` | `Warning` | `Note`
- `code`: Código estable (`E0001`..`E0999`, `W0101`..`W0999`)
- `message`: Mensaje principal conciso y accionable
- `primary_span`: `Span` (`FileId`, `start`, `end` en bytes UTF-8)
- `labels`: Etiquetas secundarias opcionales con `Span` y texto
- `help`: Sugerencia concreta opcional

### Formatos de salida soportados
1. **Texto humano** (por defecto): muestra `archivo:línea:columna`, línea fuente subrayada con `^` y nota de ayuda.
2. **JSON estructurado** (`--format json`): arreglo determinista de diagnósticos para pruebas automáticas, CI y futuros editores/LSP.

## 3. Catálogo Inicial de Códigos de Diagnóstico

| Rango | Fase | Códigos clave v0.1 |
|---|---|---|
| `E0001–E0099` | Léxico | `E0001` cadena sin cerrar, `E0002` comentario sin cerrar, `E0003` escape inválido, `E0004` carácter inesperado, `E0005` literal numérico inválido |
| `E0100–E0199` | Sintaxis | `E0101` token inesperado, `E0102` expresión esperada, `E0103` tipo esperado, `E0104` delimitador sin cerrar |
| `E0200–E0299` | Resolución | `E0201` identificador no definido, `E0202` símbolo duplicado en el mismo ámbito, `E0203` tipo no definido |
| `E0300–E0399` | Tipos y Precisión | `E0301` incompatibilidad de tipos, `E0302` conversión implícita prohibida, `E0303` número incorrecto de argumentos, `E0304` retorno faltante o incompatible, `E0305` división `/` prohibida en decimales (requiere `div_exact` o `div_round`), `E0306` incompatibilidad de moneda en `Money<C>`, `E0307` precisión/escala inválida en `Decimal<P,S>`, `E0308` literal fuera de rango |
| `E0400–E0499` | Mutabilidad y Memoria | `E0401` asignación a variable inmutable (`let`), `E0402` uso tras movimiento (M4), `E0403` conflicto de préstamo mutable (M4), `E0404` referencia colgante (M4) |
| `E0500–E0599` | Efectos y Seguridad | `E0501` efecto no declarado bajo *Default Deny* (M5) |
| `E0900–E0999` | IR / Codegen / Runtime | `E0901` error de verificación de VELO IR, `E0902` error de generación de código |
| `W0100–W0199` | Advertencias obligatorias | `W0101` valor `Result<T, E>` descartado sin gestionar (elevable a error con `--deny unused-result`) |
