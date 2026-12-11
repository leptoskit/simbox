extern __attribute__((visibility("hidden"))) const unsigned lookup[3];

unsigned guest_entry(void) {
    return lookup[1] + 5;
}
