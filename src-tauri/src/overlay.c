#include <gtk/gtk.h>
#include <gtk-layer-shell.h>
#include <math.h>
#include "sprite_bounds.h"

typedef void (*Action)(int action, int x, int y, GdkMonitor *monitor);
typedef void (*Submit)(const char *text);
typedef int (*Complete)(const char *prefix, char *suggestion, size_t capacity);
enum { MOVE, SETTINGS, FLIP, GROW, SHRINK, HIDE, QUIT, REVIEW_APPROVAL };

static GtkWidget *surface, *menu, *fixed, *prompt, *entry, *suggestion_row;
enum { MAX_SUGGESTIONS = 5, SUGGESTION_LENGTH = 336 };
static GtkWidget *suggestion_buttons[MAX_SUGGESTIONS], *suggestion_labels[MAX_SUGGESTIONS],
    *suggestion_keys[MAX_SUGGESTIONS];
static char suggestions[MAX_SUGGESTIONS][SUGGESTION_LENGTH];
static int suggestion_count, suggestion_selected;
static GdkMonitor *output, *drag_output;
static GPtrArray *drag_windows;
static int drag_x, drag_y, drag_size;
static GdkPixbuf *sheet;
static char *message;
enum { BUBBLE_STANDARD, BUBBLE_AGENT_CONTEXT, BUBBLE_AGENT_REPLY,
       BUBBLE_MARKDOWN_AGENT_CONTEXT, BUBBLE_MARKDOWN_AGENT_REPLY, BUBBLE_APPROVAL };
static int message_style;
static Action action_callback;
static Submit submit_callback;
static Complete complete_callback;
static GdkRectangle entry_bounds, menu_bounds, bubble_bounds;
static int bubble_content_height, bubble_viewport_height, bubble_scroll;
static gboolean pointer_inside_surface;
static double pointer_x, pointer_y;
static guint dismiss_timeout;
static gboolean entry_focused, submitting, talk_mode;
static gchar *submitted_draft;
static const double idle_prompt_opacity = .5;
static const gint64 prompt_fade_us = 160 * 1000;
static guint prompt_tick;
static gint64 prompt_fade_started;
static double prompt_fade_from, prompt_fade_to;
static int size, x, y, frame, count, click_through;
static double grab_x, grab_y;
static gboolean dragging, moved, remap, pending_drop;

typedef struct {
    const char *surface, *text, *accent, *border, *raised, *hover, *selection;
} ThemeColors;

static const ThemeColors themes[] = {
    {"#202820", "#f0ead9", "#ecc486", "#5c7054", "#303c2e", "#394738", "#63543a"},
    {"#202a38", "#edf2fb", "#a5cdff", "#566c89", "#303e54", "#3a4a63", "#405d85"},
    {"#2c2432", "#fff0f5", "#f2b9c8", "#775b78", "#403348", "#4c3a55", "#6a475b"},
    {"#fff8e9", "#382c22", "#86501f", "#a58a6c", "#f3e5ce", "#eddbc1", "#efd3a4"},
};
static GtkCssProvider *theme_style;
static GdkRGBA bubble_background, bubble_border, bubble_text, bubble_accent;

void tanuki_overlay_set_theme(int theme) {
    const ThemeColors *colors = &themes[theme];
    gdk_rgba_parse(&bubble_background, colors->surface);
    gdk_rgba_parse(&bubble_border, colors->border);
    gdk_rgba_parse(&bubble_text, colors->text);
    gdk_rgba_parse(&bubble_accent, colors->accent);
    gchar *css = g_strdup_printf(
        ".tanuki-quick { background-color: %s; border: 1px solid %s;"
        " border-radius: 12px; padding: 3px; }"
        ".tanuki-quick-input { min-height: 32px; padding: 0 6px; }"
        ".tanuki-quick entry, .tanuki-quick entry:focus { background: none;"
        " color: %s; caret-color: %s; border: none; box-shadow: none;"
        " min-height: 24px; padding: 1px 4px; font-family: monospace; }"
        ".tanuki-quick entry selection { background-color: %s; color: %s; }"
        ".tanuki-quick-mark { color: %s; font-weight: bold; font-size: 22px; }"
        ".tanuki-suggestion { background: %s; border: 1px solid %s;"
        " border-radius: 8px; color: %s; min-height: 18px;"
        " padding: 1px 7px; font-family: monospace; box-shadow: none; }"
        ".tanuki-suggestion:hover, .tanuki-suggestion-selected { background: %s; }"
        ".tanuki-suggestion-arrow { color: %s; }"
        ".tanuki-suggestion-key { background: %s; border: 1px solid %s;"
        " border-radius: 4px; padding: 0 5px; color: %s; font-size: 11px; }"
        ".tanuki-menu { background: %s; border: 1px solid %s;"
        " border-radius: 12px; padding: 6px; color: %s; }"
        ".tanuki-menu button { background: transparent; border: 0; box-shadow: none;"
        " padding: 7px 10px; border-radius: 6px; color: inherit; }"
        ".tanuki-menu button:hover { background: %s; color: %s; }"
        ".tanuki-menu separator { background-color: %s; margin: 4px 6px; }",
        colors->surface, colors->border, colors->text, colors->accent,
        colors->selection, colors->text, colors->accent, colors->raised, colors->border,
        colors->text, colors->hover, colors->accent, colors->surface, colors->border, colors->accent,
        colors->surface, colors->border, colors->text, colors->hover, colors->accent, colors->border);
    gtk_css_provider_load_from_data(theme_style, css, -1, NULL);
    g_free(css);
    gtk_widget_queue_draw(surface);
}

static gboolean flip_sprite;
static SpriteInsets insets = {.units = 1};
static gboolean bounds_changed;

static GdkRectangle pet_bounds(void) {
    GdkRectangle rect = sprite_bounds(insets, size, flip_sprite);
    rect.x += x;
    rect.y += y;
    return rect;
}

static void paint_sprite(cairo_t *cr, int left, int top, int extent) {
    if (!sheet) return;
    int width = gdk_pixbuf_get_width(sheet) / count;
    int height = gdk_pixbuf_get_height(sheet);
    double scale = (double)extent / MAX(width, height);
    double sprite_x = left + (extent - width * scale) / 2;
    double sprite_y = top + (extent - height * scale) / 2;
    cairo_save(cr);
    cairo_rectangle(cr, sprite_x, sprite_y, width * scale, height * scale);
    cairo_clip(cr);
    cairo_translate(cr, sprite_x, sprite_y);
    if (flip_sprite) cairo_translate(cr, width * scale, 0);
    cairo_scale(cr, flip_sprite ? -scale : scale, scale);
    gdk_cairo_set_source_pixbuf(cr, sheet, -width * frame, 0);
    cairo_pattern_set_filter(cairo_get_source(cr), MAX(width, height) <= 64 ? CAIRO_FILTER_NEAREST : CAIRO_FILTER_GOOD);
    cairo_paint(cr);
    cairo_restore(cr);
}

static void clear_surface(cairo_t *cr) {
    cairo_save(cr);
    cairo_set_operator(cr, CAIRO_OPERATOR_SOURCE);
    cairo_set_source_rgba(cr, 0, 0, 0, 0);
    cairo_paint(cr);
    cairo_restore(cr);
}

static void apply_input(void);

static gboolean contains_point(GdkRectangle bounds, double px, double py) {
    return px >= bounds.x && px < bounds.x + bounds.width &&
        py >= bounds.y && py < bounds.y + bounds.height;
}

static gboolean over_pet(double px, double py) {
    return contains_point(pet_bounds(), px, py);
}

static void set_bubble_bounds(GdkRectangle bounds) {
    if (gdk_rectangle_equal(&bubble_bounds, &bounds)) return;
    bubble_bounds = bounds;
    apply_input();
}

int tanuki_overlay_holding_balloon(void) {
    return !click_through && !pending_drop && !(dragging && moved) &&
        pointer_inside_surface && (over_pet(pointer_x, pointer_y) ||
        contains_point(bubble_bounds, pointer_x, pointer_y));
}

static gboolean paint(GtkWidget *widget, cairo_t *cr, gpointer data) {
    clear_surface(cr);
    GdkRectangle bounds = {0};
    if (pending_drop || (dragging && moved)) {
        if (!pending_drop && drag_output == output) paint_sprite(cr, drag_x, drag_y, drag_size);
        set_bubble_bounds(bounds);
        return FALSE;
    }
    paint_sprite(cr, x, y, size);
    const char *text = message;
    if (text && *text) {
        GdkRectangle pet = pet_bounds();
        GtkAllocation rect;
        gtk_widget_get_allocation(widget, &rect);
        gboolean address = g_str_has_prefix(text, "CEP ");
        int style = message_style;
        int width = MIN(address ? 304 : 248, rect.width - 12);
        if (width < 42) {
            set_bubble_bounds(bounds);
            return FALSE;
        }
        int left = CLAMP(pet.x + (pet.width - width) / 2, 6, rect.width - width - 6);
        PangoLayout *layout = gtk_widget_create_pango_layout(widget, text);
        PangoFontDescription *font = pango_font_description_from_string("Sans Medium 10");
        pango_layout_set_font_description(layout, font);
        pango_font_description_free(font);
        pango_layout_set_width(layout, (width - 40) * PANGO_SCALE);
        pango_layout_set_wrap(layout, PANGO_WRAP_WORD_CHAR);
        if (style == BUBBLE_MARKDOWN_AGENT_CONTEXT || style == BUBBLE_MARKDOWN_AGENT_REPLY) {
            PangoAttrList *attributes;
            char *plain;
            if (pango_parse_markup(text, -1, 0, &attributes, &plain, NULL, NULL)) {
                pango_layout_set_text(layout, plain, -1);
                pango_layout_set_attributes(layout, attributes);
                pango_attr_list_unref(attributes);
                g_free(plain);
                text = pango_layout_get_text(layout);
            }
        }
        const char *detail = strchr(text, '\n');
        if (detail) {
            PangoAttrList *markup_styles = pango_layout_get_attributes(layout);
            PangoAttrList *styles = markup_styles ? pango_attr_list_copy(markup_styles) : pango_attr_list_new();
            PangoAttribute *title = pango_attr_foreground_new(65535 * bubble_accent.red,
                65535 * bubble_accent.green, 65535 * bubble_accent.blue);
            title->end_index = detail - text;
            pango_attr_list_insert(styles, title);
            if (style == BUBBLE_AGENT_CONTEXT || style == BUBBLE_MARKDOWN_AGENT_CONTEXT) {
                const char *reply = strchr(detail + 1, '\n');
                guint from = detail + 1 - text;
                guint to = reply ? (guint)(reply - text) : (guint)strlen(text);
                const double prominence = 0.72;
                PangoAttribute *context = pango_attr_foreground_new(
                    65535 * (bubble_text.red * prominence + bubble_background.red * (1 - prominence)),
                    65535 * (bubble_text.green * prominence + bubble_background.green * (1 - prominence)),
                    65535 * (bubble_text.blue * prominence + bubble_background.blue * (1 - prominence)));
                context->start_index = from;
                context->end_index = to;
                pango_attr_list_insert(styles, context);
                PangoAttribute *context_size = pango_attr_size_new(9 * PANGO_SCALE);
                context_size->start_index = from;
                context_size->end_index = to;
                pango_attr_list_insert(styles, context_size);
                pango_layout_set_spacing(layout, 3 * PANGO_SCALE);
            } else if (!address && style == BUBBLE_STANDARD) {
                PangoAttribute *value = pango_attr_family_new("Monospace");
                value->start_index = detail - text + 1;
                pango_attr_list_insert(styles, value);
            }
            pango_layout_set_attributes(layout, styles);
            pango_attr_list_unref(styles);
        }
        int height;
        pango_layout_get_pixel_size(layout, NULL, &height);
        bubble_content_height = height;
        int body = MIN(height + 22, 190);
        bubble_viewport_height = body - 22;
        bubble_scroll = CLAMP(bubble_scroll, 0, MAX(0, bubble_content_height - bubble_viewport_height));
        int above = pet.y - body - 12;
        int below = pet.y + pet.height + 12;
        gboolean on_top = above >= 4;
        if (gtk_widget_get_visible(prompt) && entry_bounds.y < pet.y &&
            below + body <= rect.height - 4)
            on_top = FALSE;
        int top = on_top ? above : below;
        if (gtk_widget_get_visible(prompt)) {
            if (on_top && entry_bounds.y < pet.y) top = entry_bounds.y - body - 8;
            else if (!on_top && entry_bounds.y >= pet.y) top = entry_bounds.y + entry_bounds.height + 8;
        }
        top = CLAMP(top, 4, MAX(4, rect.height - body - 4));
        bounds = (GdkRectangle){left, top, width, body};
        double radius = 10;
        double right = left + width - 0.5;
        double bottom = top + body - 0.5;
        double tail = CLAMP(pet.x + pet.width / 2, left + 19, left + width - 19);
        double left_edge = left + 0.5;
        double top_edge = top + 0.5;
        cairo_new_sub_path(cr);
        cairo_arc(cr, right - radius, top_edge + radius, radius, -G_PI_2, 0);
        cairo_arc(cr, right - radius, bottom - radius, radius, 0, G_PI_2);
        if (on_top && bottom + 7 < pet.y) {
            cairo_line_to(cr, tail + 6, bottom);
            cairo_line_to(cr, tail, bottom + 7);
            cairo_line_to(cr, tail - 6, bottom);
        }
        cairo_arc(cr, left_edge + radius, bottom - radius, radius, G_PI_2, G_PI);
        cairo_arc(cr, left_edge + radius, top_edge + radius, radius, G_PI, 3 * G_PI_2);
        if (!on_top && top_edge - 7 > pet.y + pet.height) {
            cairo_line_to(cr, tail - 6, top_edge);
            cairo_line_to(cr, tail, top_edge - 7);
            cairo_line_to(cr, tail + 6, top_edge);
        }
        cairo_close_path(cr);
        cairo_set_source_rgba(cr, bubble_background.red, bubble_background.green, bubble_background.blue, .97);
        cairo_fill_preserve(cr);
        cairo_set_line_width(cr, 1);
        gdk_cairo_set_source_rgba(cr, &bubble_border);
        cairo_stroke(cr);
        gdk_cairo_set_source_rgba(cr, &bubble_text);
        cairo_save(cr);
        cairo_rectangle(cr, left + 12, top + 8, width - 24, bubble_viewport_height + 6);
        cairo_clip(cr);
        cairo_move_to(cr, left + 14, top + 11 - bubble_scroll);
        pango_cairo_show_layout(cr, layout);
        cairo_restore(cr);
        if (bubble_content_height > bubble_viewport_height) {
            double track_x = left + width - 7;
            double track_y = top + 8;
            double track_h = bubble_viewport_height + 6;
            double thumb_h = MAX(16.0, track_h * (double)bubble_viewport_height / bubble_content_height);
            double thumb_y = track_y + (track_h - thumb_h) * bubble_scroll /
                MAX(1, bubble_content_height - bubble_viewport_height);
            gdk_cairo_set_source_rgba(cr, &bubble_border);
            cairo_set_line_width(cr, 2);
            cairo_move_to(cr, track_x, track_y);
            cairo_line_to(cr, track_x, track_y + track_h);
            cairo_stroke(cr);
            gdk_cairo_set_source_rgba(cr, &bubble_accent);
            cairo_set_line_width(cr, 3);
            cairo_move_to(cr, track_x, thumb_y);
            cairo_line_to(cr, track_x, thumb_y + thumb_h);
            cairo_stroke(cr);
        }
        g_object_unref(layout);
    }
    set_bubble_bounds(bounds);
    return FALSE;
}

static gboolean scroll_bubble(GtkWidget *widget, GdkEventScroll *event, gpointer data) {
    if (!contains_point(bubble_bounds, event->x, event->y) ||
        bubble_content_height <= bubble_viewport_height) return FALSE;
    int step = event->direction == GDK_SCROLL_UP ? -36 :
        event->direction == GDK_SCROLL_DOWN ? 36 : 0;
    if (event->direction == GDK_SCROLL_SMOOTH) step = (int)round(event->delta_y * 36);
    if (!step) return FALSE;
    bubble_scroll = CLAMP(bubble_scroll + step, 0,
        MAX(0, bubble_content_height - bubble_viewport_height));
    gtk_widget_queue_draw(surface);
    return TRUE;
}

static void apply_input(void) {
    if (dragging && !click_through) {
        // Keep receiving pointer events after it leaves the pet's original bounds.
        gtk_widget_input_shape_combine_region(surface, NULL);
        return;
    }
    cairo_region_t *input = cairo_region_create();
    if (!click_through && !pending_drop) {
        GdkRectangle bounds = pet_bounds();
        cairo_region_union_rectangle(input, &bounds);
        if (bubble_bounds.width > 0) cairo_region_union_rectangle(input, &bubble_bounds);
        if (gtk_widget_get_visible(prompt) || gtk_widget_get_visible(menu)) {
            GdkRectangle panel = gtk_widget_get_visible(menu) ? menu_bounds : entry_bounds;
            cairo_region_union_rectangle(input, &panel);
            int edge = panel.y < bounds.y ? bounds.y : bounds.y + bounds.height;
            int panel_edge = panel.y < bounds.y ? panel.y + panel.height : panel.y;
            cairo_rectangle_int_t bridge = {bounds.x, MIN(edge, panel_edge), bounds.width, abs(edge - panel_edge)};
            cairo_region_union_rectangle(input, &bridge);
        }
    }
    gtk_widget_input_shape_combine_region(surface, input);
    cairo_region_destroy(input);
}

static void cancel_dismiss(void) {
    if (dismiss_timeout) {
        g_source_remove(dismiss_timeout);
        dismiss_timeout = 0;
    }
}

static void stop_prompt_fade(void) {
    if (prompt_tick) {
        gtk_widget_remove_tick_callback(prompt, prompt_tick);
        prompt_tick = 0;
    }
}

static gboolean tick_prompt_fade(GtkWidget *widget, GdkFrameClock *clock, gpointer data) {
    double elapsed = gdk_frame_clock_get_frame_time(clock) - prompt_fade_started;
    double progress = CLAMP(elapsed / prompt_fade_us, 0., 1.);
    if (progress >= 1.) {
        gtk_widget_set_opacity(widget, prompt_fade_to);
        prompt_tick = 0;
        return G_SOURCE_REMOVE;
    }
    double eased = progress * progress * (3. - 2. * progress);
    gtk_widget_set_opacity(widget, prompt_fade_from + (prompt_fade_to - prompt_fade_from) * eased);
    return G_SOURCE_CONTINUE;
}

static void fade_prompt_to(double opacity) {
    if (prompt_tick && prompt_fade_to == opacity) return;
    stop_prompt_fade();

    double current = gtk_widget_get_opacity(prompt);
    if (fabs(current - opacity) < 1. / 255.) {
        gtk_widget_set_opacity(prompt, opacity);
        return;
    }

    gboolean animations;
    g_object_get(gtk_widget_get_settings(prompt), "gtk-enable-animations", &animations, NULL);
    GdkFrameClock *clock = gtk_widget_get_frame_clock(prompt);
    if (!animations || !clock) {
        gtk_widget_set_opacity(prompt, opacity);
        return;
    }

    prompt_fade_from = current;
    prompt_fade_to = opacity;
    prompt_fade_started = gdk_frame_clock_get_frame_time(clock);
    prompt_tick = gtk_widget_add_tick_callback(prompt, tick_prompt_fade, NULL, NULL);
}

static double prompt_opacity(void) {
    if (gtk_entry_get_text_length(GTK_ENTRY(entry)) > 0 ||
        (pointer_inside_surface && contains_point(entry_bounds, pointer_x, pointer_y)))
        return 1;
    return idle_prompt_opacity;
}

static void close_entry(gboolean clear) {
    if (clear) {
        g_clear_pointer(&submitted_draft, g_free);
        gtk_entry_set_text(GTK_ENTRY(entry), "");
    }
    stop_prompt_fade();
    cancel_dismiss();
    entry_focused = FALSE;
    if (!gtk_widget_get_visible(prompt)) return;
    gtk_widget_hide(prompt);
    gtk_window_set_focus(GTK_WINDOW(surface), NULL);
    gtk_layer_set_keyboard_mode(GTK_WINDOW(surface), GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
    apply_input();
    gtk_widget_queue_draw(surface);
}

static void close_menu(void) {
    cancel_dismiss();
    if (!gtk_widget_get_visible(menu)) return;
    gtk_widget_hide(menu);
    gtk_window_set_focus(GTK_WINDOW(surface), NULL);
    gtk_layer_set_keyboard_mode(GTK_WINDOW(surface), GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
    apply_input();
}

static void open_menu(double pointer_x) {
    close_entry(FALSE);
    GtkAllocation allocation;
    gtk_widget_get_allocation(surface, &allocation);
    GtkRequisition minimum, preferred;
    gtk_widget_show(menu);
    gtk_widget_get_preferred_size(menu, &minimum, &preferred);
    int width = MAX(176, preferred.width);
    int height = preferred.height;
    int left = CLAMP((int)pointer_x - width / 2, 0, MAX(0, allocation.width - width));
    GdkRectangle pet = pet_bounds();
    int below = pet.y + pet.height + 4;
    int top = below + height <= allocation.height ? below : MAX(0, pet.y - height - 4);
    menu_bounds = (GdkRectangle){left, top, width, height};
    gtk_widget_set_size_request(menu, width, height);
    gtk_fixed_move(GTK_FIXED(fixed), menu, left, top);
    gtk_layer_set_keyboard_mode(GTK_WINDOW(surface), GTK_LAYER_SHELL_KEYBOARD_MODE_ON_DEMAND);
    apply_input();
}

static gboolean position_entry(void) {
    GtkAllocation allocation;
    gtk_widget_get_allocation(surface, &allocation);
    int height = 42 + suggestion_count * 24;
    int width = MIN(280, allocation.width - 12);
    if (width < 100 || allocation.height < height) return FALSE;
    GdkRectangle pet = pet_bounds();
    int left = CLAMP(pet.x + (pet.width - width) / 2, 6, allocation.width - width - 6);
    int bottom = pet.y + pet.height;
    int top = bottom + 42 + MAX_SUGGESTIONS * 24 + 4 <= allocation.height ? bottom + 4 : pet.y - height - 4;
    top = CLAMP(top, 0, allocation.height - height);
    GdkRectangle next = {left, top, width, height};
    if (!gdk_rectangle_equal(&next, &entry_bounds)) {
        entry_bounds = next;
        gtk_widget_set_size_request(prompt, width, height);
        gtk_fixed_move(GTK_FIXED(fixed), prompt, left, top);
    }
    return TRUE;
}

static void show_entry(double pointer_x, double pointer_y) {
    if (submitting || click_through || dragging || gtk_widget_get_visible(menu) || !over_pet(pointer_x, pointer_y))
        return;
    if (gtk_widget_get_visible(prompt) || !position_entry()) return;
    action_callback(-3, x, y, NULL);
    gtk_widget_set_opacity(prompt, 0);
    gtk_widget_show(prompt);
    fade_prompt_to(prompt_opacity());
    gtk_entry_grab_focus_without_selecting(GTK_ENTRY(entry));
    gtk_layer_set_keyboard_mode(GTK_WINDOW(surface), GTK_LAYER_SHELL_KEYBOARD_MODE_ON_DEMAND);
    apply_input();
    gtk_widget_queue_draw(surface);
}

static gboolean dismiss_entry(gpointer data) {
    dismiss_timeout = 0;
    if (gtk_widget_get_visible(menu)) close_menu();
    else close_entry(FALSE);
    return G_SOURCE_REMOVE;
}

static void defer_dismiss(void) {
    if (dismiss_timeout || (submitting && gtk_widget_get_visible(prompt))) return;
    if (gtk_widget_get_visible(prompt)) fade_prompt_to(0);
    dismiss_timeout = g_timeout_add(230, dismiss_entry, NULL);
}

static gboolean surface_point(GdkWindow *window, double *px, double *py) {
    GdkWindow *parent = gtk_widget_get_window(surface);
    while (window && window != parent) {
        gdk_window_coords_to_parent(window, *px, *py, px, py);
        window = gdk_window_get_parent(window);
    }
    return window != NULL;
}

static void track_hover(GdkWindow *window, double px, double py) {
    if (dragging || pending_drop || !surface_point(window, &px, &py)) return;
    pointer_inside_surface = TRUE;
    pointer_x = px;
    pointer_y = py;
    if (gtk_widget_get_visible(menu)) {
        cancel_dismiss();
        return;
    }
    gboolean visible = gtk_widget_get_visible(prompt);
    if (visible && contains_point(entry_bounds, px, py)) {
        fade_prompt_to(1);
        cancel_dismiss();
    } else if (over_pet(px, py)) {
        show_entry(px, py);
        fade_prompt_to(prompt_opacity());
        cancel_dismiss();
    } else if (visible) {
        defer_dismiss();
    }
}

static gboolean enter_area(GtkWidget *widget, GdkEventCrossing *event, gpointer data) {
    if (event->mode == GDK_CROSSING_NORMAL) track_hover(event->window, event->x, event->y);
    return FALSE;
}

static gboolean leave_area(GtkWidget *widget, GdkEventCrossing *event, gpointer data) {
    if (!dragging && event->mode == GDK_CROSSING_NORMAL && event->detail != GDK_NOTIFY_INFERIOR) {
        if (widget == surface) {
            pointer_inside_surface = FALSE;
        }
        if (gtk_widget_get_visible(prompt) || gtk_widget_get_visible(menu)) defer_dismiss();
    }
    return FALSE;
}

static gboolean focus_entry(GtkWidget *widget, GdkEventFocus *event, gpointer data) {
    if (event->in) {
        entry_focused = gtk_widget_get_visible(prompt);
    } else if (entry_focused) {
        close_entry(FALSE);
    }
    return FALSE;
}

static void entry_changed(GtkEditable *editable, gpointer data);

static void submit_entry(GtkEntry *field, gpointer data) {
    if (submitting) return;
    gchar *text = g_strdup(gtk_entry_get_text(field));
    g_strstrip(text);
    if (*text) {
        submitting = TRUE;
        gtk_editable_set_editable(GTK_EDITABLE(field), FALSE);
        cancel_dismiss();
        if (talk_mode && *text != '/') {
            submitted_draft = g_strdup(gtk_entry_get_text(field));
            gtk_entry_set_text(field, "");
        } else {
            entry_changed(GTK_EDITABLE(field), NULL);
        }
        submit_callback(text);
    }
    g_free(text);
}

static void select_suggestion(int index) {
    suggestion_selected = index;
    for (int i = 0; i < suggestion_count; i++) {
        GtkStyleContext *style = gtk_widget_get_style_context(suggestion_buttons[i]);
        if (i == index) gtk_style_context_add_class(style, "tanuki-suggestion-selected");
        else gtk_style_context_remove_class(style, "tanuki-suggestion-selected");
        gtk_widget_set_visible(suggestion_keys[i], i == index);
    }
}

static void entry_changed(GtkEditable *editable, gpointer data) {
    const char *text = gtk_entry_get_text(GTK_ENTRY(entry));
    char choices[MAX_SUGGESTIONS * SUGGESTION_LENGTH];
    suggestion_count = 0;
    if (!submitting && complete_callback(text, choices, sizeof choices)) {
        char *remaining = choices;
        while (remaining && suggestion_count < MAX_SUGGESTIONS) {
            char *next = strchr(remaining, '\n');
            if (next) *next++ = '\0';
            g_strlcpy(suggestions[suggestion_count], remaining, SUGGESTION_LENGTH);
            gtk_label_set_text(GTK_LABEL(suggestion_labels[suggestion_count]), remaining);
            suggestion_count++;
            remaining = next;
        }
    }
    for (int i = 0; i < MAX_SUGGESTIONS; i++)
        gtk_widget_set_visible(suggestion_buttons[i], i < suggestion_count);
    select_suggestion(0);
    gtk_widget_set_visible(suggestion_row, suggestion_count > 0);
    if (gtk_widget_get_visible(prompt)) {
        position_entry();
        if (!dismiss_timeout) fade_prompt_to(prompt_opacity());
        apply_input();
        gtk_widget_queue_draw(surface);
    }
}

void tanuki_overlay_set_talk_mode(int enabled) {
    talk_mode = enabled;
    gtk_entry_set_placeholder_text(GTK_ENTRY(entry), enabled
        ? "Talk to the Assistant or type /command" : "Type a command");
    entry_changed(GTK_EDITABLE(entry), NULL);
}

static void accept_suggestion(void) {
    if (submitting || suggestion_count == 0) return;
    const char *text = gtk_entry_get_text(GTK_ENTRY(entry));
    gchar *completion = g_strdup_printf("%s%s ", *text == '/' ? "/" : "", suggestions[suggestion_selected]);
    gtk_entry_set_text(GTK_ENTRY(entry), completion);
    gtk_editable_set_position(GTK_EDITABLE(entry), -1);
    g_free(completion);
}

static void suggestion_clicked(GtkButton *button, gpointer data) {
    select_suggestion(GPOINTER_TO_INT(data));
    accept_suggestion();
    gtk_entry_grab_focus_without_selecting(GTK_ENTRY(entry));
}

static gboolean entry_key(GtkWidget *widget, GdkEventKey *event, gpointer data) {
    switch (event->keyval) {
    case GDK_KEY_Return:
    case GDK_KEY_KP_Enter:
        submit_entry(GTK_ENTRY(widget), NULL);
        return TRUE;
    case GDK_KEY_Up:
    case GDK_KEY_Down:
        if (!suggestion_count) return FALSE;
        select_suggestion((suggestion_selected + suggestion_count +
            (event->keyval == GDK_KEY_Down ? 1 : -1)) % suggestion_count);
        return TRUE;
    case GDK_KEY_Tab:
        if (!(event->state & (GDK_SHIFT_MASK | GDK_CONTROL_MASK | GDK_MOD1_MASK)))
            accept_suggestion();
        return TRUE;
    case GDK_KEY_Escape:
        close_entry(TRUE);
        return TRUE;
    default:
        return FALSE;
    }
}

void tanuki_overlay_command_finished(int succeeded) {
    submitting = FALSE;
    gtk_editable_set_editable(GTK_EDITABLE(entry), TRUE);
    if (succeeded) {
        gtk_entry_set_text(GTK_ENTRY(entry), "");
    } else {
        if (submitted_draft)
            gtk_entry_set_text(GTK_ENTRY(entry), submitted_draft);
        else
            entry_changed(GTK_EDITABLE(entry), NULL);
        if (gtk_widget_get_visible(prompt))
            gtk_editable_select_region(GTK_EDITABLE(entry), 0, -1);
    }
    g_clear_pointer(&submitted_draft, g_free);
    gtk_widget_queue_draw(surface);
}

static void menu_action(GtkButton *item, gpointer data) {
    close_menu();
    action_callback(GPOINTER_TO_INT(data), x, y, NULL);
}

static gboolean menu_key(GtkWidget *widget, GdkEventKey *event, gpointer data) {
    if (event->keyval != GDK_KEY_Escape || !gtk_widget_get_visible(menu)) return FALSE;
    close_menu();
    return TRUE;
}

static GtkWidget *new_layer(const char *name) {
    GtkWidget *window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    gtk_window_set_decorated(GTK_WINDOW(window), FALSE);
    gtk_widget_set_app_paintable(window, TRUE);
    GdkVisual *visual = gdk_screen_get_rgba_visual(gtk_widget_get_screen(window));
    if (visual) gtk_widget_set_visual(window, visual);
    gtk_layer_init_for_window(GTK_WINDOW(window));
    gtk_layer_set_namespace(GTK_WINDOW(window), name);
    gtk_layer_set_layer(GTK_WINDOW(window), GTK_LAYER_SHELL_LAYER_OVERLAY);
    gtk_layer_set_keyboard_mode(GTK_WINDOW(window), GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
    gtk_layer_set_exclusive_zone(GTK_WINDOW(window), -1);
    for (int i = 0; i < GTK_LAYER_SHELL_EDGE_ENTRY_NUMBER; i++)
        gtk_layer_set_anchor(GTK_WINDOW(window), i, TRUE);
    return window;
}

static GtkWidget *window_on(GdkMonitor *monitor) {
    if (monitor == output) return surface;
    for (guint i = 0; drag_windows && i < drag_windows->len; i++) {
        GtkWidget *window = g_ptr_array_index(drag_windows, i);
        if (gtk_layer_get_monitor(GTK_WINDOW(window)) == monitor) return window;
    }
    return NULL;
}

static gboolean paint_drag(GtkWidget *widget, cairo_t *cr, gpointer data) {
    clear_surface(cr);
    if (dragging && drag_output == data) paint_sprite(cr, drag_x, drag_y, drag_size);
    return FALSE;
}

static gboolean destroy_drag_windows(gpointer windows) {
    g_ptr_array_unref(windows);
    return G_SOURCE_REMOVE;
}

static void end_drag(gboolean react) {
    if (!dragging) return;
    dragging = FALSE;
    if (moved) {
        close_entry(FALSE);
        gtk_widget_set_opacity(prompt, idle_prompt_opacity);
        pending_drop = drag_output != output;
        if (!pending_drop) {
            x = drag_x;
            y = drag_y;
        }
        action_callback(MOVE, drag_x, drag_y, drag_output);
    } else if (react) {
        action_callback(-1, x, y, NULL);
    }
    if (drag_windows) {
        for (guint i = 0; i < drag_windows->len; i++)
            gtk_widget_hide(g_ptr_array_index(drag_windows, i));
        // Release can be running on one of the temporary widgets.
        g_idle_add(destroy_drag_windows, g_steal_pointer(&drag_windows));
    }
    drag_output = NULL;
    apply_input();
    gtk_widget_queue_draw(surface);
}

static void move_pet(GdkMonitor *event_output, double pointer_x, double pointer_y) {
    GdkRectangle origin;
    gdk_monitor_get_geometry(event_output, &origin);
    double global_x = origin.x + pointer_x;
    double global_y = origin.y + pointer_y;
    GdkMonitor *monitor = gdk_display_get_monitor_at_point(gdk_monitor_get_display(event_output),
                                                          floor(global_x), floor(global_y));
    GdkRectangle bounds;
    // Keep a drop inside a connected output when the pointer crosses a gap.
    if (!monitor || !window_on(monitor)) monitor = event_output;
    gdk_monitor_get_geometry(monitor, &bounds);
    if (global_x < bounds.x || global_x >= bounds.x + bounds.width ||
        global_y < bounds.y || global_y >= bounds.y + bounds.height) {
        monitor = event_output;
        bounds = origin;
    }
    int extent = MIN(size, MIN(bounds.width, bounds.height));
    int next_x = (int)round(global_x - bounds.x - grab_x);
    int next_y = (int)round(global_y - bounds.y - grab_y);
    constrain_sprite(sprite_bounds(insets, extent, flip_sprite), bounds.width, bounds.height, &next_x, &next_y);
    if (!moved && monitor == output && abs(next_x - x) + abs(next_y - y) < 4) return;
    if (!moved) {
        moved = TRUE;
        stop_prompt_fade();
        gtk_widget_set_opacity(prompt, 0);
        gtk_widget_queue_draw(surface);
    }
    if (monitor == drag_output && next_x == drag_x && next_y == drag_y) return;
    GtkWidget *previous = window_on(drag_output);
    if (previous) gtk_widget_queue_draw_area(previous, drag_x, drag_y, drag_size, drag_size);
    drag_output = monitor;
    drag_x = next_x;
    drag_y = next_y;
    drag_size = extent;
    GtkWidget *next = window_on(monitor);
    if (next) gtk_widget_queue_draw_area(next, drag_x, drag_y, drag_size, drag_size);
}

static gboolean motion(GtkWidget *widget, GdkEventMotion *event, gpointer data) {
    if (!dragging) {
        if (widget == surface) track_hover(event->window, event->x, event->y);
        return FALSE;
    }
    if (event->window != gtk_widget_get_window(widget)) return TRUE;
    GdkMonitor *monitor = widget == surface ? output : data;
    move_pet(monitor, event->x, event->y);
    if (!(event->state & GDK_BUTTON1_MASK)) end_drag(FALSE);
    return TRUE;
}

static gboolean release(GtkWidget *widget, GdkEventButton *event, gpointer data) {
    if (!dragging || event->button != 1) return FALSE;
    if (event->window == gtk_widget_get_window(widget)) {
        pointer_inside_surface = widget == surface;
        pointer_x = event->x;
        pointer_y = event->y;
        move_pet(widget == surface ? output : data, event->x, event->y);
    }
    end_drag(TRUE);
    return TRUE;
}

static gboolean drag_enter(GtkWidget *widget, GdkEventCrossing *event, gpointer data) {
    if (dragging && (event->state & GDK_BUTTON1_MASK))
        move_pet(data, event->x, event->y);
    return FALSE;
}

static gboolean drag_window_closed(GtkWidget *widget, GdkEvent *event, gpointer data) {
    end_drag(FALSE);
    return TRUE;
}

static void begin_drag(void) {
    GdkDisplay *display = gtk_widget_get_display(surface);
    drag_windows = g_ptr_array_new_with_free_func((GDestroyNotify)gtk_widget_destroy);
    for (int i = 0; i < gdk_display_get_n_monitors(display); i++) {
        GdkMonitor *monitor = gdk_display_get_monitor(display, i);
        if (monitor == output) continue;
        GtkWidget *window = new_layer("tanuki-drag");
        gtk_layer_set_monitor(GTK_WINDOW(window), monitor);
        g_object_set_data_full(G_OBJECT(window), "drag-monitor", g_object_ref(monitor), g_object_unref);
        gtk_widget_add_events(window, GDK_ENTER_NOTIFY_MASK | GDK_POINTER_MOTION_MASK | GDK_BUTTON_RELEASE_MASK);
        g_signal_connect(window, "draw", G_CALLBACK(paint_drag), monitor);
        g_signal_connect(window, "enter-notify-event", G_CALLBACK(drag_enter), monitor);
        g_signal_connect(window, "motion-notify-event", G_CALLBACK(motion), monitor);
        g_signal_connect(window, "button-release-event", G_CALLBACK(release), monitor);
        g_signal_connect(window, "delete-event", G_CALLBACK(drag_window_closed), NULL);
#ifdef TANUKI_LAYER_RESPECT_CLOSE
        gtk_layer_set_respect_close(GTK_WINDOW(window), TRUE);
#endif
        g_ptr_array_add(drag_windows, window);
        gtk_widget_show(window);
    }
}

static gboolean press(GtkWidget *widget, GdkEventButton *event, gpointer data) {
    if (dragging) return TRUE;
    if (click_through || event->type != GDK_BUTTON_PRESS ||
        event->window != gtk_widget_get_window(surface)) return FALSE;
    if (event->button == 1 && message_style == BUBBLE_APPROVAL &&
        contains_point(bubble_bounds, event->x, event->y)) {
        action_callback(REVIEW_APPROVAL, x, y, NULL);
        return TRUE;
    }
    if (!over_pet(event->x, event->y)) return FALSE;
    if (event->button == 3) {
        if (gtk_widget_get_visible(menu)) close_menu();
        else open_menu(event->x);
        return TRUE;
    }
    if (event->button != 1) return FALSE;
    close_menu();
    grab_x = event->x - x;
    grab_y = event->y - y;
    dragging = TRUE;
    moved = FALSE;
    drag_output = output;
    drag_x = x;
    drag_y = y;
    drag_size = size;
    cancel_dismiss();
    apply_input();
    gtk_widget_queue_draw(surface);
    begin_drag();
    action_callback(-2, x, y, NULL);
    return TRUE;
}

static gboolean grab_broken(GtkWidget *widget, GdkEventGrabBroken *event, gpointer data) {
    if (!event->keyboard) end_drag(FALSE);
    return FALSE;
}

static gboolean layer_closed(GtkWidget *widget, GdkEvent *event, gpointer data) {
    end_drag(FALSE);
    remap = TRUE;
    return TRUE;
}

static void mapped(GtkWidget *widget, gpointer data) {
    apply_input();
}

static void size_allocated(GtkWidget *widget, GdkRectangle *allocation, gpointer data) {
    if (!gtk_widget_get_visible(prompt)) return;
    GdkRectangle previous = entry_bounds;
    if (!position_entry()) close_entry(FALSE);
    else if (!gdk_rectangle_equal(&previous, &entry_bounds)) apply_input();
}

int tanuki_overlay_init(Action callback, Submit submit, Complete complete) {
    if (!gtk_layer_is_supported()) return 0;
    action_callback = callback;
    submit_callback = submit;
    complete_callback = complete;
    surface = new_layer("tanuki");
    fixed = gtk_fixed_new();
    gtk_container_add(GTK_CONTAINER(surface), fixed);
    gtk_widget_show(fixed);
    prompt = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    GtkWidget *input_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    gtk_style_context_add_class(gtk_widget_get_style_context(input_row), "tanuki-quick-input");
    gtk_box_pack_start(GTK_BOX(prompt), input_row, FALSE, FALSE, 0);
    gtk_widget_show(input_row);
    gtk_style_context_add_class(gtk_widget_get_style_context(prompt), "tanuki-quick");
    GtkWidget *mark = gtk_label_new("›");
    gtk_style_context_add_class(gtk_widget_get_style_context(mark), "tanuki-quick-mark");
    gtk_box_pack_start(GTK_BOX(input_row), mark, FALSE, FALSE, 0);
    gtk_widget_show(mark);
    entry = gtk_entry_new();
    gtk_entry_set_width_chars(GTK_ENTRY(entry), 9);
    gtk_entry_set_max_length(GTK_ENTRY(entry), 4096);
    gtk_entry_set_placeholder_text(GTK_ENTRY(entry), "Type a command");
    gtk_box_pack_start(GTK_BOX(input_row), entry, TRUE, TRUE, 0);
    gtk_widget_show(entry);
    suggestion_row = gtk_box_new(GTK_ORIENTATION_VERTICAL, 2);
    gtk_box_pack_start(GTK_BOX(prompt), suggestion_row, FALSE, FALSE, 0);
    for (int i = 0; i < MAX_SUGGESTIONS; i++) {
        GtkWidget *button = gtk_button_new();
        suggestion_buttons[i] = button;
        gtk_widget_set_focus_on_click(button, FALSE);
        gtk_style_context_add_class(gtk_widget_get_style_context(button), "tanuki-suggestion");
        GtkWidget *content = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 7);
        GtkWidget *arrow = gtk_label_new("↳");
        gtk_style_context_add_class(gtk_widget_get_style_context(arrow), "tanuki-suggestion-arrow");
        gtk_box_pack_start(GTK_BOX(content), arrow, FALSE, FALSE, 0);
        GtkWidget *label = gtk_label_new(NULL);
        suggestion_labels[i] = label;
        gtk_label_set_xalign(GTK_LABEL(label), 0);
        gtk_label_set_ellipsize(GTK_LABEL(label), PANGO_ELLIPSIZE_END);
        gtk_label_set_max_width_chars(GTK_LABEL(label), 27);
        gtk_box_pack_start(GTK_BOX(content), label, TRUE, TRUE, 0);
        GtkWidget *keycap = gtk_label_new("Tab");
        suggestion_keys[i] = keycap;
        gtk_style_context_add_class(gtk_widget_get_style_context(keycap), "tanuki-suggestion-key");
        gtk_box_pack_end(GTK_BOX(content), keycap, FALSE, FALSE, 0);
        gtk_container_add(GTK_CONTAINER(button), content);
        gtk_widget_show_all(content);
        gtk_box_pack_start(GTK_BOX(suggestion_row), button, FALSE, FALSE, 0);
        gtk_widget_add_events(button, GDK_ENTER_NOTIFY_MASK | GDK_LEAVE_NOTIFY_MASK);
        g_signal_connect(button, "enter-notify-event", G_CALLBACK(enter_area), NULL);
        g_signal_connect(button, "leave-notify-event", G_CALLBACK(leave_area), NULL);
        g_signal_connect(button, "clicked", G_CALLBACK(suggestion_clicked), GINT_TO_POINTER(i));
    }
    gtk_fixed_put(GTK_FIXED(fixed), prompt, 0, 0);
    theme_style = gtk_css_provider_new();
    gtk_style_context_add_provider_for_screen(gtk_widget_get_screen(surface),
        GTK_STYLE_PROVIDER(theme_style), GTK_STYLE_PROVIDER_PRIORITY_APPLICATION);
    tanuki_overlay_set_theme(0);
    gtk_widget_add_events(surface, GDK_BUTTON_PRESS_MASK | GDK_BUTTON_RELEASE_MASK |
        GDK_POINTER_MOTION_MASK | GDK_ENTER_NOTIFY_MASK | GDK_LEAVE_NOTIFY_MASK |
        GDK_FOCUS_CHANGE_MASK | GDK_SCROLL_MASK | GDK_SMOOTH_SCROLL_MASK);
    gtk_widget_add_events(entry, GDK_ENTER_NOTIFY_MASK | GDK_LEAVE_NOTIFY_MASK);
    g_signal_connect(surface, "enter-notify-event", G_CALLBACK(enter_area), NULL);
    g_signal_connect(surface, "leave-notify-event", G_CALLBACK(leave_area), NULL);
    g_signal_connect(surface, "focus-in-event", G_CALLBACK(focus_entry), NULL);
    g_signal_connect(surface, "focus-out-event", G_CALLBACK(focus_entry), NULL);
    g_signal_connect(entry, "enter-notify-event", G_CALLBACK(enter_area), NULL);
    g_signal_connect(entry, "leave-notify-event", G_CALLBACK(leave_area), NULL);
    g_signal_connect(entry, "key-press-event", G_CALLBACK(entry_key), NULL);
    g_signal_connect(entry, "activate", G_CALLBACK(submit_entry), NULL);
    g_signal_connect(entry, "changed", G_CALLBACK(entry_changed), NULL);
    entry_changed(GTK_EDITABLE(entry), NULL);
    g_signal_connect(surface, "draw", G_CALLBACK(paint), NULL);
    g_signal_connect(surface, "scroll-event", G_CALLBACK(scroll_bubble), NULL);
    g_signal_connect(surface, "delete-event", G_CALLBACK(layer_closed), NULL);
#ifdef TANUKI_LAYER_RESPECT_CLOSE
    gtk_layer_set_respect_close(GTK_WINDOW(surface), TRUE);
#endif
    // Mapping creates the compositor surface, including after a hide or monitor change.
    g_signal_connect_after(surface, "map", G_CALLBACK(mapped), NULL);
    g_signal_connect(surface, "size-allocate", G_CALLBACK(size_allocated), NULL);
    g_signal_connect(surface, "button-press-event", G_CALLBACK(press), NULL);
    g_signal_connect(surface, "motion-notify-event", G_CALLBACK(motion), NULL);
    g_signal_connect(surface, "button-release-event", G_CALLBACK(release), NULL);
    g_signal_connect(surface, "grab-broken-event", G_CALLBACK(grab_broken), NULL);
    g_signal_connect(surface, "key-press-event", G_CALLBACK(menu_key), NULL);
    menu = gtk_box_new(GTK_ORIENTATION_VERTICAL, 1);
    gtk_style_context_add_class(gtk_widget_get_style_context(menu), "tanuki-menu");
    gtk_fixed_put(GTK_FIXED(fixed), menu, 0, 0);
    const char *labels[] = {"Settings", "Flip sprite", "Increase size (+0.1×)", "Decrease size (−0.1×)", "Hide pet", "Quit Tanuki"};
    const char *icons[] = {"emblem-system-symbolic",
        "object-flip-horizontal-symbolic", "zoom-in-symbolic", "zoom-out-symbolic", "view-conceal-symbolic", "application-exit-symbolic"};
    for (int i = SETTINGS; i <= QUIT; i++) {
        if (i == QUIT)
            gtk_box_pack_start(GTK_BOX(menu), gtk_separator_new(GTK_ORIENTATION_HORIZONTAL), FALSE, FALSE, 0);
        GtkWidget *item = gtk_button_new();
        GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 9);
        GtkWidget *icon = gtk_image_new_from_icon_name(icons[i - SETTINGS], GTK_ICON_SIZE_MENU);
        gtk_box_pack_start(GTK_BOX(row), icon, FALSE, FALSE, 0);
        gtk_box_pack_start(GTK_BOX(row), gtk_label_new(labels[i - SETTINGS]), FALSE, FALSE, 0);
        gtk_container_add(GTK_CONTAINER(item), row);
        g_signal_connect(item, "clicked", G_CALLBACK(menu_action), GINT_TO_POINTER(i));
        gtk_box_pack_start(GTK_BOX(menu), item, FALSE, FALSE, 0);
    }
    gtk_widget_show_all(menu);
    gtk_widget_hide(menu);
    return 1;
}

// Normalize all sheets to a shared coordinate system before taking their union.
void tanuki_overlay_reset_bounds(void) {
    insets = (SpriteInsets){2048, 2048, 2048, 2048, 2048};
    bounds_changed = TRUE;
}

void tanuki_overlay_include_bounds(const unsigned char *bytes, size_t length, int frames) {
    GInputStream *stream = g_memory_input_stream_new_from_data(bytes, length, NULL);
    GdkPixbuf *pixbuf = gdk_pixbuf_new_from_stream(stream, NULL, NULL);
    g_object_unref(stream);
    if (!pixbuf) {
        insets = (SpriteInsets){.units = 2048};
        return;
    }
    SpriteInsets next = measure_sprite(pixbuf, frames);
    g_object_unref(pixbuf);
    insets.left = MIN(insets.left, next.left * 2048 / next.units);
    insets.right = MIN(insets.right, next.right * 2048 / next.units);
    insets.top = MIN(insets.top, next.top * 2048 / next.units);
    insets.bottom = MIN(insets.bottom, next.bottom * 2048 / next.units);
}

void tanuki_overlay_sheet(const unsigned char *bytes, size_t length, int frames, int width, int height, int extent) {
    if (!surface) return;
    GInputStream *stream = g_memory_input_stream_new_from_data(bytes, length, NULL);
    int target = MIN(MAX(width, height), MAX(extent * gtk_widget_get_scale_factor(surface), 1));
    int frame_width = MAX(1, (int)round((double)width * target / MAX(width, height)));
    int frame_height = MAX(1, (int)round((double)height * target / MAX(width, height)));
    GdkPixbuf *next = gdk_pixbuf_new_from_stream_at_scale(
        stream, frame_width * frames, frame_height, FALSE, NULL, NULL);
    g_object_unref(stream);
    if (!next) return;
    g_clear_object(&sheet);
    sheet = next;
    count = frames;
    bounds_changed = TRUE;
    frame = 0;
    gtk_widget_queue_draw_area(surface, x, y, size, size);
}

void tanuki_overlay_update(GdkMonitor *monitor, int left, int top, int extent,
                           int transparent, int visible, int index, int flipped, const char *bubble, int bubble_style) {
    if (!surface) return;
    gboolean redraw = pending_drop || bounds_changed || flip_sprite != flipped;
    flip_sprite = flipped;
    if (dragging) {
        GdkDisplay *display = gtk_widget_get_display(surface);
        GdkDevice *pointer = gdk_seat_get_pointer(gdk_display_get_default_seat(display));
        GdkWindow *window = gtk_widget_get_window(surface);
        GdkModifierType state = 0;
        if (pointer && window) gdk_window_get_device_position(window, pointer, NULL, NULL, &state);
        if (!(state & GDK_BUTTON1_MASK)) end_drag(FALSE);
    }
    pending_drop = FALSE;
    if (!visible) {
        pointer_inside_surface = FALSE;
        if (!gtk_widget_get_visible(surface)) return;
        end_drag(FALSE);
        close_entry(FALSE);
        close_menu();
        gtk_widget_hide(surface);
        return;
    }
    if (output != monitor || remap) {
        pointer_inside_surface = FALSE;
        set_bubble_bounds((GdkRectangle){0});
        end_drag(FALSE);
        close_entry(FALSE);
        close_menu();
        gtk_widget_hide(surface);
        if (gtk_widget_get_realized(surface)) gtk_widget_unrealize(surface);
        remap = FALSE;
        g_set_object(&output, monitor);
        gtk_layer_set_monitor(GTK_WINDOW(surface), monitor);
    }
    GdkRectangle screen;
    gdk_monitor_get_geometry(monitor, &screen);
    constrain_sprite(sprite_bounds(insets, extent, flip_sprite), screen.width, screen.height, &left, &top);
    bounds_changed = FALSE;
    if (redraw || (!dragging && (x != left || y != top)) || size != extent || click_through != transparent) {
        if (!dragging) { x = left; y = top; }
        size = extent;
        click_through = transparent;
        if (transparent) {
            end_drag(FALSE);
            close_entry(FALSE);
            close_menu();
        }
        if (gtk_widget_get_visible(prompt) && !position_entry()) close_entry(FALSE);
        apply_input();
        redraw = TRUE;
    }
    if (g_strcmp0(message, bubble) || message_style != bubble_style) {
        bubble_scroll = 0;
        message_style = bubble_style;
        g_free(message);
        message = g_strdup(bubble);
        redraw = TRUE;
    }
    gtk_widget_show(surface);
    if (redraw) gtk_widget_queue_draw(surface);
    else if (frame != index && !dragging) gtk_widget_queue_draw_area(surface, x, y, size, size);
    if (dragging && moved && frame != index) {
        GtkWidget *window = window_on(drag_output);
        if (window) gtk_widget_queue_draw_area(window, drag_x, drag_y, drag_size, drag_size);
    }
    frame = index;
}
