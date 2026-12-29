/* Native C99 Level-2 FFI helper linked via `--link` (VELO-SPEC-019) */
#include <stdint.h>

typedef int32_t velo_bool_t;

typedef struct VeloDecimal {
    uint64_t lo;
    uint64_t hi;
    uint32_t scale;
    uint32_t neg;
} VeloDecimal;

typedef struct FxQuote {
    int64_t lots;
    VeloDecimal rate;
    velo_bool_t locked;
} FxQuote;

void c_adjust_quote(const FxQuote* q, const VeloDecimal* spread, FxQuote* out) {
    out->lots = q->lots * 2;
    /* Both rate and spread use scale 2 in this deterministic test fixture */
    out->rate.lo = q->rate.lo + spread->lo;
    out->rate.hi = q->rate.hi + spread->hi;
    out->rate.scale = q->rate.scale;
    out->rate.neg = q->rate.neg;
    out->locked = q->locked ? 0 : 1;
}
