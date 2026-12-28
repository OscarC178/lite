/* Build 18: loaded into WebKit's page processes ahead of the picture libraries (stills.rs).
 *
 * WebKitGTK 2.54.3 keeps every decoded frame of an animated PNG or AVIF, and decodes all the
 * frames of a PNG it has been given in one go, before any script or lite can act: 2 GB in half
 * a second for 300 frames of 1280 x 1280. Here a file whose frames x width x height x 4 is over
 * LITE_ANIM_MB says it has one frame, so WebKit shows the first and decodes no more. A line
 * "frames width height" in the file LITE_ANIM_ALLOW lets that one play (the person clicked). */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <png.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static int too_large(unsigned long long n, unsigned long long w, unsigned long long h) {
    const char *e = getenv("LITE_ANIM_MB"), *f = getenv("LITE_ANIM_ALLOW");
    unsigned long long mb = e ? strtoull(e, 0, 10) : 0, a, b, c;
    if (!mb || n < 2 || !w || !h || n <= mb * 1000000 / 4 / w / h) return 0;
    FILE *p = f ? fopen(f, "re") : 0;
    int ok = 0;
    while (p && !ok && fscanf(p, "%llu %llu %llu", &a, &b, &c) == 3) ok = a == n && b == w && c == h;
    if (p) fclose(p);
    return !ok;
}

/* PNG: the frame count comes in a chunk libpng does not know and hands to WebKit. */
static png_user_chunk_ptr theirs;
static __thread png_infop info_now;

static int chunk(png_structp png, png_unknown_chunkp c) {
    if (c->size == 8 && !memcmp(c->name, "acTL", 4) && info_now
        && too_large(png_get_uint_32(c->data), png_get_image_width(png, info_now), png_get_image_height(png, info_now))) return 1;
    return theirs(png, c);
}

void png_set_read_user_chunk_fn(png_structrp png, png_voidp p, png_user_chunk_ptr fn) {
    static void (*real)(png_structrp, png_voidp, png_user_chunk_ptr);
    if (!real) real = dlsym(RTLD_NEXT, "png_set_read_user_chunk_fn");
    if (fn) theirs = fn;
    real(png, p, fn ? chunk : fn);
}

void png_process_data(png_structrp png, png_inforp info, png_bytep b, size_t n) {
    static void (*real)(png_structrp, png_inforp, png_bytep, size_t);
    if (!real) real = dlsym(RTLD_NEXT, "png_process_data");
    info_now = info; /* WebKit leaves this call by longjmp when a file is bad: nothing to undo */
    real(png, info, b, n);
}

#if __has_include(<avif/avif.h>)
#include <avif/avif.h>
#define STR_(x) #x
#define STR(x) STR_(x)
#define LITE_AVIF STR(AVIF_VERSION_MAJOR) "." STR(AVIF_VERSION_MINOR) "." STR(AVIF_VERSION_PATCH)
avifResult avifDecoderParse(avifDecoder *d) {
    static avifResult (*real)(avifDecoder *);
    if (!real) real = dlsym(RTLD_NEXT, "avifDecoderParse");
    avifResult r = real(d);
    /* The record's layout is that of the library this was built with, or it is left alone. */
    if (r == AVIF_RESULT_OK && d->image && !strncmp(avifVersion(), LITE_AVIF, sizeof(LITE_AVIF) - 1) && too_large(d->imageCount, d->image->width, d->image->height)) d->imageCount = 1;
    return r;
}
#endif
