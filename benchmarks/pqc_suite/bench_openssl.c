// C reference for Benchmark 4 (VELO-SPEC-039): the same deterministic post-quantum suite as
// bench.velo, built on OpenSSL >= 3.5 (FIPS 203 ML-KEM-768, RFC 8439 ChaCha20-Poly1305,
// FIPS 204 ML-DSA-65, SHAKE256, SHA3-256). Prints the same SHA3-256 checksum.
//
// Mirrors the VELO data flow: keys move as raw byte strings (ek/dk, pk/sk) and are re-imported
// for every operation, and the `VPQ\x01` envelope is built exactly as `pqc_seal_derand`:
//   "VPQ\x01" || ct_kem (1088) || ChaCha20-Poly1305(key, nonce, payload, aad') || tag (16)
//   key||nonce = SHAKE256("VELO-PQC-SEAL-V1" || ct_kem || ss, 44)
//   aad'       = "VPQ\x01" || ct_kem || aad
//
// Build: clang -O3 bench_openssl.c -I$OPENSSL/include $OPENSSL/lib/libcrypto.a -o bench_openssl
#include <openssl/core_names.h>
#include <openssl/evp.h>
#include <openssl/params.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define CHECK(x)                                                                 \
    do {                                                                         \
        if (!(x)) {                                                              \
            fprintf(stderr, "openssl failure at %s:%d: %s\n", __FILE__, __LINE__, #x); \
            exit(1);                                                             \
        }                                                                        \
    } while (0)

static void seq_bytes(unsigned char *out, int start, int len) {
    for (int i = 0; i < len; i++) out[i] = (unsigned char)((start + i) % 256);
}

static size_t get_octets(EVP_PKEY *k, const char *name, unsigned char *buf, size_t cap) {
    size_t len = 0;
    CHECK(EVP_PKEY_get_octet_string_param(k, name, buf, cap, &len) == 1);
    return len;
}

static void shake256(const unsigned char *in, size_t len, unsigned char *out, size_t outlen) {
    EVP_MD_CTX *c = EVP_MD_CTX_new();
    CHECK(c && EVP_DigestInit_ex(c, EVP_shake256(), NULL) == 1);
    CHECK(EVP_DigestUpdate(c, in, len) == 1);
    CHECK(EVP_DigestFinalXOF(c, out, outlen) == 1);
    EVP_MD_CTX_free(c);
}

static void derive_key_nonce(const unsigned char *ct, const unsigned char *ss, unsigned char kn[44]) {
    static const char domain[] = "VELO-PQC-SEAL-V1";
    unsigned char in[16 + 1088 + 32];
    memcpy(in, domain, 16);
    memcpy(in + 16, ct, 1088);
    memcpy(in + 16 + 1088, ss, 32);
    shake256(in, sizeof in, kn, 44);
}

static size_t bound_aad(const unsigned char *ct, const unsigned char *aad, size_t aad_len,
                        unsigned char *out) {
    memcpy(out, "VPQ\x01", 4);
    memcpy(out + 4, ct, 1088);
    memcpy(out + 4 + 1088, aad, aad_len);
    return 4 + 1088 + aad_len;
}

static int chacha_poly(int enc, const unsigned char kn[44], const unsigned char *aad, size_t aad_len,
                       const unsigned char *in, size_t len, unsigned char *out, unsigned char tag[16]) {
    EVP_CIPHER_CTX *c = EVP_CIPHER_CTX_new();
    int n = 0, ok;
    CHECK(c && EVP_CipherInit_ex(c, EVP_chacha20_poly1305(), NULL, NULL, NULL, enc) == 1);
    CHECK(EVP_CIPHER_CTX_ctrl(c, EVP_CTRL_AEAD_SET_IVLEN, 12, NULL) == 1);
    CHECK(EVP_CipherInit_ex(c, NULL, NULL, kn, kn + 32, enc) == 1);
    CHECK(EVP_CipherUpdate(c, NULL, &n, aad, (int)aad_len) == 1);
    CHECK(EVP_CipherUpdate(c, out, &n, in, (int)len) == 1);
    if (!enc) CHECK(EVP_CIPHER_CTX_ctrl(c, EVP_CTRL_AEAD_SET_TAG, 16, tag) == 1);
    ok = EVP_CipherFinal_ex(c, out + n, &n) == 1;
    if (enc && ok) CHECK(EVP_CIPHER_CTX_ctrl(c, EVP_CTRL_AEAD_GET_TAG, 16, tag) == 1);
    EVP_CIPHER_CTX_free(c);
    return ok;
}

int main(void) {
    unsigned char d[32], z[32], m[32], payload[1024];
    seq_bytes(d, 0, 32);
    seq_bytes(z, 32, 32);
    seq_bytes(m, 64, 32);
    seq_bytes(payload, 96, 1024);
    const char *aad = "velo-bench-pqc-v0.5";
    const char *ctx_str = "velo-bench-ctx";
    size_t aad_len = strlen(aad), ctx_len = strlen(ctx_str);

    // 1. ML-KEM-768 KeyGen (seed d || z) -> ek (1184 B), dk (2400 B)
    unsigned char seed[64], ek[1184], dk[2400];
    memcpy(seed, d, 32);
    memcpy(seed + 32, z, 32);
    EVP_PKEY *kem = NULL;
    EVP_PKEY_CTX *kg = EVP_PKEY_CTX_new_from_name(NULL, "ML-KEM-768", NULL);
    OSSL_PARAM kgp[] = {OSSL_PARAM_construct_octet_string(OSSL_PKEY_PARAM_ML_KEM_SEED, seed, 64),
                        OSSL_PARAM_construct_end()};
    CHECK(kg && EVP_PKEY_keygen_init(kg) == 1 && EVP_PKEY_CTX_set_params(kg, kgp) == 1);
    CHECK(EVP_PKEY_generate(kg, &kem) == 1);
    CHECK(get_octets(kem, OSSL_PKEY_PARAM_PUB_KEY, ek, sizeof ek) == 1184);
    CHECK(get_octets(kem, OSSL_PKEY_PARAM_PRIV_KEY, dk, sizeof dk) == 2400);

    // Seal: Encaps(ek, m) -> (ct, ss); SHAKE256 -> key||nonce; ChaCha20-Poly1305.
    static unsigned char env[4 + 1088 + 1024 + 16];
    unsigned char ss[32], kn[44], baad[4 + 1088 + 64];
    size_t ct_len = 1088, ss_len = 32;
    EVP_PKEY *ek_key = EVP_PKEY_new_raw_public_key_ex(NULL, "ML-KEM-768", NULL, ek, sizeof ek);
    EVP_PKEY_CTX *ec = EVP_PKEY_CTX_new_from_pkey(NULL, ek_key, NULL);
    OSSL_PARAM ep[] = {OSSL_PARAM_construct_octet_string(OSSL_KEM_PARAM_IKME, m, 32),
                       OSSL_PARAM_construct_end()};
    CHECK(ek_key && ec && EVP_PKEY_encapsulate_init(ec, ep) == 1);
    memcpy(env, "VPQ\x01", 4);
    CHECK(EVP_PKEY_encapsulate(ec, env + 4, &ct_len, ss, &ss_len) == 1 && ct_len == 1088);
    derive_key_nonce(env + 4, ss, kn);
    size_t baad_len = bound_aad(env + 4, (const unsigned char *)aad, aad_len, baad);
    CHECK(chacha_poly(1, kn, baad, baad_len, payload, 1024, env + 1092, env + 1092 + 1024));

    // Open: Decaps(dk, ct) -> ss; same KDF; authenticated decryption.
    unsigned char ss2[32], kn2[44], opened[1024];
    size_t ss2_len = 32;
    EVP_PKEY *dk_key = EVP_PKEY_new_raw_private_key_ex(NULL, "ML-KEM-768", NULL, dk, sizeof dk);
    EVP_PKEY_CTX *dc = EVP_PKEY_CTX_new_from_pkey(NULL, dk_key, NULL);
    CHECK(dk_key && dc && EVP_PKEY_decapsulate_init(dc, NULL) == 1);
    CHECK(EVP_PKEY_decapsulate(dc, ss2, &ss2_len, env + 4, 1088) == 1);
    derive_key_nonce(env + 4, ss2, kn2);
    baad_len = bound_aad(env + 4, (const unsigned char *)aad, aad_len, baad);
    CHECK(chacha_poly(0, kn2, baad, baad_len, env + 1092, 1024, opened, env + 1092 + 1024));
    CHECK(memcmp(opened, payload, 1024) == 0);

    // 2. ML-DSA-65 KeyGen (seed d) -> pk (1952 B), sk (4032 B); deterministic sign; verify.
    unsigned char pk[1952], sk[4032], sig[3309];
    size_t sig_len = sizeof sig;
    EVP_PKEY *dsa = NULL;
    EVP_PKEY_CTX *dg = EVP_PKEY_CTX_new_from_name(NULL, "ML-DSA-65", NULL);
    OSSL_PARAM dgp[] = {OSSL_PARAM_construct_octet_string(OSSL_PKEY_PARAM_ML_DSA_SEED, d, 32),
                        OSSL_PARAM_construct_end()};
    CHECK(dg && EVP_PKEY_keygen_init(dg) == 1 && EVP_PKEY_CTX_set_params(dg, dgp) == 1);
    CHECK(EVP_PKEY_generate(dg, &dsa) == 1);
    CHECK(get_octets(dsa, OSSL_PKEY_PARAM_PUB_KEY, pk, sizeof pk) == 1952);
    CHECK(get_octets(dsa, OSSL_PKEY_PARAM_PRIV_KEY, sk, sizeof sk) == 4032);

    int det = 1;
    OSSL_PARAM sp[] = {OSSL_PARAM_construct_int(OSSL_SIGNATURE_PARAM_DETERMINISTIC, &det),
                       OSSL_PARAM_construct_octet_string(OSSL_SIGNATURE_PARAM_CONTEXT_STRING,
                                                         (void *)ctx_str, ctx_len),
                       OSSL_PARAM_construct_end()};
    EVP_SIGNATURE *alg = EVP_SIGNATURE_fetch(NULL, "ML-DSA-65", NULL);
    EVP_PKEY *sk_key = EVP_PKEY_new_raw_private_key_ex(NULL, "ML-DSA-65", NULL, sk, sizeof sk);
    EVP_PKEY_CTX *sc = EVP_PKEY_CTX_new_from_pkey(NULL, sk_key, NULL);
    CHECK(alg && sk_key && sc && EVP_PKEY_sign_message_init(sc, alg, sp) == 1);
    CHECK(EVP_PKEY_sign(sc, sig, &sig_len, opened, 1024) == 1 && sig_len == 3309);

    OSSL_PARAM vp[] = {OSSL_PARAM_construct_octet_string(OSSL_SIGNATURE_PARAM_CONTEXT_STRING,
                                                         (void *)ctx_str, ctx_len),
                       OSSL_PARAM_construct_end()};
    EVP_PKEY *pk_key = EVP_PKEY_new_raw_public_key_ex(NULL, "ML-DSA-65", NULL, pk, sizeof pk);
    EVP_PKEY_CTX *vc = EVP_PKEY_CTX_new_from_pkey(NULL, pk_key, NULL);
    CHECK(pk_key && vc && EVP_PKEY_verify_message_init(vc, alg, vp) == 1);
    CHECK(EVP_PKEY_verify(vc, sig, sig_len, opened, 1024) == 1);

    // Checksum: SHA3-256 over env[0..32] interleaved with sig[0..32].
    unsigned char buf[64], h[32];
    unsigned int h_len = 0;
    for (int i = 0; i < 32; i++) {
        buf[2 * i] = env[i];
        buf[2 * i + 1] = sig[i];
    }
    CHECK(EVP_Digest(buf, 64, h, &h_len, EVP_sha3_256(), NULL) == 1);
    for (int i = 0; i < 32; i++) printf("%02x", h[i]);
    printf("\n");

    EVP_PKEY_CTX_free(kg); EVP_PKEY_CTX_free(ec); EVP_PKEY_CTX_free(dc);
    EVP_PKEY_CTX_free(dg); EVP_PKEY_CTX_free(sc); EVP_PKEY_CTX_free(vc);
    EVP_PKEY_free(kem); EVP_PKEY_free(ek_key); EVP_PKEY_free(dk_key);
    EVP_PKEY_free(dsa); EVP_PKEY_free(sk_key); EVP_PKEY_free(pk_key);
    EVP_SIGNATURE_free(alg);
    return 0;
}
