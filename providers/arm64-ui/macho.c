#include "macho.h"

#include <inttypes.h>
#include <stdbool.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { PAGE = 4096, MAX_SEGMENTS = 16, MAX_IMAGE = 4 * 1024 * 1024 };
enum {
    LC_SEGMENT_64 = 0x19, LC_DYLD_INFO_ONLY = 0x80000022,
    LC_BUILD_VERSION = 0x32, LC_MAIN = 0x80000028, LC_LOAD_DYLIB = 0xc,
    LC_SYMTAB = 2, LC_DYSYMTAB = 0xb, LC_LOAD_DYLINKER = 0xe, LC_UUID = 0x1b,
    LC_FUNCTION_STARTS = 0x26, LC_DATA_IN_CODE = 0x29, LC_CODE_SIGNATURE = 0x1d,
};

typedef struct {
    uint64_t address, size, file_offset, file_size;
    uint32_t protection;
} Segment;

typedef struct {
    const unsigned char *data;
    size_t size;
} Bytes;

void fail(const char *format, ...) {
    va_list arguments;
    va_start(arguments, format);
    vfprintf(stderr, format, arguments);
    va_end(arguments);
    fputc('\n', stderr);
    exit(EXIT_FAILURE);
}

void check_uc(uc_err result, const char *operation) {
    if (result != UC_ERR_OK) fail("%s: %s", operation, uc_strerror(result));
}

uint64_t guest_u64(uc_engine *uc, uint64_t address) {
    uint64_t value;
    check_uc(uc_mem_read(uc, address, &value, sizeof(value)), "read guest pointer");
    return value;
}

uint32_t guest_u32(uc_engine *uc, uint64_t address) {
    uint32_t value;
    check_uc(uc_mem_read(uc, address, &value, sizeof(value)), "read guest word");
    return value;
}

void write_u64(uc_engine *uc, uint64_t address, uint64_t value) {
    check_uc(uc_mem_write(uc, address, &value, sizeof(value)), "write guest pointer");
}

void guest_string(uc_engine *uc, uint64_t address, char *out, size_t capacity) {
    for (size_t i = 0; i < capacity; ++i) {
        check_uc(uc_mem_read(uc, address + i, &out[i], 1), "read guest string");
        if (!out[i]) return;
        if ((unsigned char)out[i] > 127) fail("only ASCII metadata strings are supported");
    }
    fail("unterminated or oversized guest string");
}

static Bytes slice(Bytes bytes, uint64_t start, uint64_t length) {
    if (start > bytes.size || length > bytes.size - start) fail("truncated Mach-O field");
    return (Bytes){bytes.data + start, length};
}

static uint32_t u32(Bytes bytes, size_t pos) {
    uint32_t value;
    memcpy(&value, slice(bytes, pos, 4).data, 4);
    return value;
}

static uint64_t u64(Bytes bytes, size_t pos) {
    uint64_t value;
    memcpy(&value, slice(bytes, pos, 8).data, 8);
    return value;
}

static const char *string_at(Bytes bytes, size_t pos) {
    if (pos >= bytes.size || !memchr(bytes.data + pos, 0, bytes.size - pos))
        fail("missing Mach-O string terminator");
    return (const char *)bytes.data + pos;
}

static uint64_t uleb(Bytes bytes, size_t *cursor) {
    uint64_t value = 0;
    for (unsigned shift = 0; shift < 64; shift += 7) {
        uint8_t byte = *slice(bytes, (*cursor)++, 1).data;
        if (shift == 63 && (byte & 0x7e)) break;
        value |= (uint64_t)(byte & 0x7f) << shift;
        if (!(byte & 0x80)) return value;
    }
    fail("invalid dyld ULEB128");
}

static uint64_t add(uint64_t left, uint64_t right) {
    if (right > UINT64_MAX - left) fail("Mach-O offset overflow");
    return left + right;
}

static Library library_named(const char *name) {
    static const char *const names[] = {
        [LIB_OBJC] = "/usr/lib/libobjc.A.dylib",
        [LIB_UIKIT] = "/System/Library/Frameworks/UIKit.framework/UIKit",
        [LIB_CF] = "/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation",
        [LIB_SYSTEM] = "/usr/lib/libSystem.B.dylib",
    };
    for (size_t i = 0; i < sizeof(names) / sizeof(*names); ++i)
        if (!strcmp(name, names[i])) return (Library)i;
    fail("unsupported dylib install name");
}

/* Bind the supported classic pointer imports eagerly, including the lazy stream. */
static void bind_pointers(uc_engine *uc, Bytes bytes, bool lazy, const Segment *segments,
                          size_t segment_count, const Library *libraries, size_t library_count,
                          Resolve resolve) {
    size_t cursor = 0, segment_index = segment_count, bound = 0;
    uint64_t offset = 0, ordinal = 0;
    const char *symbol = NULL;
    while (cursor < bytes.size) {
        uint8_t byte = bytes.data[cursor++];
        uint8_t operation = byte & 0xf0;
        uint8_t immediate = byte & 0x0f;
        uint64_t count = 0, skip = 0;
        switch (operation) {
        case 0x00:
            if (!lazy) return;
            ordinal = 0;
            symbol = NULL;
            segment_index = segment_count;
            continue;
        case 0x10: /* dylib ordinal immediate */
            ordinal = immediate;
            continue;
        case 0x20: /* dylib ordinal ULEB */
            ordinal = uleb(bytes, &cursor);
            continue;
        case 0x40:
            if (immediate) fail("unsupported bind flags %#x", immediate);
            symbol = string_at(bytes, cursor);
            cursor += strlen(symbol) + 1;
            continue;
        case 0x50:
            if (immediate != 1) fail("only pointer binds are supported");
            continue;
        case 0x60:
            if (uleb(bytes, &cursor) != 0) fail("nonzero bind addend");
            continue;
        case 0x70:
            segment_index = immediate;
            offset = uleb(bytes, &cursor);
            continue;
        case 0x80:
            offset += uleb(bytes, &cursor); /* LLD encodes backward deltas modulo 2^64. */
            continue;
        case 0x90:
            count = 1;
            break;
        case 0xa0:
            count = 1;
            skip = uleb(bytes, &cursor);
            break;
        case 0xb0:
            count = 1;
            skip = immediate * 8;
            break;
        case 0xc0:
            count = uleb(bytes, &cursor);
            skip = uleb(bytes, &cursor);
            break;
        default:
            fail("unsupported dyld bind opcode %#x", byte);
        }
        if (!symbol || segment_index >= segment_count || count > 4096 - bound)
            fail("invalid dyld pointer bind");
        if (!ordinal || ordinal > library_count) fail("invalid bind library ordinal");
        uint64_t value = resolve(libraries[ordinal - 1], symbol);
        if (!value) fail("unsupported import %s", symbol);
        const Segment *segment = &segments[segment_index];
        if (!(segment->protection & UC_PROT_WRITE)) fail("bind outside writable segment");
        for (uint64_t i = 0; i < count; ++i) {
            if (offset > segment->size || segment->size - offset < 8)
                fail("pointer bind outside segment");
            write_u64(uc, add(segment->address, offset), value);
            offset = add(offset, add(8, skip));
        }
        bound += count;
    }
}

static void load_sections(Image *image, Bytes command, Segment segment) {
    uint32_t count = u32(command, 64);
    for (uint32_t i = 0; i < count; ++i) {
        Bytes section = slice(command, 72 + 80ULL * i, 80);
        const char *name = (const char *)section.data;
        uint64_t address = u64(section, 32), size = u64(section, 40);
        /* These mechanisms require startup work before LC_MAIN. */
        uint32_t type = u32(section, 64) & 0xff;
        if (type == 0x9 || type == 0xa || type == 0x16 ||
            (type >= 0x11 && type <= 0x15) || !strncmp(name, "__objc_catlist", 16) ||
            !strncmp(name, "__objc_nlclslist", 16) || !strncmp(name, "__objc_nlcatlist", 16))
            fail("initializers, thread-local storage and categories are unsupported");
        if (address < segment.address || address - segment.address > segment.size ||
            size > segment.size - (address - segment.address)) fail("section outside segment");
        if (!strncmp(name, "__objc_classlist", 16)) {
            image->classlist = address;
            image->classlist_size = size;
        } else if (!strncmp(name, "__cfstring", 16)) {
            image->cfstrings = address;
            image->cfstrings_size = size;
        } else if (!strncmp(name, "__text", 16)) {
            if (!(segment.protection & UC_PROT_EXEC)) fail("non-executable text");
            image->code = address;
            image->code_size = size;
        }
    }
}

Image load_image(uc_engine *uc, Resolve resolve, size_t session_bytes) {
    unsigned char *buffer = malloc(MAX_IMAGE + 1);
    if (!buffer) fail("cannot allocate image buffer");
    if (session_bytes > MAX_IMAGE) fail("app image exceeds size limit");
    Bytes file = {buffer, fread(buffer, 1, session_bytes ? session_bytes : MAX_IMAGE + 1, stdin)};
    if (session_bytes && file.size != session_bytes) fail("incomplete session app image");
    if (ferror(stdin) || file.size > MAX_IMAGE) fail("image unreadable or exceeds size limit");

    if (u32(file, 0) != 0xfeedfacf || u32(file, 4) != 0x0100000c ||
        u32(file, 8) != 0 || u32(file, 12) != 2)
        fail("expected a thin arm64 Mach-O MH_EXECUTE");
    uint32_t commands = u32(file, 16);
    Bytes load = slice(file, 32, u32(file, 20));
    Image image = {0};
    Segment segments[MAX_SEGMENTS];
    Library libraries[16];
    size_t cursor = 0, segment_count = 0, library_count = 0;
    uint64_t image_base = 0, entry_offset = 0;
    bool simulator = false, has_main = false;
    Bytes binds = {0}, lazy = {0};
    for (uint32_t i = 0; i < commands; ++i) {
        Bytes command = slice(load, cursor, u32(load, cursor + 4));
        cursor += command.size;
        switch (u32(command, 0)) {
        case LC_SEGMENT_64: {
            if (segment_count == MAX_SEGMENTS) fail("too many segments");
            Segment segment = {u64(command, 24), u64(command, 32), u64(command, 40),
                               u64(command, 48), u32(command, 60)};
            segments[segment_count++] = segment;
            if (segment.protection == UC_PROT_NONE) break; /* __PAGEZERO */
            if (segment.size > MAX_IMAGE || segment.file_size > segment.size ||
                segment.address % PAGE || segment.protection > UC_PROT_ALL)
                fail("unsupported Mach-O segment");
            uint64_t map_size = (segment.size + PAGE - 1) & ~(uint64_t)(PAGE - 1);
            check_uc(uc_mem_map(uc, segment.address, map_size, segment.protection), "map segment");
            Bytes contents = slice(file, segment.file_offset, segment.file_size);
            check_uc(uc_mem_write(uc, segment.address, contents.data, contents.size), "copy segment");
            if (!strncmp((const char *)command.data + 8, "__TEXT", 16)) image_base = segment.address;
            load_sections(&image, command, segment);
            break;
        }
        case LC_BUILD_VERSION:
            if (u32(command, 8) != 7 || simulator) fail("expected one iOS Simulator platform");
            simulator = true;
            break;
        case LC_DYLD_INFO_ONLY:
            if (u32(command, 28)) fail("weak binding is unsupported");
            binds = slice(file, u32(command, 16), u32(command, 20));
            lazy = slice(file, u32(command, 32), u32(command, 36));
            break;
        case LC_LOAD_DYLIB:
            if (library_count == sizeof(libraries) / sizeof(*libraries)) fail("too many dylibs");
            libraries[library_count++] = library_named(string_at(command, u32(command, 8)));
            break;
        case LC_MAIN:
            entry_offset = u64(command, 8);
            has_main = true;
            break;
        case LC_SYMTAB: case LC_DYSYMTAB: case LC_LOAD_DYLINKER: case LC_UUID:
        case LC_FUNCTION_STARTS: case LC_DATA_IN_CODE: case LC_CODE_SIGNATURE:
            break; /* No host dynamic linker is invoked. */
        default:
            fail("unsupported load command %#x", u32(command, 0));
        }
    }
    if (cursor != load.size || !simulator || !has_main || !image_base || !image.classlist ||
        !image.code || !binds.size)
        fail("missing iOS Simulator entry, Objective-C metadata, or classic binds");
    image.entry = add(image_base, entry_offset);
    if (image.entry % 4 || image.entry < image.code || image.entry - image.code >= image.code_size)
        fail("entry outside guest code");
    /* Preferred virtual addresses are used, so the slide for each rebase is zero. */
    bind_pointers(uc, binds, false, segments, segment_count, libraries, library_count, resolve);
    bind_pointers(uc, lazy, true, segments, segment_count, libraries, library_count, resolve);
    free(buffer);
    return image;
}
