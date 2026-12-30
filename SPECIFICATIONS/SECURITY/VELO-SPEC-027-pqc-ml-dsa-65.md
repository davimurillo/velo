# VELO-SPEC-027: Firmas Digitales Poscuánticas — `std::crypto::pqc_dsa` `ML-DSA-65` (NIST FIPS 204) en VELO Puro

- **ID:** `VELO-SPEC-027`
- **Versión:** `0.5.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-008`, `VELO-SPEC-020`, `VELO-SPEC-021`, `VELO-SPEC-022`, `VELO-SPEC-023`, `VELO-SPEC-025`

## 1. Propósito

Implementar firmas digitales poscuánticas conforme al estándar final **NIST FIPS 204 `ML-DSA-65`** (Nivel de Seguridad NIST 3, sucesor de CRYSTALS-Dilithium3) **100% en código VELO puro** (cero crates Rust externos, cero dependencias C, paridad bit-a-bit entre WebAssembly/WASI y LLVM Nativo) en el módulo modular `std::crypto::pqc_dsa` (`standard_library/core/pqc_dsa.velo`).

### Parámetros Exactos NIST FIPS 204 `ML-DSA-65`
- $q = 8380417 = 2^{23} - 2^{13} + 1$, $n = 256$, $d = 13$
- $(k, \ell) = (6, 5)$, $\eta = 4$, $\tau = 49$, $\beta = 196$, $\lambda = 192$ ($\tilde{c}$ de 48 bytes)
- $\gamma_1 = 2^{19} = 524288$, $\gamma_2 = (q - 1)/32 = 261888$, $\omega = 55$
- Tamaños exactos en bytes:
  - Clave pública (`pk`): **1,952 bytes**
  - Clave privada (`sk`): **4,032 bytes**
  - Firma (`signature`): **3,309 bytes**

### Propiedades Técnicas y de Seguridad
1. **Aritmética modular Montgomery libre de divisiones y ramas:**
   - Reducción Montgomery sobre $q = 8380417$ con $Q_{\text{inv}} = -q^{-1} \bmod 2^{32} = 4236238847$, $R^2 \bmod q = 2365951$, selección final sin ramas (`ct_select_u32`) y tabla `ZETAS_MONT[256]` pre-multiplicada por $R \bmod q$ para NTT / InvNTT *in-place* sobre `&mut [Int32]`.
   - `Decompose` exacto sobre todos los 8,380,417 residuos de $\mathbb{Z}_q$ sin división de hardware.
2. **Separación de dominio FIPS 204 (Algoritmos 1–3 y 6–8):**
   - `KeyGen_internal(xi)` usa `SHAKE256(xi || 0x06 || 0x05, 128)` (regla final FIPS 204) y `tr = SHAKE256(pk, 64)`.
   - `ML-DSA.Sign` y `ML-DSA.Verify` aplican codificación pura con contexto `M' = 0x00 || len(ctx) || ctx || message` (rechazando `ctx.len() > 255` con `InvalidFormat = 5`).
   - Soporte para firma **determinista** (`ml_dsa_65_sign_deterministic` con `rnd = 0^32`, auditable contra OpenSSL 3.6.2 / ACVP) y firma **protegida (*hedged*)** (`ml_dsa_65_sign` con 32 bytes frescos del CSPRNG del SO/WASI bajo `effects [crypto.random]`).
3. **Validación estricta de firmas y borrado seguro:**
   - Verifica `pk.len() == 1952`, `sk.len() == 4032`, `sig.len() == 3309`, `ctx.len() <= 255`, norma $\|z\|_\infty < \gamma_1 - \beta$, codificación canónica de pistas (*hints*: índices estrictamente crecientes, $\le \omega$, ceros en relleno) y comparación en tiempo constante `ct_eq(c_tilde, c_tilde_prime)`.
   - Struct no-`Copy` `MlDsa65KeyPair` (semántica Move → `E0402`) y `zeroize` volátil sobre semillas (`xi`, `rnd`, `K`, `rho_prime`, `rho_double_prime`).

## 2. Contratos de API y Efectos (*Default Deny*)

### 2.1 Tipos Nominales
- `pub struct MlDsa65KeyPair { pub pk: Bytes, pub sk: Bytes }` (no-`Copy`, semántica Move)

### 2.2 API Determinista (pura, sin efectos, auditable con KAT NIST/OpenSSL)
- `pub fn ml_dsa_65_keygen_derand(xi: &[UInt8]) -> Result<MlDsa65KeyPair, Error>`
- `pub fn ml_dsa_65_sign_derand(sk: &[UInt8], message: &[UInt8], ctx: &[UInt8], rnd: &[UInt8]) -> Result<Bytes, Error>`
- `pub fn ml_dsa_65_sign_deterministic(sk: &[UInt8], message: &[UInt8], ctx: &[UInt8]) -> Result<Bytes, Error>`
- `pub fn ml_dsa_65_verify(pk: &[UInt8], message: &[UInt8], signature: &[UInt8], ctx: &[UInt8]) -> Result<Bool, Error>`

### 2.3 API Aleatoria / *Hedged* (exige `effects [crypto.random]` y `--allow-random`)
- `pub fn ml_dsa_65_keygen() -> Result<MlDsa65KeyPair, Error> effects [crypto.random]`
- `pub fn ml_dsa_65_sign(sk: &[UInt8], message: &[UInt8], ctx: &[UInt8]) -> Result<Bytes, Error> effects [crypto.random]`

## 3. Criterios de Aceptación (`AT-31a..d`)

- `AT-31a`: Verificación bit-a-bit de `ml_dsa_65_keygen_derand`, `ml_dsa_65_sign_deterministic` y `ml_dsa_65_verify` contra el vector oficial **NIST FIPS 204 / OpenSSL 3.6.2 `ML-DSA-65`** (claves `pk` 1,952 B / `sk` 4,032 B, firma `sig` 3,309 B, contexto `"velo-tx-v1"`, huellas SHA-256 exactas) en WASM y LLVM Nativo (`O0`/`O1`).
- `AT-31b`: Rechazo criptográfico (`Ok(false)`) ante alteración de 1 bit en el mensaje, en el contexto `ctx`, en `c_tilde`, en `z`, en `h` (hints), o usando una clave pública diferente, además de `Err(InvalidFormat = 5)` ante longitudes inválidas (`xi`, `pk`, `sk`, `sig`, `rnd`) y `ctx.len() > 255` en ambos backends (`O0`/`O1`).
- `AT-31c`: Generación de claves y firma *hedged* en vivo con CSPRNG real (`ml_dsa_65_keygen` + `ml_dsa_65_sign` + `ml_dsa_65_verify`) bajo `--allow-random` vs bloqueo *Default Deny* (`PermissionDenied = 14`) sin `--allow-random` en WASM y LLVM Nativo, más `velo fmt --check` y cobertura `velo doc`.
- `AT-31d`: Negativos estáticos: omitir `effects [crypto.random]` en `ml_dsa_65_keygen` / `ml_dsa_65_sign` (`E0501`), semántica Move sobre `MlDsa65KeyPair` (`E0402`), y `W0101` al descartar `Result` de `ml_dsa_65_verify`.
