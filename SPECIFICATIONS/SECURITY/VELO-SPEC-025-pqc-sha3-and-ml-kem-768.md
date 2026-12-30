# VELO-SPEC-025: Motor Poscuántico Base — `std::sha3` (NIST FIPS 202) y `std::crypto::pqc` `ML-KEM-768` (NIST FIPS 203) en VELO Puro

- **ID:** `VELO-SPEC-025`
- **Versión:** `0.5.0`
- **Estado:** `VERIFIED`
- **Dependencias:** `VELO-ADR-008`, `VELO-SPEC-020`, `VELO-SPEC-021`, `VELO-SPEC-022`, `VELO-SPEC-023`

## 1. Propósito

Construir el núcleo del **Motor de Criptografía Poscuántica (PQC)** de VELO **100% en código VELO puro** (cero crates Rust externos, cero dependencias C, ejecución bit-a-bit idéntica en WebAssembly/WASI y LLVM Nativo) conforme a los estándares finales del **NIST**:
1. **`std::sha3` (`standard_library/core/sha3.velo` — NIST FIPS 202):**
   - Permutación `Keccak-f[1600]` sobre 25 palabras `UInt64` con rotaciones explícitas `.rotate_left`.
   - `sha3_256(data: &[UInt8]) -> Bytes` (32 bytes) y `sha3_256_hex(data: &[UInt8]) -> String`.
   - `sha3_512(data: &[UInt8]) -> Bytes` (64 bytes) y `sha3_512_hex(data: &[UInt8]) -> String`.
   - `shake128(data: &[UInt8], out_len: Int64) -> Result<Bytes, Error>` (XOF tasa 168 bytes, dominio `0x1F`).
   - `shake256(data: &[UInt8], out_len: Int64) -> Result<Bytes, Error>` (XOF tasa 136 bytes, dominio `0x1F`).
2. **`std::crypto::pqc` (`standard_library/core/pqc.velo` — NIST FIPS 203 `ML-KEM-768`):**
   - Parámetros exactos FIPS 203 ML-KEM-768: $n = 256$, $q = 3329$, $k = 3$, $\eta_1 = 2$, $\eta_2 = 2$, $d_u = 10$, $d_v = 4$.
   - Tamaños exactos de clave/mensaje:
     - Clave de encapsulación `ek`: **1,184 bytes**
     - Clave de desencapsulación `dk`: **2,400 bytes**
     - Texto cifrado `ciphertext`: **1,088 bytes**
     - Secreto compartido `shared_secret`: **32 bytes**
   - Aritmética polinomial exacta en $\mathbb{Z}_{3329}[X]/(X^{256}+1)$ con transformada **NTT** e **InvNTT** *in-place* sobre `&mut [Int16]`, reducción Montgomery/Barrett y muestreo `SampleNTT` (`SHAKE128`) + `SamplePolyCBD_2` (`SHAKE256`).
   - **Validaciones obligatorias de entrada FIPS 203 (§7.2 y §7.3):**
     - `ek` debe medir 1,184 bytes y cada coeficiente codificado en `ByteDecode_12` debe satisfacer `< 3329` (si no → `Err(InvalidFormat = 5)`).
     - `dk` debe medir 2,400 bytes y el hash incrustado `dk[2336..2368]` debe coincidir en tiempo constante (`ct_eq`) con `SHA3-256(ek)` (si no → `Err(InvalidFormat = 5)`).
     - `ciphertext` debe medir 1,088 bytes (si no → `Err(InvalidFormat = 5)`).
   - **Rechazo implícito en tiempo constante (`ML-KEM.Decaps`, FIPS 203 Alg. 18):**
     - Re-encapsula y compara el texto cifrado con `std::crypto::ct_eq`; selecciona byte a byte entre el secreto legítimo $K'$ y la clave de rechazo implícito $\bar{K} = J(z \| c)$ mediante `std::crypto::ct_select_u8` sin ramificar sobre el secreto.
     - Limpia buffers intermedios sensibles con `std::crypto::zeroize`.

## 2. Contratos de API y Efectos (*Default Deny*)

### 2.1 `std::sha3` (100% puro, sin efectos)
- `pub fn sha3_256(data: &[UInt8]) -> Bytes`
- `pub fn sha3_512(data: &[UInt8]) -> Bytes`
- `pub fn sha3_256_hex(data: &[UInt8]) -> String`
- `pub fn sha3_512_hex(data: &[UInt8]) -> String`
- `pub fn shake128(data: &[UInt8], out_len: Int64) -> Result<Bytes, Error>`
- `pub fn shake256(data: &[UInt8], out_len: Int64) -> Result<Bytes, Error>`

### 2.2 `std::crypto::pqc`
- Tipos nominales no-`Copy` (semántica Move para evitar clonación accidental de secretos):
  - `pub struct MlKem768KeyPair { pub ek: Bytes, pub dk: Bytes }`
  - `pub struct MlKem768Encap { pub ciphertext: Bytes, pub shared_secret: Bytes }`
- API determinista interna (FIPS 203 `KeyGen_internal` / `Encaps_internal` — pura, sin efectos, auditable con vectores NIST):
  - `pub fn ml_kem_768_keygen_derand(d: &[UInt8], z: &[UInt8]) -> Result<MlKem768KeyPair, Error>`
  - `pub fn ml_kem_768_encaps_derand(ek: &[UInt8], m: &[UInt8]) -> Result<MlKem768Encap, Error>`
  - `pub fn ml_kem_768_decaps(dk: &[UInt8], ciphertext: &[UInt8]) -> Result<Bytes, Error>`
- API aleatoria segura (exige `effects [crypto.random]` y `--allow-random` en `velo run`):
  - `pub fn ml_kem_768_keygen() -> Result<MlKem768KeyPair, Error> effects [crypto.random]`
  - `pub fn ml_kem_768_encaps(ek: &[UInt8]) -> Result<MlKem768Encap, Error> effects [crypto.random]`

## 3. Transparencia de Seguridad

- La implementación pura en VELO aplica rechazo implícito con `ct_eq` + `ct_select_u8` y borrado volátil `zeroize` sobre semillas/secretos intermedios.
- Para certificaciones gubernamentales/bancarias **FIPS 140-3** que exijan validación formal en hardware contra canales laterales electromagnéticos/caché, VELO sigue soportando además enlace `extern "C"` (M11/M16) con módulos certificados.

## 4. Criterios de Aceptación (`AT-29a..d`)

- `AT-29a`: Verificación bit-a-bit contra vectores oficiales **NIST FIPS 202** para `sha3_256`, `sha3_512`, `shake128` y `shake256` (mensajes `""`, `"abc"`, multi-bloque >136/168 bytes) en WASM y LLVM Nativo (`O0`/`O1`).
- `AT-29b`: Verificación bit-a-bit **FIPS 203 `ML-KEM-768`** (`ml_kem_768_keygen_derand`, `ml_kem_768_encaps_derand`, `ml_kem_768_decaps`) contra vector de prueba oficial **NIST FIPS 203 / ACVP** (validando `ek` 1184B, `dk` 2400B, `ciphertext` 1088B y `shared_secret` 32B exactos!), además de rechazo implícito al alterar 1 bit del `ciphertext` (retorna exactamente `SHAKE256(z || tampered_ct, 32)` distinto al secreto original!).
- `AT-29c`: Intercambio completo de claves **ML-KEM-768** con entropía real del SO/WASI (`ml_kem_768_keygen()` + `ml_kem_768_encaps()` + `ml_kem_768_decaps()`) bajo `--allow-random` en ambos backends, validación de rechazo `InvalidFormat (5)` ante `ek` con coeficiente `>= 3329` / `dk` corrupta / longitudes inválidas, bloqueo `PermissionDenied (14)` sin `--allow-random`, y `velo fmt --check` sobre `sha3.velo`, `pqc.velo` y `examples/pqc_ml_kem_768.velo`.
- `AT-29d`: Casos negativos estáticos: omitir `effects [crypto.random]` al llamar `ml_kem_768_keygen`/`ml_kem_768_encaps` (`E0501`), semántica Move sobre `MlKem768KeyPair` (`E0402`), y `W0101` al descartar el `Result`.
