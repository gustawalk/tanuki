#pragma once
#include <gdk/gdk.h>

// Transparent insets in the centered square used by paint_sprite. Keep
// half-pixel offsets exact until the final conversion to monitor coordinates.
typedef struct {
    int left, right, top, bottom, units;
} SpriteInsets;

static SpriteInsets measure_sprite(GdkPixbuf *strip, int frames) {
    int width = gdk_pixbuf_get_width(strip) / frames;
    int height = gdk_pixbuf_get_height(strip);
    int side = MAX(width, height);
    int left = 0, right = width, top = 0, bottom = height;
    if (gdk_pixbuf_get_has_alpha(strip)) {
        // Union the frames once so a blinking eye or moving tail cannot
        // change the drag limits during playback.
        const guchar *pixels = gdk_pixbuf_read_pixels(strip);
        int stride = gdk_pixbuf_get_rowstride(strip);
        left = width;
        right = 0;
        for (int row = 0; row < height; ++row) {
            gboolean visible = FALSE;
            for (int f = 0; f < frames; ++f) {
                const guchar *alpha = pixels + row * stride + f * width * 4 + 3;
                for (int col = 0; col < width; ++col) {
                    if (!alpha[col * 4]) continue;
                    if (!right) top = row;
                    visible = TRUE;
                    left = MIN(left, col);
                    right = MAX(right, col + 1);
                }
            }
            if (visible) bottom = row + 1;
        }
        if (!right) return (SpriteInsets){.units = 1};
    }
    return (SpriteInsets){
        side - width + 2 * left, side - width + 2 * (width - right),
        side - height + 2 * top, side - height + 2 * (height - bottom), 2 * side
    };
}

static GdkRectangle sprite_bounds(SpriteInsets insets, int extent, gboolean flipped) {
    int left = insets.left * extent / insets.units;
    int right = insets.right * extent / insets.units;
    int top = insets.top * extent / insets.units;
    int bottom = insets.bottom * extent / insets.units;
    return (GdkRectangle){flipped ? right : left, top, extent - left - right, extent - top - bottom};
}

static void constrain_sprite(GdkRectangle bounds, int width, int height, int *left, int *top) {
    *left = CLAMP(*left, -bounds.x, MAX(0, width - bounds.width) - bounds.x);
    *top = CLAMP(*top, -bounds.y, MAX(0, height - bounds.height) - bounds.y);
}
