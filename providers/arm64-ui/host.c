#define _POSIX_C_SOURCE 200809L
#include "macho.h"

#include <cairo.h>
#include <unicorn/arm64.h>

#include <errno.h>
#include <inttypes.h>
#include <math.h>
#include <stdbool.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

enum {
    BRIDGE = 0x200000, MSG_SEND = BRIDGE, ALLOC_INIT = BRIDGE + 4,
    RETURN_PC = BRIDGE + 8, BINDER = BRIDGE + 12, ALLOC = BRIDGE + 16,
    CLASS_BASE = 0x300000, CFSTRING_CLASS = CLASS_BASE + 0x800,
    EMPTY_CACHE = CLASS_BASE + 0x808, META_OBJECT = CLASS_BASE + 0x810,
    HEAP = 0x400000, HEAP_SIZE = 0x20000, STACK = 0x500000, STACK_SIZE = 0x20000,
    MAX_OBJECTS = 192, MAX_CLASSES = 16, MAX_METHODS = 32,
    INSTRUCTION_LIMIT = 100000, TIMEOUT_US = 500000,
};

typedef struct { double x, y, width, height; } Rect;
typedef struct { double red, green, blue, alpha; } Color;
typedef enum {
    OBJECT, SCREEN, COLOR, FONT, VIEW, WINDOW, LABEL, CONTROL, BUTTON, CLASS_COUNT,
} Kind;

static const struct { const char *name; Kind parent; } kinds[] = {
    [OBJECT] = {"NSObject", OBJECT}, [SCREEN] = {"UIScreen", OBJECT},
    [COLOR] = {"UIColor", OBJECT}, [FONT] = {"UIFont", OBJECT},
    [VIEW] = {"UIView", OBJECT}, [WINDOW] = {"UIWindow", VIEW},
    [LABEL] = {"UILabel", VIEW}, [CONTROL] = {"UIControl", VIEW},
    [BUTTON] = {"UIButton", CONTROL},
};

typedef struct Object Object;
struct Object {
    uint64_t address, class_address;
    Kind kind;
    Rect frame;
    Color background, ink, color;
    double font_size, font_weight;
    bool centered;
    char text[160];
    Object *font, *title_label, *first, *next, *parent;
    uint64_t target, action;
};

typedef struct { uint64_t selector, types, imp; char name[80]; } GuestMethod;
typedef struct {
    uint64_t address;
    uint32_t instance_size;
    char name[80];
    GuestMethod methods[MAX_METHODS];
    size_t method_count;
} GuestClass;

typedef struct {
    uc_engine *uc;
    Image image;
    Object objects[MAX_OBJECTS];
    size_t object_count;
    uint64_t heap_next;
    GuestClass classes[MAX_CLASSES];
    size_t class_count;
    Object *window, *screen;
    int width, height, scale;
    const char *stage;
    size_t instructions, redirects, committed_actions;
    uint64_t next_pc;
    const GuestClass *entry_class;
    const GuestMethod *entry_method;
    bool action_pending;
} Host;

static uint64_t class_token(Kind kind) {
    return CLASS_BASE + (kind + 1) * 8;
}

static uint64_t resolve(Library library, const char *symbol) {
    static const struct { Library library; const char *name; uint64_t address; } symbols[] = {
        {LIB_OBJC, "_objc_msgSend", MSG_SEND}, {LIB_OBJC, "_objc_alloc_init", ALLOC_INIT}, {LIB_OBJC, "_objc_alloc", ALLOC},
        {LIB_CF, "___CFConstantStringClassReference", CFSTRING_CLASS}, {LIB_OBJC, "__objc_empty_cache", EMPTY_CACHE},
        {LIB_OBJC, "_OBJC_METACLASS_$_NSObject", META_OBJECT}, {LIB_SYSTEM, "dyld_stub_binder", BINDER},
    };
    for (size_t i = 0; i < sizeof(symbols) / sizeof(*symbols); ++i)
        if (library == symbols[i].library && !strcmp(symbol, symbols[i].name)) return symbols[i].address;
    const char prefix[] = "_OBJC_CLASS_$_";
    if (strncmp(symbol, prefix, sizeof(prefix) - 1)) return 0;
    for (Kind kind = OBJECT; kind < CLASS_COUNT; ++kind)
        if (library == (kind == OBJECT ? LIB_OBJC : LIB_UIKIT) &&
            !strcmp(symbol + sizeof(prefix) - 1, kinds[kind].name)) return class_token(kind);
    return 0;
}

static bool is_kind(Kind kind, Kind ancestor) {
    for (; kind != OBJECT && kind != ancestor; kind = kinds[kind].parent) {}
    return kind == ancestor;
}

static GuestClass *guest_class(Host *host, uint64_t address) {
    for (size_t i = 0; i < host->class_count; ++i)
        if (host->classes[i].address == address) return &host->classes[i];
    return NULL;
}

static void register_classes(Host *host) {
    if (host->image.classlist_size % 8 || host->image.classlist_size / 8 > MAX_CLASSES)
        fail("invalid Objective-C class list");
    for (uint64_t i = 0; i < host->image.classlist_size; i += 8) {
        uc_engine *uc = host->uc;
        GuestClass *cls = &host->classes[host->class_count++];
        cls->address = guest_u64(uc, host->image.classlist + i);
        if (guest_u64(uc, cls->address + 8) != class_token(OBJECT))
            fail("only guest subclasses of NSObject are supported");
        uint64_t meta = guest_u64(uc, cls->address);
        uint64_t meta_ro = guest_u64(uc, meta + 32) & ~UINT64_C(7);
        if (guest_u64(uc, meta_ro + 32)) fail("guest class methods are unsupported");
        uint64_t ro = guest_u64(uc, cls->address + 32) & ~UINT64_C(7);
        cls->instance_size = guest_u32(uc, ro + 8);
        guest_string(uc, guest_u64(uc, ro + 24), cls->name, sizeof(cls->name));
        uint64_t list = guest_u64(uc, ro + 32);
        if (cls->instance_size < 8 || cls->instance_size > 4096) fail("unsupported instance size");
        if (!list) continue;
        uint32_t flags = guest_u32(uc, list);
        bool relative = (flags & 0x80000000U) != 0;
        bool direct_selector = (flags & 0x40000000U) != 0;
        uint32_t entry_size = flags & 0x0000fffcU;
        cls->method_count = guest_u32(uc, list + 4);
        if (entry_size != (relative ? 12U : 24U) || cls->method_count > MAX_METHODS)
            fail("unsupported Objective-C metadata layout");
        for (size_t j = 0; j < cls->method_count; ++j) {
            GuestMethod *method = &cls->methods[j];
            uint64_t slot = list + 8 + j * entry_size;
            if (relative) {
                uint64_t selector_slot = slot + (int32_t)guest_u32(uc, slot);
                method->selector = direct_selector ? selector_slot : guest_u64(uc, selector_slot);
                method->types = slot + 4 + (int32_t)guest_u32(uc, slot + 4);
                method->imp = slot + 8 + (int32_t)guest_u32(uc, slot + 8);
            } else {
                method->selector = guest_u64(uc, slot);
                method->types = guest_u64(uc, slot + 8);
                method->imp = guest_u64(uc, slot + 16);
            }
            if (method->imp % 4 || method->imp < host->image.code ||
                method->imp - host->image.code >= host->image.code_size)
                fail("Objective-C method IMP outside guest code");
            guest_string(uc, method->selector, method->name, sizeof(method->name));
        }
    }
}

static Object *new_object(Host *host, uint64_t class_address) {
    Kind kind = OBJECT;
    unsigned size = 8;
    GuestClass *guest = guest_class(host, class_address);
    if (guest) {
        size = guest->instance_size;
    } else {
        while (kind < CLASS_COUNT && class_token(kind) != class_address) ++kind;
        if (kind == CLASS_COUNT) fail("unknown class token 0x%" PRIx64, class_address);
    }
    if (host->object_count == MAX_OBJECTS || size > HEAP + HEAP_SIZE - host->heap_next)
        fail("guest object capacity exceeded");
    Object *object = &host->objects[host->object_count++];
    *object = (Object){
        .address = host->heap_next, .class_address = class_address, .kind = kind,
        .ink = {0, 0, 0, 1}, .font_size = 17,
    };
    host->heap_next += (size + 7U) & ~7U;
    write_u64(host->uc, object->address, class_address);
    if (kind == BUTTON) {
        object->title_label = new_object(host, class_token(LABEL));
        object->title_label->centered = true;
    }
    return object;
}

static Object *object_at(Host *host, uint64_t address, Kind kind) {
    for (size_t i = 0; i < host->object_count; ++i) {
        Object *object = &host->objects[i];
        if (object->address == address && is_kind(object->kind, kind)) return object;
    }
    fail("invalid %s instance 0x%" PRIx64, kinds[kind].name, address);
}

static void link_child(Object *parent, Object *child) {
    for (Object *node = parent; node; node = node->parent)
        if (node == child) fail("view cycle");
    if (child->parent) fail("view reparenting is outside this slice");
    child->parent = parent;
    Object **next = &parent->first;
    while (*next) next = &(*next)->next;
    *next = child;
}

static uint64_t get_register(Host *host, int reg) {
    uint64_t value;
    check_uc(uc_reg_read(host->uc, reg, &value), "read integer register");
    return value;
}

static void put_register(Host *host, int reg, uint64_t value) {
    check_uc(uc_reg_write(host->uc, reg, &value), "write integer register");
}

static double get_d(Host *host, int index) {
    double value;
    check_uc(uc_reg_read(host->uc, UC_ARM64_REG_D0 + index, &value), "read floating-point register");
    if (!isfinite(value)) fail("non-finite geometry or color argument");
    return value;
}

static void put_d(Host *host, int index, double value) {
    check_uc(uc_reg_write(host->uc, UC_ARM64_REG_D0 + index, &value), "write floating-point register");
}

static Rect get_rect(Host *host) {
    Rect rect = {get_d(host, 0), get_d(host, 1), get_d(host, 2), get_d(host, 3)};
    if (rect.width < 0 || rect.height < 0 || rect.width > 65536 || rect.height > 65536 ||
        fabs(rect.x) > 65536 || fabs(rect.y) > 65536) fail("view geometry out of range");
    return rect;
}

static void set_text(Host *host, Object *object, uint64_t value) {
    Image image = host->image;
    if (value < image.cfstrings || value - image.cfstrings >= image.cfstrings_size ||
        (value - image.cfstrings) % 32 ||
        guest_u64(host->uc, value) != CFSTRING_CLASS ||
        guest_u64(host->uc, value + 8) != 0x7c8)
        fail("expected a compiler-emitted ASCII constant NSString");
    uint64_t length = guest_u64(host->uc, value + 24);
    if (length >= sizeof(object->text)) fail("constant NSString too long");
    uint64_t chars = guest_u64(host->uc, value + 16);
    check_uc(uc_mem_read(host->uc, chars, object->text, length + 1), "read NSString bytes");
    for (size_t i = 0; i < length; ++i)
        if ((unsigned char)object->text[i] > 127) fail("only ASCII constant strings are supported");
    if (memchr(object->text, '\0', length) || object->text[length])
        fail("invalid ASCII constant NSString length");
}

static void quoted(const char *string) {
    putchar('"');
    for (const unsigned char *p = (const unsigned char *)string; *p; ++p) {
        if (*p == '"' || *p == '\\') putchar('\\');
        if (*p < 32) printf("\\u%04x", (unsigned)*p);
        else putchar(*p);
    }
    putchar('"');
}

static const GuestMethod *find_method(const GuestClass *cls, const char *name) {
    if (!cls) return NULL;
    for (size_t i = 0; i < cls->method_count; ++i) {
        if (!strcmp(cls->methods[i].name, name)) return &cls->methods[i];
    }
    return NULL;
}

/* Tail-dispatch objc_msgSend (or an optimized initializer) to the compiled
 * implementation, retaining the caller's link register across Unicorn slices. */
static bool dispatch_guest(Host *host, const GuestClass *cls, const char *name) {
    const GuestMethod *method = find_method(cls, name);
    if (!method) return false;
    host->entry_class = cls;
    host->entry_method = method;
    host->next_pc = method->imp;
    put_register(host, UC_ARM64_REG_X1, method->selector);
    check_uc(uc_emu_stop(host->uc), "dispatch guest instance method");
    return true;
}

static void message(Host *host) {
    uint64_t receiver = get_register(host, UC_ARM64_REG_X0);
    uint64_t selector = get_register(host, UC_ARM64_REG_X1);
    uint64_t arg = get_register(host, UC_ARM64_REG_X2);
    char name[80];
    guest_string(host->uc, selector, name, sizeof(name));
    for (Kind kind = OBJECT; kind < CLASS_COUNT; ++kind) {
        if (receiver != class_token(kind)) continue;
        if (!strcmp(name, "alloc")) {
            put_register(host, UC_ARM64_REG_X0, new_object(host, receiver)->address);
            return;
        }
        if (kind == SCREEN && !strcmp(name, "mainScreen")) {
            put_register(host, UC_ARM64_REG_X0, host->screen->address);
            return;
        }
        if (kind == COLOR && !strcmp(name, "colorWithRed:green:blue:alpha:")) {
            Object *color = new_object(host, receiver);
            color->color = (Color){get_d(host, 0), get_d(host, 1), get_d(host, 2), get_d(host, 3)};
            put_register(host, UC_ARM64_REG_X0, color->address);
            return;
        }
        if (kind == FONT && !strcmp(name, "systemFontOfSize:weight:")) {
            Object *font = new_object(host, receiver);
            font->font_size = get_d(host, 0);
            if (font->font_size <= 0 || font->font_size > 256) fail("font size out of range");
            font->font_weight = get_d(host, 1);
            put_register(host, UC_ARM64_REG_X0, font->address);
            return;
        }
        if (kind == BUTTON && !strcmp(name, "buttonWithType:")) {
            if (arg != 1) fail("unsupported UIButton type");
            Object *button = new_object(host, receiver);
            put_register(host, UC_ARM64_REG_X0, button->address);
            return;
        }
        fail("unimplemented class message +[%s %s]", kinds[kind].name, name);
    }

    if (guest_class(host, receiver) && !strcmp(name, "alloc")) {
        put_register(host, UC_ARM64_REG_X0, new_object(host, receiver)->address);
        return;
    }
    Object *object = object_at(host, receiver, OBJECT);
    GuestClass *cls = guest_class(host, object->class_address);
    if (dispatch_guest(host, cls, name)) return;
    if (!strcmp(name, "init")) return;
    if (object->kind == SCREEN && !strcmp(name, "bounds")) {
        put_d(host, 0, 0);
        put_d(host, 1, 0);
        put_d(host, 2, host->width);
        put_d(host, 3, host->height);
    } else if (object->kind == SCREEN && !strcmp(name, "scale")) {
        put_d(host, 0, host->scale);
    } else if (is_kind(object->kind, VIEW) &&
               (!strcmp(name, "initWithFrame:") || !strcmp(name, "setFrame:"))) {
        object->frame = get_rect(host);
    } else if (is_kind(object->kind, VIEW) && !strcmp(name, "setBackgroundColor:")) {
        object->background = object_at(host, arg, COLOR)->color;
    } else if (is_kind(object->kind, VIEW) && !strcmp(name, "addSubview:")) {
        link_child(object, object_at(host, arg, VIEW));
    } else if (object->kind == WINDOW && !strcmp(name, "makeKeyAndVisible")) {
        if (host->window) fail("only one visible window is supported");
        host->window = object;
    } else if (object->kind == LABEL && !strcmp(name, "setText:")) {
        set_text(host, object, arg);
    } else if (object->kind == LABEL && !strcmp(name, "setTextColor:")) {
        object->ink = object_at(host, arg, COLOR)->color;
    } else if (object->kind == LABEL && !strcmp(name, "setFont:")) {
        object->font = object_at(host, arg, FONT);
    } else if (object->kind == LABEL && !strcmp(name, "setTextAlignment:")) {
        if (arg > 1) fail("unsupported text alignment");
        object->centered = arg == 1;
    } else if (object->kind == BUTTON && !strcmp(name, "titleLabel")) {
        put_register(host, UC_ARM64_REG_X0, object->title_label->address);
    } else if (object->kind == BUTTON && !strcmp(name, "setTitle:forState:")) {
        if (get_register(host, UC_ARM64_REG_X3) != 0) fail("unsupported control state");
        set_text(host, object->title_label, arg);
    } else if (object->kind == BUTTON && !strcmp(name, "setTitleColor:forState:")) {
        if (get_register(host, UC_ARM64_REG_X3) != 0) fail("unsupported control state");
        object->title_label->ink = object_at(host, arg, COLOR)->color;
    } else if (is_kind(object->kind, CONTROL) && !strcmp(name, "addTarget:action:forControlEvents:")) {
        if (get_register(host, UC_ARM64_REG_X4) != (1UL << 6) || object->target)
            fail("only one explicit touch-up-inside target is supported");
        Object *target = object_at(host, arg, OBJECT);
        uint64_t selector_address = get_register(host, UC_ARM64_REG_X3);
        char action[80], types[80];
        guest_string(host->uc, selector_address, action, sizeof(action));
        const GuestMethod *method = find_method(guest_class(host, target->class_address), action);
        if (!method) fail("missing guest control action %s", action);
        guest_string(host->uc, method->types, types, sizeof(types));
        const char *colon = strchr(action, ':');
        if ((colon && colon[1]) || strcmp(types, colon ? "v24@0:8@16" : "v16@0:8"))
            fail("unsupported control action signature for %s", action);
        object->target = arg;
        object->action = selector_address;
        printf("{\"event\":\"register\",\"control\":\"0x%" PRIx64
               "\",\"target\":\"0x%" PRIx64 "\",\"selector\":", receiver, arg);
        quoted(action);
        puts(",\"mask\":64}");
    } else {
        fail("unimplemented instance message -[%s %s]", cls ? cls->name : kinds[object->kind].name, name);
    }
}

static void instruction(uc_engine *uc, uint64_t address, uint32_t size, void *context) {
    (void)uc;
    (void)size;
    Host *host = context;
    ++host->instructions;
    if (host->entry_method && address == host->entry_method->imp) {
        printf("{\"event\":\"guest-entry\",\"stage\":");
        quoted(host->stage);
        printf(",\"class\":");
        quoted(host->entry_class->name);
        printf(",\"selector\":");
        quoted(host->entry_method->name);
        printf(",\"pc\":\"0x%" PRIx64 "\",\"action\":%s}\n",
               address, host->action_pending ? "true" : "false");
        host->entry_method = NULL;
        host->action_pending = false;
    }
    if (address == MSG_SEND) {
        message(host);
    } else if (address == ALLOC_INIT || address == ALLOC) {
        Object *object = new_object(host, get_register(host, UC_ARM64_REG_X0));
        put_register(host, UC_ARM64_REG_X0, object->address);
        if (address == ALLOC_INIT) dispatch_guest(host, guest_class(host, object->class_address), "init");
    } else if (address == BINDER) {
        fail("unexpected dyld binder execution");
    }
}

static uint64_t invoke(Host *host, const char *stage, uint64_t address,
                       uint64_t receiver, uint64_t selector, uint64_t sender) {
    host->stage = stage;
    host->instructions = 0;
    host->redirects = 0;
    put_register(host, UC_ARM64_REG_SP, STACK + STACK_SIZE);
    put_register(host, UC_ARM64_REG_LR, RETURN_PC);
    put_register(host, UC_ARM64_REG_X0, receiver);
    put_register(host, UC_ARM64_REG_X1, selector);
    put_register(host, UC_ARM64_REG_X2, sender);
    do {
        if (host->instructions >= INSTRUCTION_LIMIT || host->redirects > 64)
            fail("guest budget exhausted in %s", stage);
        host->next_pc = 0;
        uc_err result = uc_emu_start(host->uc, address, RETURN_PC, TIMEOUT_US,
                                     INSTRUCTION_LIMIT - host->instructions);
        if (result != UC_ERR_OK)
            fail("emulate %s at PC 0x%" PRIx64 ": %s", stage,
                 get_register(host, UC_ARM64_REG_PC), uc_strerror(result));
        size_t timeout;
        check_uc(uc_query(host->uc, UC_QUERY_TIMEOUT, &timeout), "check guest timeout");
        if (timeout) fail("guest timed out in %s", stage);
        address = host->next_pc;
        if (address) ++host->redirects;
    } while (address);
    if (host->entry_method || get_register(host, UC_ARM64_REG_PC) != RETURN_PC)
        fail("guest did not return within its budget in %s", stage);
    uint64_t result = get_register(host, UC_ARM64_REG_X0);
    printf("{\"event\":\"guest-return\",\"stage\":");
    quoted(stage);
    printf(",\"instructions\":%zu,\"redirects\":%zu,\"x0\":%" PRIu64 "}\n",
           host->instructions, host->redirects, result);
    return result;
}

static bool contains(Rect frame, double x, double y) {
    return x >= frame.x && y >= frame.y && x - frame.x < frame.width && y - frame.y < frame.height;
}

static Object *hit_test(Object *object, double x, double y) {
    if (!contains(object->frame, x, y) || object->kind == LABEL) return NULL;
    Object *found = object;
    for (Object *child = object->first; child; child = child->next) {
        Object *hit = hit_test(child, x - object->frame.x, y - object->frame.y);
        if (hit) found = hit;
    }
    return found;
}

static void tap(Host *host, const char *stage, int pixel_x, int pixel_y) {
    double x = (double)pixel_x / host->scale, y = (double)pixel_y / host->scale;
    Object *pressed = NULL;
    for (unsigned phase = 0; phase < 2; ++phase) {
        Object *hit = hit_test(host->window, x, y);
        printf("{\"event\":\"pointer\",\"stage\":");
        quoted(stage);
        printf(",\"phase\":\"%s\",\"pixels\":[%d,%d],\"points\":[%.9g,%.9g],"
               "\"hit\":\"0x%" PRIx64 "\",\"kind\":",
               phase ? "up" : "down", pixel_x, pixel_y, x, y, hit ? hit->address : 0);
        quoted(hit ? kinds[hit->kind].name : "none");
        puts("}");
        if (!phase) {
            pressed = hit;
        } else if (hit && hit == pressed && hit->target) {
            host->action_pending = true;
            invoke(host, stage, MSG_SEND, hit->target, hit->action, hit->address);
            if (host->action_pending) fail("registered action did not enter a guest method");
            ++host->committed_actions;
        }
    }
}

static void source(cairo_t *cr, Color color) {
    cairo_set_source_rgba(cr, color.red, color.green, color.blue, color.alpha);
}

static void draw_text(cairo_t *cr, const Object *label, double width, double height) {
    const Object *font = label->font ? label->font : label;
    cairo_save(cr);
    cairo_rectangle(cr, 0, 0, width, height);
    cairo_clip(cr);
    cairo_select_font_face(cr, "DejaVu Sans", CAIRO_FONT_SLANT_NORMAL,
                           font->font_weight >= 0.5 ? CAIRO_FONT_WEIGHT_BOLD : CAIRO_FONT_WEIGHT_NORMAL);
    cairo_set_font_size(cr, font->font_size);
    cairo_text_extents_t text;
    cairo_font_extents_t face;
    cairo_text_extents(cr, label->text, &text);
    cairo_font_extents(cr, &face);
    cairo_move_to(cr, label->centered ? (width - text.x_advance) / 2 : 0,
                  (height - face.ascent - face.descent) / 2 + face.ascent);
    source(cr, label->ink);
    cairo_show_text(cr, label->text);
    cairo_restore(cr);
}

static void draw_view(cairo_t *cr, const Object *object) {
    Rect frame = object->frame;
    cairo_save(cr);
    cairo_translate(cr, frame.x, frame.y);
    if (object->background.alpha > 0) {
        source(cr, object->background);
        cairo_rectangle(cr, 0, 0, frame.width, frame.height);
        cairo_fill(cr);
    }
    if (object->kind == LABEL) draw_text(cr, object, frame.width, frame.height);
    if (object->kind == BUTTON) draw_text(cr, object->title_label, frame.width, frame.height);
    for (const Object *child = object->first; child; child = child->next) draw_view(cr, child);
    cairo_restore(cr);
}

static void emit_view(const char *stage, const Object *object, double offset_x, double offset_y) {
    Rect local = object->frame;
    double x = local.x + offset_x, y = local.y + offset_y;
    printf("{\"event\":\"view\",\"stage\":");
    quoted(stage);
    printf(",\"id\":\"0x%" PRIx64 "\",\"parent\":\"0x%" PRIx64 "\",\"class\":",
           object->address, object->parent ? object->parent->address : 0);
    quoted(kinds[object->kind].name);
    printf(",\"frame\":[%.9g,%.9g,%.9g,%.9g],\"global\":[%.9g,%.9g,%.9g,%.9g],\"text\":",
           local.x, local.y, local.width, local.height, x, y, local.width, local.height);
    quoted(object->title_label ? object->title_label->text : object->text);
    printf(",\"registeredControl\":%s}\n", object->target ? "true" : "false");
    for (const Object *child = object->first; child; child = child->next) emit_view(stage, child, x, y);
}

static cairo_status_t write_png(void *file, const unsigned char *data, unsigned length) {
    return fwrite(data, 1, length, file) == length ? CAIRO_STATUS_SUCCESS : CAIRO_STATUS_WRITE_ERROR;
}

static void capture(Host *host, const char *stage) {
    cairo_surface_t *surface = cairo_image_surface_create(CAIRO_FORMAT_ARGB32,
        host->width * host->scale, host->height * host->scale);
    cairo_surface_set_device_scale(surface, host->scale, host->scale);
    cairo_t *cr = cairo_create(surface);
    draw_view(cr, host->window);
    if (cairo_status(cr) != CAIRO_STATUS_SUCCESS) fail("Cairo draw failed");
    cairo_destroy(cr);
    char path[16];
    snprintf(path, sizeof(path), "%s.png", stage);
    FILE *file = fopen(path, "wbx");
    if (!file) fail("create %s: %s", path, strerror(errno));
    cairo_status_t result = cairo_surface_write_to_png_stream(surface, write_png, file);
    if (fclose(file)) fail("finish %s: %s", path, strerror(errno));
    if (result != CAIRO_STATUS_SUCCESS) fail("write PNG: %s", cairo_status_to_string(result));
    cairo_surface_destroy(surface);
    printf("{\"event\":\"capture\",\"stage\":");
    quoted(stage);
    printf(",\"png\":");
    quoted(path);
    printf(",\"actions\":%zu}\n", host->committed_actions);
    emit_view(stage, host->window, 0, 0);
}

static int number(const char *value, int min, int max) {
    char *end;
    errno = 0;
    long parsed = strtol(value, &end, 10);
    if (errno || end == value || *end || parsed < min || parsed > max)
        fail("expected integer between %d and %d: %s", min, max, value);
    return (int)parsed;
}

/* Session stdin is a full-duplex socket. The validated image comes first,
 * followed by little-endian button IDs. Each reply lists (ID, size, ASCII)
 * records for buttons attached to the window and ends with an eight-byte zero. */
static void send_buttons(FILE *reply, const Object *view) {
    if (view->kind == BUTTON) {
        uint8_t length = (uint8_t)strlen(view->title_label->text);
        if (fwrite(&view->address, 8, 1, reply) != 1 || fputc(length, reply) == EOF ||
            fwrite(view->title_label->text, 1, length, reply) != length)
            fail("write button snapshot");
    }
    for (const Object *child = view->first; child; child = child->next) send_buttons(reply, child);
}

/* At half a pixel, both neighbours are equally close to the logical center. */
static size_t nearest_pixels(double center, double pixels[2]) {
    pixels[0] = nearbyint(center);
    if (fabs(center - pixels[0]) != 0.5) return 1;
    pixels[1] = center + (center - pixels[0]);
    return 2;
}

static void tap_button(Host *host, Object *button, const char *stage) {
    double x = button->frame.width / 2, y = button->frame.height / 2;
    for (Object *v = button; v; v = v->parent) {
        x += v->frame.x;
        y += v->frame.y;
    }
    if (button->target && hit_test(host->window, x, y) == button) {
        double xs[2], ys[2];
        size_t nx = nearest_pixels(x * host->scale, xs);
        size_t ny = nearest_pixels(y * host->scale, ys);
        for (size_t j = 0; j < ny; ++j) {
            for (size_t i = 0; i < nx; ++i) {
                if (xs[i] >= 0 && xs[i] < host->width * host->scale &&
                    ys[j] >= 0 && ys[j] < host->height * host->scale &&
                    hit_test(host->window, xs[i] / host->scale, ys[j] / host->scale) == button) {
                    tap(host, stage, (int)xs[i], (int)ys[j]);
                    return;
                }
            }
        }
    }
    fail("selected button is not the registered pointer hit");
}

static void serve_window(Host *host) {
    FILE *reply = fdopen(dup(STDIN_FILENO), "wb");
    if (!reply) fail("open UI session socket");
    for (unsigned stage = 1; ; ++stage) {
        uint64_t id = 0;
        send_buttons(reply, host->window);
        if (fwrite(&id, sizeof(id), 1, reply) != 1 || fflush(stdout) || fflush(reply))
            fail("flush UI snapshot");
        size_t bytes = fread(&id, 1, sizeof(id), stdin);
        if (!bytes && feof(stdin)) break;
        if (stage > 16 || bytes != sizeof(id)) fail("invalid or excessive UI tap");
        Object *button = object_at(host, id, BUTTON);
        char name[8];
        snprintf(name, sizeof(name), "%03u", stage);
        tap_button(host, button, name);
        capture(host, name);
    }
    if (fclose(reply)) fail("close UI session socket");
}

int main(int argc, char **argv) {
    /* The CLI supplies a private current directory and the validated image on stdin. */
    bool session = argc == 6 && !strcmp(argv[1], "--session");
    if (session) { ++argv; --argc; }
    if (!session && (argc < 4 || argc > 36 || (argc - 4) % 2))
        fail("usage: simbox-arm64-ui WIDTH_PT HEIGHT_PT SCALE [X_PX Y_PX ...]");
    Host host = {.width = number(argv[1], 1, 2048), .height = number(argv[2], 1, 2048),
                 .scale = number(argv[3], 1, 4), .heap_next = HEAP};
    if (host.width * host.height * host.scale * host.scale > 8 * 1024 * 1024)
        fail("framebuffer exceeds eight megapixels");

    check_uc(uc_open(UC_ARCH_ARM64, UC_MODE_ARM, &host.uc), "open Unicorn ARM64");
    check_uc(uc_mem_map(host.uc, BRIDGE, 4096, UC_PROT_READ | UC_PROT_EXEC), "map runtime thunks");
    const uint32_t instructions[] = {0xd65f03c0, 0xd65f03c0, 0xd65f03c0, 0xd65f03c0, 0xd65f03c0};
    check_uc(uc_mem_write(host.uc, BRIDGE, instructions, sizeof(instructions)), "write runtime thunks");
    check_uc(uc_mem_map(host.uc, CLASS_BASE, 4096, UC_PROT_READ), "map class tokens");
    check_uc(uc_mem_map(host.uc, HEAP, HEAP_SIZE, UC_PROT_READ | UC_PROT_WRITE), "map guest heap");
    check_uc(uc_mem_map(host.uc, STACK, STACK_SIZE, UC_PROT_READ | UC_PROT_WRITE), "map guest stack");
    host.image = load_image(host.uc, resolve, session ? (size_t)number(argv[4], 1, 4 * 1024 * 1024) : 0);
    register_classes(&host);
    host.screen = new_object(&host, class_token(SCREEN));
    uc_hook code;
    check_uc(uc_hook_add(host.uc, &code, UC_HOOK_CODE, instruction, &host, 1, 0), "hook ARM64 instructions");
    unsigned major, minor;
    uc_version(&major, &minor);
    printf("{\"event\":\"configuration\",\"points\":[%d,%d],\"scale\":%d,\"pixels\":[%d,%d],"
           "\"entry\":\"0x%" PRIx64 "\",\"instructionLimit\":%d,\"timeoutUsPerSlice\":%d,\"unicornApi\":\"%u.%u\","
           "\"cairo\":\"%s\"}\n", host.width, host.height, host.scale, host.width * host.scale,
           host.height * host.scale, host.image.entry, INSTRUCTION_LIMIT,
           TIMEOUT_US, major, minor, cairo_version_string());
    if (invoke(&host, "startup", host.image.entry, 0, 0, 0) || !host.window)
        fail("guest did not initialize a visible window");

    capture(&host, "000");
    if (session) serve_window(&host);
    for (int i = 4; !session && i < argc; i += 2) {
        char stage[8];
        snprintf(stage, sizeof(stage), "%03u", (unsigned)(i - 4) / 2 + 1);
        int x = number(argv[i], 0, host.width * host.scale - 1);
        int y = number(argv[i + 1], 0, host.height * host.scale - 1);
        tap(&host, stage, x, y);
        capture(&host, stage);
    }

    check_uc(uc_close(host.uc), "close Unicorn");
    if (fflush(stdout) || ferror(stdout)) fail("cannot write render trace");
    return 0;
}
