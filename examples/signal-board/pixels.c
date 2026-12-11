#include <cairo.h>
#include <inttypes.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>

static int read_png(const char *path, cairo_surface_t **result) {
    *result = cairo_image_surface_create_from_png(path);
    cairo_status_t status = cairo_surface_status(*result);
    if (status != CAIRO_STATUS_SUCCESS) {
        fprintf(stderr, "%s: %s\n", path, cairo_status_to_string(status));
        return 0;
    }
    cairo_format_t format = cairo_image_surface_get_format(*result);
    if (format != CAIRO_FORMAT_RGB24 && format != CAIRO_FORMAT_ARGB32) {
        fprintf(stderr, "%s: expected a 32-bit Cairo image surface\n", path);
        return 0;
    }
    cairo_surface_flush(*result);
    return 1;
}

static uint32_t pixel(const unsigned char *address, cairo_format_t format) {
    uint32_t value;
    memcpy(&value, address, sizeof(value));
    return format == CAIRO_FORMAT_RGB24 ? value | UINT32_C(0xff000000) : value;
}

int main(int argc, char **argv) {
    if (argc != 3) {
        fprintf(stderr, "usage: pixels FIRST.png SECOND.png\n");
        return 2;
    }
    cairo_surface_t *first = NULL, *second = NULL;
    int status = 2;
    if (!read_png(argv[1], &first) || !read_png(argv[2], &second)) goto cleanup;
    int width = cairo_image_surface_get_width(first), height = cairo_image_surface_get_height(first);
    if (width != cairo_image_surface_get_width(second) || height != cairo_image_surface_get_height(second)) {
        fprintf(stderr, "PNG dimensions differ\n");
        goto cleanup;
    }

    const unsigned char *left = cairo_image_surface_get_data(first);
    const unsigned char *right = cairo_image_surface_get_data(second);
    int left_stride = cairo_image_surface_get_stride(first);
    int right_stride = cairo_image_surface_get_stride(second);
    cairo_format_t left_format = cairo_image_surface_get_format(first);
    cairo_format_t right_format = cairo_image_surface_get_format(second);
    uint64_t changed = 0;
    for (int y = 0; y < height; ++y) {
        for (int x = 0; x < width; ++x)
            changed += pixel(left + 4 * x, left_format) != pixel(right + 4 * x, right_format);
        left += left_stride;
        right += right_stride;
    }
    printf("%" PRIu64 "\n", changed);
    status = 0;

cleanup:
    if (first) cairo_surface_destroy(first);
    if (second) cairo_surface_destroy(second);
    return status;
}
