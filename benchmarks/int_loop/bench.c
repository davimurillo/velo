#include <stdint.h>
#include <stdio.h>

static int64_t compute(int64_t n) {
    int64_t acc = 1;
    for (int64_t i = 1; i <= n; i++) {
        acc = (acc * 16807LL) % 2147483647LL;
    }
    return acc;
}

int main(void) {
    volatile int64_t n = 20000000;
    printf("%lld\n", (long long)compute(n));
    return 0;
}
