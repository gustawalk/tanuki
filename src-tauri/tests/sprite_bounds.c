// cc tests/sprite_bounds.c $(pkg-config --cflags --libs gdk-3.0) -o /tmp/sprite_bounds && /tmp/sprite_bounds
#include "../src/sprite_bounds.h"

static void check_edges(GdkRectangle ink) {
    int x = -1000, y = -1000;
    constrain_sprite(ink, 1920, 1080, &x, &y);
    g_assert_cmpint(x + ink.x, ==, 0);
    g_assert_cmpint(y + ink.y, ==, 0);
    x = y = 2000;
    constrain_sprite(ink, 1920, 1080, &x, &y);
    g_assert_cmpint(x + ink.x + ink.width, ==, 1920);
    g_assert_cmpint(y + ink.y + ink.height, ==, 1080);
}

int main(void) {
    // Two 8x4 frames with different extents, including a near-transparent edge.
    GdkPixbuf *strip = gdk_pixbuf_new(GDK_COLORSPACE_RGB, TRUE, 8, 16, 4);
    gdk_pixbuf_fill(strip, 0);
    SpriteInsets empty = measure_sprite(strip, 2);
    g_assert_cmpint(sprite_bounds(empty, 128, FALSE).width, ==, 128);
    guchar *bytes = gdk_pixbuf_get_pixels(strip);
    int stride = gdk_pixbuf_get_rowstride(strip);
    bytes[stride + 4 * 2 + 3] = 255;
    bytes[2 * stride + 4 * (8 + 6) + 3] = 1;
    SpriteInsets insets = measure_sprite(strip, 2);
    GdkRectangle normal = sprite_bounds(insets, 640, FALSE);
    GdkRectangle flipped = sprite_bounds(insets, 640, TRUE);
    g_assert_cmpint(normal.x, ==, 160);
    g_assert_cmpint(normal.y, ==, 240);
    g_assert_cmpint(normal.width, ==, 400);
    g_assert_cmpint(normal.height, ==, 160);
    g_assert_cmpint(flipped.x, ==, 80);
    g_assert_cmpint(flipped.width, ==, normal.width);
    check_edges(normal);
    check_edges(flipped);
    GdkRectangle small = sprite_bounds(insets, 51, TRUE);
    g_assert_cmpint(small.x, ==, 6);
    g_assert_cmpint(small.width, ==, 33);
    check_edges(small);
    g_object_unref(strip);

    GdkPixbuf *opaque = gdk_pixbuf_new(GDK_COLORSPACE_RGB, FALSE, 8, 4, 8);
    GdkRectangle tall = sprite_bounds(measure_sprite(opaque, 1), 128, FALSE);
    g_assert_cmpint(tall.x, ==, 32);
    g_assert_cmpint(tall.width, ==, 64);
    g_assert_cmpint(tall.height, ==, 128);
    g_object_unref(opaque);
    return 0;
}
