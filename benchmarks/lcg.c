#include <stdint.h>
#include <stdio.h>

int main(void) {
    int64_t n = 50000000;
    int64_t x = 1234567;
    int64_t acc = 0;
    for (int64_t i = 0; i < n; i++) {
        x = (x * 1664525 + 1013904223) % 2147483647;
        acc += x % 97;
    }
    printf("%lld\n", (long long)acc);
    return 0;
}
