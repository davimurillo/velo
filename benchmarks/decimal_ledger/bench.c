#include <stdint.h>
#include <stdio.h>

// Manual fixed-scale __int128 (scale=4, no dynamic scale alignment or overflow checks)
static __int128 run_ledger(int64_t n) {
    __int128 balance = 0;
    __int128 unit = 10;      // 0.10 (scale 2)
    __int128 tax_rate = 18;  // 0.18 (scale 2)
    for (int64_t i = 1; i <= n; i++) {
        __int128 gross = unit * 100 + unit * tax_rate; // scale 4
        balance += gross;
        unit += 1;
    }
    return balance;
}

int main(void) {
    volatile int64_t n = 50000;
    __int128 b = run_ledger(n);
    long long int_part = (long long)(b / 10000);
    long long frac_part = (long long)(b % 10000);
    printf("%lld.%04lld\n", int_part, frac_part);
    return 0;
}
