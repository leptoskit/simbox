// Freestanding entry and helper for the arm64 iOS simulator target.
#ifndef INPUT
#define INPUT 5u
#endif

__attribute__((noinline))
unsigned adjust(volatile unsigned *slot) {
    unsigned value = *slot;
    if (value)
        *slot = value + 7u;
    return *slot;
}

unsigned guest_entry(void) {
    volatile unsigned slot = INPUT;
    return adjust(&slot) + 1u;
}
