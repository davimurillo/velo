# VELO-SPEC-026: Cifrado Autenticado (`std::crypto::aead` ChaCha20-Poly1305 RFC 8439) y Sobre Híbrido Poscuántico (`ML-KEM-768 + AEAD`) en VELO Puro

- **ID:** `VELO-SPEC-026`
- **Versión:** `0.5.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-008`, `VELO-SPEC-020`, `VELO-SPEC-022`, `VELO-SPEC-023`, `VELO-SPEC-025`

## 1. Propósito

Completar el flujo **extremo a extremo de confidencialidad e integridad poscuántica** en **100% VELO puro** (cero crates Rust externos, cero dependencias C, paridad bit-a-bit entre WebAssembly/WASI y LLVM Nativo) integrando dos capas con contratos formales:

1. **`std::crypto::aead` (`standard_library/core/aead.velo` — RFC 8439 `AEAD_CHACHA20_POLY1305`):**
   - Cifrado de flujo **ChaCha20** (RFC 8439 §2.3–§2.4): ARX puro sobre 16 palabras `UInt32` (`wrapping_add`, `rotate_left`, `^`) sin tablas S-box vulnerables a canales laterales de caché.
   - Autenticador **Poly1305** (RFC 8439 §2.5): aritmética modular exacta sobre $\mathbb{F}_{2^{130}-5}$ en 5 extremidades (*limbs*) de 26 bits sobre `UInt64`, sin desbordamientos y con reducción final en tiempo constante sin ramas (`ct_select_u32`).
   - Construcción **AEAD_CHACHA20_POLY1305** (RFC 8439 §2.8): clave de 32 bytes, nonce de 12 bytes, etiqueta de autenticación de 16 bytes, padding de 16 bytes y longitudes little-endian de 64 bits sobre AAD y ciphertext.
   - Verificación de etiqueta en tiempo constante vía `std::crypto::ct_eq` **antes** de entregar cualquier texto plano (cero exposición de texto plano sin autenticar) y borrado volátil `std::crypto::zeroize` de claves de un solo uso (`otk`), bloques de keystream y buffers temporales.

2. **Extensión de `std::crypto::pqc` (`standard_library/core/pqc.velo` — Sobre Sellado Poscuántico `VPQ\x01`):**
   - Encapsula un mensaje arbitrario bajo una clave pública `ML-KEM-768` (`ek`, 1,184 B) usando derivación con separación de dominio NIST **FIPS 202 `SHAKE256`**:
     - `(ct_kem, ss) = ML-KEM-768.Encaps(ek)`
     - `key_nonce = SHAKE256("VELO-PQC-SEAL-V1" || ct_kem || ss, 44)` → `aead_key = key_nonce[0..32]`, `aead_nonce = key_nonce[32..44]`
     - `bound_aad = "VPQ\x01" || ct_kem || aad` (autentica criptográficamente cabecera, versión, ciphertext KEM y AAD del llamador contra ataques de sustitución/re-empaquetado).
     - `(ct_aead, tag) = ChaCha20-Poly1305.Encrypt(aead_key, aead_nonce, plaintext, bound_aad)`
   - Formato binario determinista del sobre (`Bytes`, longitud exacta `1108 + plaintext.len()`):
     - Bytes `0..4`: cabecera de versión `0x56, 0x50, 0x51, 0x01` (`"VPQ\x01"`).
     - Bytes `4..1092`: `ct_kem` (1,088 bytes).
     - Bytes `1092..(1092 + N)`: texto cifrado simétrico (`N` bytes).
     - Últimos 16 bytes: etiqueta Poly1305 (`16` bytes).
   - En `pqc_open(dk, envelope, aad)`:
     - Valida cabecera `"VPQ\x01"`, longitud mínima (`>= 1108`) y longitud de `dk` (`2400`), retornando `Err(InvalidFormat = 5)` ante cualquier anomalía.
     - Ejecuta `ml_kem_768_decaps(dk, ct_kem)` (con rechazo implícito FIPS 203 en tiempo constante, sin revelar oráculo KEM).
     - Deriva `(aead_key, aead_nonce)` con `SHAKE256`, reconstruye `bound_aad`, y autentica/descifra con `chacha20_poly1305_decrypt`.
     - Ante **cualquier alteración de 1 bit** en cabecera, `ct_kem`, payload cifrado, etiqueta o `aad`, retorna `Err(InvalidFormat = 5)` sin exponer bytes descifrados y aplicando `zeroize` sobre todas las claves intermedias.

## 2. Contratos de API y Efectos (*Default Deny*)

### 2.1 `std::crypto::aead` (100% puro, sin efectos)
- `pub struct AeadSealed { pub ciphertext: Bytes, pub tag: Bytes }` (no-`Copy`, semántica Move)
- `pub fn chacha20_xor(key: &[UInt8], counter: UInt32, nonce: &[UInt8], input: &[UInt8]) -> Result<Bytes, Error>`
- `pub fn poly1305_mac(one_time_key: &[UInt8], message: &[UInt8]) -> Result<Bytes, Error>`
- `pub fn chacha20_poly1305_encrypt(key: &[UInt8], nonce: &[UInt8], plaintext: &[UInt8], aad: &[UInt8]) -> Result<AeadSealed, Error>`
- `pub fn chacha20_poly1305_decrypt(key: &[UInt8], nonce: &[UInt8], ciphertext: &[UInt8], tag: &[UInt8], aad: &[UInt8]) -> Result<Bytes, Error>`
- `pub fn chacha20_poly1305_seal(key: &[UInt8], nonce: &[UInt8], plaintext: &[UInt8], aad: &[UInt8]) -> Result<Bytes, Error>` (retorna `ciphertext || tag`)
- `pub fn chacha20_poly1305_open(key: &[UInt8], nonce: &[UInt8], sealed: &[UInt8], aad: &[UInt8]) -> Result<Bytes, Error>`

### 2.2 Extensión de `std::crypto::pqc`
- API determinista auditable (pura, sin efectos):
  - `pub fn pqc_seal_derand(ek: &[UInt8], plaintext: &[UInt8], aad: &[UInt8], m: &[UInt8]) -> Result<Bytes, Error>`
  - `pub fn pqc_open(dk: &[UInt8], envelope: &[UInt8], aad: &[UInt8]) -> Result<Bytes, Error>`
- API aleatoria segura (exige `effects [crypto.random]` y `--allow-random` en `velo run`):
  - `pub fn pqc_seal(ek: &[UInt8], plaintext: &[UInt8], aad: &[UInt8]) -> Result<Bytes, Error> effects [crypto.random]`

## 3. Reglas de Seguridad y Códigos de Error

- Longitudes inválidas (`key != 32`, `nonce != 12`, `tag != 16`, `one_time_key != 32`, `sealed < 16`, `envelope < 1108`, cabecera distinta de `"VPQ\x01"`, fallo de etiqueta Poly1305) → `Err(Error::from_code(5))` (`AbiStatus::InvalidFormat`).
- **Prevención de reutilización de nonce:** En `pqc_seal`, cada mensaje genera una semilla efímera fresca `m` de 32 bytes del CSPRNG del SO/WASI (`effects [crypto.random]`) y deriva un par único `(aead_key, aead_nonce)` ligado a `ct_kem`, haciendo imposible la colisión de nonce entre sobres distintos.
- **Límite de tamaño ChaCha20 RFC 8439:** En `chacha20_xor`, el contador de bloques de 32 bits se verifica para no envolver silenciosamente sobre el contador `0` reservado a Poly1305 (`Err(InvalidFormat = 5)`).

## 4. Criterios de Aceptación (`AT-30a..d`)

- `AT-30a`: Verificación bit-a-bit contra los vectores oficiales **RFC 8439 §2.4.2** (ChaCha20), **§2.5.2** (Poly1305) y **§2.8.2** (`AEAD_CHACHA20_POLY1305` *Sunscreen*) + casos borde (texto plano vacío, AAD vacío, múltiples bloques, fallo por alteración de 1 bit en ciphertext/tag/AAD y longitudes inválidas → `5`) en WASM y LLVM Nativo (`O0`/`O1`).
- `AT-30b`: Verificación bit-a-bit del sobre poscuántico determinista `pqc_seal_derand` + `pqc_open` (con cabecera `"VPQ\x01"`, longitud exacta `1108 + N`, payload financiero JSON/UTF-8, y verificación cruzada SHA-256) más rechazo `InvalidFormat (5)` ante alteración de 1 bit en **cada una** de las 5 zonas (cabecera, `ct_kem`, `ct_aead`, `tag`, `aad`) en WASM y LLVM Nativo (`O0`/`O1`).
- `AT-30c`: Flujo completo con CSPRNG real (`ml_kem_768_keygen` + `pqc_seal` + `pqc_open`) bajo `--allow-random` vs bloqueo *Default Deny* (`PermissionDenied = 14`) sin `--allow-random` en ambos backends, además de `velo fmt --check` y `velo doc` cubriendo `aead.velo` y `pqc.velo`.
- `AT-30d`: Casos negativos estáticos: omitir `effects [crypto.random]` al llamar `pqc_seal` (`E0501`), semántica Move sobre `AeadSealed` (`E0402`), y `W0101` al descartar `Result` de `chacha20_poly1305_open` / `pqc_open`.
