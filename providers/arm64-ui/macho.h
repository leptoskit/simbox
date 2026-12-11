#ifndef MACHO_H
#define MACHO_H

#include <stdint.h>
#include <unicorn/unicorn.h>

typedef struct {
    uint64_t entry, classlist, classlist_size;
    uint64_t code, code_size, cfstrings, cfstrings_size;
} Image;

typedef enum { LIB_OBJC, LIB_UIKIT, LIB_CF, LIB_SYSTEM } Library;
typedef uint64_t (*Resolve)(Library library, const char *symbol);

Image load_image(uc_engine *uc, Resolve resolve, size_t session_bytes);
void fail(const char *format, ...) __attribute__((format(printf, 1, 2), noreturn));
void check_uc(uc_err result, const char *operation);
uint64_t guest_u64(uc_engine *uc, uint64_t address);
uint32_t guest_u32(uc_engine *uc, uint64_t address);
void write_u64(uc_engine *uc, uint64_t address, uint64_t value);
void guest_string(uc_engine *uc, uint64_t address, char *out, size_t capacity);

#endif
