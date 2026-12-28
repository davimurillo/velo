/* Native C99 helper linked against VELO Level-1 FFI (`extern "C"`, VELO-SPEC-014) */
#include <stdint.h>

static int64_t g_last_audit_code = 0;

int64_t c_apply_bps_fee(int64_t cents, int64_t bps) {
    /* Deterministic integer fee calculation in basis points (100 bps = 1%) */
    return (cents * bps) / 10000;
}

int32_t c_is_over_limit(int64_t cents, int64_t limit_cents) {
    return cents > limit_cents ? 1 : 0;
}

void c_record_audit_code(int64_t code) {
    g_last_audit_code = code;
}

int64_t c_last_audit_code(void) {
    return g_last_audit_code;
}
