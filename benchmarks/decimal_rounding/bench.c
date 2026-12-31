#include <stdint.h>
#include <stdio.h>

// Benchmark 3 (C reference): manual fixed-scale __int128 cents with HALF_EVEN division by 3.
static __int128 div_half_even(__int128 a, __int128 d) {
    __int128 q = a / d;
    __int128 r = a % d;
    if (r < 0) r = -r;
    __int128 twice = 2 * r;
    if (twice > d || (twice == d && (q & 1) != 0)) {
        q += (a < 0) ? -1 : 1;
    }
    return q;
}

static __int128 run_installments(int64_t n) {
    __int128 total = 0;
    __int128 amount = 1000; // 10.00 (scale 2)
    for (int64_t i = 1; i <= n; i++) {
        total += div_half_even(amount, 3);
        amount += 7; // + 0.07
    }
    return total;
}

int main(void) {
    volatile int64_t n = 20000;
    __int128 t = run_installments(n);
    printf("%lld.%02lld\n", (long long)(t / 100), (long long)(t % 100));
    return 0;
}
