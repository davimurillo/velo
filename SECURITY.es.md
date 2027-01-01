<p align="center">
  <img src="docs/assets/velo-logo.jpg" alt="Logo del Lenguaje de Programación VELO" width="180" />
</p>

# Política de Seguridad — VELO (*Lenguaje Versátil de Ingeniería y Operaciones*)

> 🌐 **Idioma / Language:** [English (`SECURITY.md`)](SECURITY.md) | **Español**

VELO sigue una filosofía de seguridad ***Default Deny* sin magia oculta**. En cumplimiento con las reglas de transparencia del proyecto, este documento declara explícitamente **qué garantiza hoy VELO**, **qué límites existen** y cómo reportar vulnerabilidades de forma responsable.

---

## 1. Reporte de Vulnerabilidades

Reporta cualquier vulnerabilidad de forma **privada** a través de GitHub Security Advisories (**no** abras issues públicos para fallos explotables). Incluye:

- Componente afectado (CLI `velo`, fase del compilador, crate `velo-rt-*` o módulo de `standard_library/core`) y salida de `velo --version`.
- Sistema operativo, arquitectura de CPU y backend (`wasm32-wasi` o `native`).
- Archivo `.velo` mínimo reproducible o comando que demuestre el problema.

---

## 2. Alcance de Seguridad

Se consideran fallos de seguridad críticos:

- **Violaciones de seguridad de memoria en código VELO seguro** (fuera de `unsafe { ... }` / `extern "C"`): *use-after-free*, *double-free*, referencias o slices colgantes que evadan CFG/NLL, o lecturas/escrituras fuera de límites sin trap `AbiStatus::IndexOutOfBounds`.
- **Evasiones de efectos *Default Deny* o del sandbox:** invocar `fs.*`, `env.*`, `process.exit`, `crypto.random`, `sys.unsafe` o `ffi.unsafe` sin declarar el efecto (`E0501`/`E0502`), o eludir la canonicalización/anti-*path-traversal* de `--allow-fs` (`PermissionDenied = 14`).
- **Pérdida silenciosa de precisión financiera:** cualquier ruta donde `Decimal` / `Money<C>` pase implícitamente por `Float64`, mezcle divisas sin conversión explícita o desborde silenciosamente.
- **Errores criptográficos:** desviaciones frente a NIST FIPS 180-4, FIPS 202, FIPS 203 (`ML-KEM-768`), FIPS 204 (`ML-DSA-65`) o RFC 8439 (`ChaCha20-Poly1305`), aceptación de claves/*hints* malformados o exposición de texto plano ante fallo de autenticación.

---

## 3. Garantías Verificadas (`v0.9.0`)

- **Integridad del compilador y runtime núcleo:** cero crates Rust de terceros en los 25 crates del workspace; `#![forbid(unsafe_code)]` obligatorio en todo el compilador y crates `#![no_std]` del runtime (`velo-rt-abi`, `velo-rt-core`, `velo-rt-decimal`, `velo-rt-memory`, `velo-rt-task`, `velo-rt-io`).
- **Seguridad de memoria en el subconjunto seguro:** verificación estática de Ownership y Borrowing sobre CFG con NLL (`E0401`–`E0404`), verificación de límites obligatoria en `Vec`, `&[T]` y `&mut [T]`, procedencia de préstamos en `Arena` y bloques `unsafe { ... }` restringidos exclusivamente a `--profile systems` + `effects [sys.unsafe]` (`E0501`–`E0503`).
- **Doble capa *Default Deny*:** análisis transitivo de efectos en compilación **más** capacidades explícitas en ejecución (`--allow-fs`, `--allow-env`, `--allow-random`, `--allow-clock`) aplicadas de forma idéntica en WebAssembly/WASI y LLVM Nativo.
- **Criptografía Poscuántica en VELO puro:** `std::sha3` (FIPS 202), `std::crypto::aead` (RFC 8439), `std::crypto::pqc` (`ML-KEM-768` FIPS 203 + sobres `VPQ\x01`) y `std::crypto::pqc_dsa` (`ML-DSA-65` FIPS 204) implementados con aritmética sin ramas ni divisiones, `ct_eq` / `ct_select_*`, `zeroize` volátil, claves Move y **verificados en vivo contra OpenSSL 3.6.2** en pruebas automatizadas.

---

## 4. Limitaciones Explícitas y No-Garantías (Leer Antes de Producción)

1. **Sin auditoría criptográfica independiente ni certificación FIPS 140-3 todavía:**
   - Aunque los módulos PQC y AEAD de VELO pasan vectores oficiales NIST/RFC, interoperabilidad en vivo con OpenSSL 3.6.2 y disciplina de tiempo constante (`ct_eq`, `ct_select_*`, `zeroize` volátil), **aún no cuentan con auditoría externa independiente ni certificación FIPS 140-3 contra canales laterales en hardware**.
   - Para entornos bancarios, gubernamentales o de defensa que exijan módulos certificados, enlaza bibliotecas nativas FIPS 140-3 mediante la frontera `extern "C"` de VELO (`--profile systems`, `effects [ffi.unsafe]`).
2. **`unsafe { ... }` y `extern "C"` son fronteras de confianza:**
   - El código dentro de `unsafe { ... }` o enlazado con `--link` se ejecuta con los privilegios del proceso anfitrión y queda fuera de las garantías de memoria del subconjunto seguro.
3. **Hashing determinista en `HashMap<K, V>` y `HashSet<T>`:**
   - `HashMap` y `HashSet` usan deliberadamente FNV-1a de 64 bits para garantizar determinismo bit-a-bit entre WebAssembly y LLVM Nativo. No expongas tablas sin límites ante claves no confiables susceptibles a ataques HashDoS sin acotar el tamaño o usar hashing con clave.
4. **Inspección segura de repositorios no confiables:**
   - `velo run` y `velo test` ejecutan código de usuario; usa `velo check` o `velo lsp` (solo análisis estático, jamás ejecutan código de usuario) al auditar proyectos desconocidos.
