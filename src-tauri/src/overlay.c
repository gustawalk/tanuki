#include <gtk/gtk.h>
#include <gdk/gdkx.h>
#include <gtk-layer-shell.h>
#include <math.h>
#include "sprite_bounds.h"

typedef void (*Action)(int action, int x, int y, GdkMonitor *monitor);
typedef void (*Submit)(const char *text, const char *const *images, size_t count);
typedef int (*Complete)(const char *prefix, char *suggestion, size_t capacity);
enum { MOVE, SETTINGS, FLIP, GROW, SHRINK, HIDE, QUIT, APPROVE = 8, DENY, NEXT_APPROVAL = 11, CONVERSATION };

static GtkWidget *chat_status, *approval_panel, *approval_view, *approval_buttons;
static GtkWidget *approve_button, *deny_button, *next_approval_button, *conversation_item, *conversation_label;
static int approval_token;
static gchar *approval_review;

static GtkWidget *surface, *menu, *positioner, *prompt, *entry, *suggestion_row;
static GtkWidget *reply_scroll, *reply_label;
enum { MAX_SUGGESTIONS = 5, SUGGESTION_LENGTH = 336 };
static GtkWidget *suggestion_buttons[MAX_SUGGESTIONS], *suggestion_labels[MAX_SUGGESTIONS],
    *suggestion_keys[MAX_SUGGESTIONS];
static char suggestions[MAX_SUGGESTIONS][SUGGESTION_LENGTH];
static int suggestion_count, suggestion_selected;
static GdkMonitor *output, *drag_output;
static GPtrArray *drag_windows;
static gboolean layer_shell;
static gint64 last_raise;
static Window previous_x11_focus;
static int drag_x, drag_y, drag_size;
static GdkPixbuf *sheet;
static char *message;
enum { BUBBLE_STANDARD, BUBBLE_AGENT_CONTEXT, BUBBLE_AGENT_REPLY,
       BUBBLE_MARKDOWN_AGENT_CONTEXT, BUBBLE_MARKDOWN_AGENT_REPLY, BUBBLE_APPROVAL,
       BUBBLE_ASSISTANT_REPLY };
static int message_style;
static Action action_callback;
static Submit submit_callback;
static Complete complete_callback;
static GdkRectangle entry_bounds, menu_bounds, bubble_bounds, reply_bounds;
static int bubble_content_height, bubble_viewport_height, bubble_scroll;
static gboolean pointer_inside_surface;
static double pointer_x, pointer_y;
static guint dismiss_timeout, caret_scroll_idle;
static gboolean entry_focused, submitting, talk_mode;
static gchar *submitted_draft, *history_draft;
static GPtrArray *history;
static GtkWidget *entry_scroll, *entry_placeholder;
static GtkTextBuffer *submitted_buffer;
static gboolean resizing_prompt;
static int resize_width, resize_height;
static double resize_x, resize_y;
static guint history_index, draft_generation;
enum { PROMPT_MARGIN = 6, PROMPT_MIN_WIDTH = 160, PROMPT_MAX_WIDTH = 560 };
static int prompt_width = 280, prompt_height = 32;

static GtkTextBuffer *entry_buffer(void) {
    return gtk_text_view_get_buffer(GTK_TEXT_VIEW(entry));
}

static gchar *entry_text(void) {
    GtkTextIter start, end;
    GtkTextBuffer *buffer = entry_buffer();
    gtk_text_buffer_get_bounds(buffer, &start, &end);
    return gtk_text_buffer_get_text(buffer, &start, &end, FALSE);
}

static const char *anchor_image(GtkTextChildAnchor *anchor) {
    return anchor ? g_object_get_data(G_OBJECT(anchor), "tanuki-image") : NULL;
}

static gchar *prompt_text(GtkTextBuffer *buffer, GPtrArray *images) {
    GtkTextIter cursor, end, start;
    gtk_text_buffer_get_bounds(buffer, &cursor, &end);
    start = cursor;
    GString *text = g_string_new(NULL);
    while (gtk_text_iter_compare(&cursor, &end) < 0) {
        const char *image = anchor_image(gtk_text_iter_get_child_anchor(&cursor));
        if (image) {
            gchar *part = gtk_text_buffer_get_text(buffer, &start, &cursor, FALSE);
            g_string_append(text, part);
            g_free(part);
            g_ptr_array_add(images, (gpointer)image);
            g_string_append_printf(text, "[Image #%u]", images->len);
        }
        gtk_text_iter_forward_char(&cursor);
        if (image) start = cursor;
    }
    gchar *part = gtk_text_buffer_get_text(buffer, &start, &end, FALSE);
    g_string_append(text, part);
    g_free(part);
    return g_string_free(text, FALSE);
}

static guint update_image_labels(void) {
    GtkTextIter cursor, end;
    guint index = 0;
    gtk_text_buffer_get_bounds(entry_buffer(), &cursor, &end);
    while (gtk_text_iter_compare(&cursor, &end) < 0) {
        GtkTextChildAnchor *anchor = gtk_text_iter_get_child_anchor(&cursor);
        if (anchor_image(anchor)) {
            GList *widgets = gtk_text_child_anchor_get_widgets(anchor);
            GtkWidget *label = widgets ? widgets->data : gtk_label_new(NULL);
            gchar *text = g_strdup_printf("[Image #%u]", ++index);
            gtk_label_set_text(GTK_LABEL(label), text);
            g_free(text);
            if (!widgets) {
                gtk_style_context_add_class(gtk_widget_get_style_context(label), "tanuki-image-mark");
                // GTK places an anchored widget's bottom on the text baseline.
                GtkTextTagTable *tags = gtk_text_buffer_get_tag_table(entry_buffer());
                GtkTextTag *alignment = gtk_text_tag_table_lookup(tags, "tanuki-image-alignment");
                if (!alignment) {
                    PangoContext *context = gtk_widget_get_pango_context(entry);
                    PangoFontMetrics *metrics = pango_context_get_metrics(context, NULL, NULL);
                    alignment = gtk_text_buffer_create_tag(entry_buffer(), "tanuki-image-alignment",
                        "rise", -pango_font_metrics_get_descent(metrics), NULL);
                    pango_font_metrics_unref(metrics);
                }
                GtkTextIter after = cursor;
                gtk_text_iter_forward_char(&after);
                gtk_text_buffer_apply_tag(entry_buffer(), alignment, &cursor, &after);
                gtk_text_view_add_child_at_anchor(GTK_TEXT_VIEW(entry), label, anchor);
                gtk_widget_show(label);
            }
            g_list_free(widgets);
        }
        gtk_text_iter_forward_char(&cursor);
    }
    return index;
}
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
        "@define-color tanuki_approval_surface %s;"
        "@define-color tanuki_approval_text %s;"
        "@define-color tanuki_approval_accent %s;"
        "@define-color tanuki_approval_border %s;"
        "@define-color tanuki_approval_raised %s;"
        "@define-color tanuki_approval_hover %s;"
        ".tanuki-quick { background-color: %s; border: 1px solid %s;"
        " border-radius: 12px; padding: 3px; }"
        ".tanuki-quick-input { min-height: 32px; padding: 0 6px; }"
        ".tanuki-approval button { min-width: 0; padding: 2px 5px; border-radius: 7px;"
        " background-image: none; box-shadow: none; text-shadow: none;"
        " background-color: @tanuki_approval_raised; color: @tanuki_approval_text;"
        " border: 1px solid @tanuki_approval_border; }"
        ".tanuki-approval button.tanuki-approval-next { background-color: @tanuki_approval_surface; }"
        ".tanuki-approval button:hover, .tanuki-approval button:active {"
        " background-color: @tanuki_approval_hover; }"
        ".tanuki-approval button.tanuki-approval-approve {"
        " background-color: @tanuki_approval_accent; color: @tanuki_approval_surface;"
        " border-color: @tanuki_approval_accent; font-weight: bold; }"
        ".tanuki-approval button.tanuki-approval-approve:hover,"
        " .tanuki-approval button.tanuki-approval-approve:active {"
        " background-color: mix(@tanuki_approval_accent, @tanuki_approval_text, 0.18); }"
        ".tanuki-approval button:focus {"
        " outline: 2px solid @tanuki_approval_accent; outline-offset: -4px; }"
        ".tanuki-approval button.tanuki-approval-approve:focus { outline-color: @tanuki_approval_surface; }"
        ".tanuki-approval button:disabled, .tanuki-approval button.tanuki-approval-approve:disabled {"
        " background-color: @tanuki_approval_surface; border-color: @tanuki_approval_border;"
        " color: mix(@tanuki_approval_text, @tanuki_approval_surface, 0.32); outline-style: none; }"
        ".tanuki-quick textview, .tanuki-quick textview text { background-color: transparent;"
        " color: %s; caret-color: %s; font-family: monospace; }"
        ".tanuki-quick textview selection { background-color: %s; color: %s; }"
        ".tanuki-composer-scroll > scrollbar.vertical, .tanuki-composer-scroll > scrollbar.vertical trough {"
        " min-width: 0; padding: 0; margin: 0; border: 0; box-shadow: none; background: transparent; }"
        ".tanuki-composer-scroll > scrollbar.vertical slider {"
        " min-width: 3px; min-height: 10px; margin: 0 1px; border: 0; border-radius: 2px;"
        " box-shadow: none; background: %s; }"
        ".tanuki-composer-scroll > scrollbar.vertical slider:hover,"
        " .tanuki-composer-scroll > scrollbar.vertical slider:active { background: %s; }"
        ".tanuki-image-mark { color: inherit; font-family: monospace; }"
        ".tanuki-input-placeholder { opacity: 0.62; font-family: monospace; }"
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
        ".tanuki-menu separator { background-color: %s; margin: 4px 6px; }"
        ".tanuki-reply { color: %s; font: 500 10pt Sans; }"
        ".tanuki-reply selection { background-color: %s; color: %s; }",
        colors->surface, colors->text, colors->accent, colors->border, colors->raised, colors->hover,
        colors->surface, colors->border, colors->text, colors->accent,
        colors->selection, colors->text, colors->border, colors->accent,
        colors->accent, colors->raised, colors->border,
        colors->text, colors->hover, colors->accent, colors->surface, colors->border, colors->accent,
        colors->surface, colors->border, colors->text, colors->hover, colors->accent, colors->border,
        colors->text, colors->selection, colors->text);
    gtk_css_provider_load_from_data(theme_style, css, -1, NULL);
    g_free(css);
    gtk_widget_queue_draw(surface);
}

static gboolean flip_sprite;
static SpriteInsets insets = {.units = 1};
static gboolean bounds_changed;

static GdkRectangle pet_bounds_at(int left, int top, int extent) {
    GdkRectangle rect = sprite_bounds(insets, extent, flip_sprite);
    rect.x += left;
    rect.y += top;
    return rect;
}

static GdkRectangle pet_bounds(void) {
    return pet_bounds_at(x, y, size);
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
static void update_keyboard_mode(void);

static gboolean contains_point(GdkRectangle bounds, double px, double py) {
    return px >= bounds.x && px < bounds.x + bounds.width &&
        py >= bounds.y && py < bounds.y + bounds.height;
}

static gboolean over_pet(double px, double py) {
    return contains_point(pet_bounds(), px, py);
}

static void set_bubble_bounds(GdkRectangle bounds) {
    gboolean show_reply = message_style == BUBBLE_ASSISTANT_REPLY && !click_through && bounds.width > 0;
    GdkRectangle text_bounds = {bounds.x + 14, bounds.y + 11, bounds.width - 40, bounds.height - 22};
    if (show_reply && !gdk_rectangle_equal(&text_bounds, &reply_bounds)) {
        reply_bounds = text_bounds;
        gtk_widget_queue_allocate(positioner);
    }
    if (show_reply != gtk_widget_get_visible(reply_scroll)) {
        gtk_widget_set_visible(reply_scroll, show_reply);
        update_keyboard_mode();
    }
    if (gdk_rectangle_equal(&bubble_bounds, &bounds)) return;
    bubble_bounds = bounds;
    apply_input();
}

int tanuki_overlay_holding_balloon(void) {
    return !click_through && !pending_drop && !(dragging && moved) &&
        pointer_inside_surface && (over_pet(pointer_x, pointer_y) ||
        contains_point(bubble_bounds, pointer_x, pointer_y));
}

static PangoLayout *bubble_layout(GtkWidget *widget, const char *text, int width, int style, gboolean address) {
    PangoLayout *layout = gtk_widget_create_pango_layout(widget, text);
    PangoFontDescription *font = pango_font_description_from_string("Sans Medium 10");
    pango_layout_set_font_description(layout, font);
    pango_font_description_free(font);
    pango_layout_set_width(layout, (width - 40) * PANGO_SCALE);
    pango_layout_set_wrap(layout, PANGO_WRAP_WORD_CHAR);
    if (style == BUBBLE_MARKDOWN_AGENT_CONTEXT || style == BUBBLE_MARKDOWN_AGENT_REPLY ||
        style == BUBBLE_ASSISTANT_REPLY) {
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
    if (detail && style != BUBBLE_ASSISTANT_REPLY) {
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
    return layout;
}

static gboolean paint(GtkWidget *widget, cairo_t *cr, gpointer data) {
    clear_surface(cr);
    GdkRectangle bounds = {0};
    gboolean in_motion = dragging && moved;
    if (pending_drop || (in_motion && drag_output != output)) {
        set_bubble_bounds(bounds);
        return FALSE;
    }
    if (in_motion) paint_sprite(cr, drag_x, drag_y, drag_size);
    else paint_sprite(cr, x, y, size);
    const char *text = message;
    if (text && *text && (!in_motion || message_style == BUBBLE_APPROVAL)) {
        GdkRectangle pet = in_motion ? pet_bounds_at(drag_x, drag_y, drag_size) : pet_bounds();
        GtkAllocation rect;
        gtk_widget_get_allocation(widget, &rect);
        int style = message_style;
        gboolean address = style != BUBBLE_ASSISTANT_REPLY && g_str_has_prefix(text, "CEP ");
        int width = MIN(address ? 304 : 248, rect.width - 12);
        if (width < 42) {
            set_bubble_bounds(bounds);
            return FALSE;
        }
        int left = CLAMP(pet.x + (pet.width - width) / 2, 6, rect.width - width - 6);
        int height;
        PangoLayout *layout = NULL;
        if (style == BUBBLE_ASSISTANT_REPLY && !click_through) {
            gtk_widget_get_preferred_height_for_width(reply_label, width - 40, NULL, &height);
        } else {
            layout = bubble_layout(widget, text, width, style, address);
            pango_layout_get_pixel_size(layout, NULL, &height);
        }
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
        if (layout) {
            gdk_cairo_set_source_rgba(cr, &bubble_text);
            cairo_save(cr);
            cairo_rectangle(cr, left + 12, top + 8, width - 24, bubble_viewport_height + 6);
            cairo_clip(cr);
            cairo_move_to(cr, left + 14, top + 11 - bubble_scroll);
            pango_cairo_show_layout(cr, layout);
            cairo_restore(cr);
        }
        if (layout && bubble_content_height > bubble_viewport_height) {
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
        g_clear_object(&layout);
    }
    set_bubble_bounds(bounds);
    return FALSE;
}

static gboolean scroll_bubble(GtkWidget *widget, GdkEventScroll *event, gpointer data) {
    if (gtk_widget_get_visible(reply_scroll) || !contains_point(bubble_bounds, event->x, event->y) ||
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
    if ((dragging || resizing_prompt) && !click_through) {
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
    if (resizing_prompt || gtk_widget_get_visible(approval_panel)
        || gtk_text_buffer_get_char_count(entry_buffer()) > 0 ||
        (pointer_inside_surface && contains_point(entry_bounds, pointer_x, pointer_y)))
        return 1;
    return idle_prompt_opacity;
}

static void set_keyboard_mode(GtkWidget *window, GtkLayerShellKeyboardMode mode) {
    if (layer_shell) {
        gtk_layer_set_keyboard_mode(GTK_WINDOW(window), mode);
    } else if (mode == GTK_LAYER_SHELL_KEYBOARD_MODE_NONE && previous_x11_focus != None) {
        GdkDisplay *display = gtk_widget_get_display(window);
        Display *xdisplay = gdk_x11_display_get_xdisplay(display);
        GdkWindow *native = gtk_widget_get_window(window);
        Window focused;
        int revert;
        XGetInputFocus(xdisplay, &focused, &revert);
        if (native && focused == gdk_x11_window_get_xid(native)) {
            gdk_x11_display_error_trap_push(display);
            XSetInputFocus(xdisplay, previous_x11_focus, RevertToPointerRoot, CurrentTime);
            gdk_x11_display_error_trap_pop_ignored(display);
        }
        previous_x11_focus = None;
    }
}

static void update_keyboard_mode(void) {
    gboolean interactive = !click_through && (gtk_widget_get_visible(prompt) ||
        gtk_widget_get_visible(menu) || gtk_widget_get_visible(reply_scroll));
    set_keyboard_mode(surface, interactive ? GTK_LAYER_SHELL_KEYBOARD_MODE_ON_DEMAND :
        GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
}

static gboolean focus_x11_editor(GtkWidget *widget, GdkEventButton *event, gpointer data) {
    if (!layer_shell && event->button == 1) {
        GdkDisplay *display = gtk_widget_get_display(surface);
        GdkWindow *native = gtk_widget_get_window(surface);
        Window focused;
        int revert;
        XGetInputFocus(gdk_x11_display_get_xdisplay(display), &focused, &revert);
        if (focused != gdk_x11_window_get_xid(native)) {
            previous_x11_focus = focused == None ? PointerRoot : focused;
            gdk_window_focus(native, event->time);
        }
    }
    return FALSE;
}

static gboolean focus_reply(GtkWidget *widget, GdkEventButton *event, gpointer data) {
    if (event->button == 1) cancel_dismiss();
    return focus_x11_editor(widget, event, data);
}

static void close_entry(gboolean clear) {
    if (clear) {
        g_clear_pointer(&submitted_draft, g_free);
        draft_generation++;
        g_clear_object(&submitted_buffer);
        gtk_text_buffer_set_text(entry_buffer(), "", 0);
    }
    resizing_prompt = FALSE;
    stop_prompt_fade();
    cancel_dismiss();
    entry_focused = FALSE;
    if (!gtk_widget_get_visible(prompt)) return;
    gtk_widget_hide(prompt);
    update_keyboard_mode();
    apply_input();
    gtk_widget_queue_draw(surface);
}

static void close_menu(void) {
    cancel_dismiss();
    if (!gtk_widget_get_visible(menu)) return;
    gtk_widget_hide(menu);
    update_keyboard_mode();
    apply_input();
}

static void open_menu(double pointer_x) {
    close_entry(FALSE);
    GtkAllocation allocation;
    gtk_widget_get_allocation(surface, &allocation);
    GtkRequisition minimum, preferred;
    gtk_widget_show(menu);
    gtk_widget_set_size_request(menu, -1, -1);
    gtk_widget_get_preferred_size(menu, &minimum, &preferred);
    int width = MAX(176, preferred.width);
    int height = preferred.height;
    int left = CLAMP((int)pointer_x - width / 2, 0, MAX(0, allocation.width - width));
    GdkRectangle pet = pet_bounds();
    int below = pet.y + pet.height + 4;
    int top = below + height <= allocation.height ? below : MAX(0, pet.y - height - 4);
    menu_bounds = (GdkRectangle){left, top, width, height};
    gtk_widget_queue_allocate(positioner);
    update_keyboard_mode();
    apply_input();
}

static int prompt_width_limit(int viewport_width) {
    return CLAMP(viewport_width - 2 * PROMPT_MARGIN, 0, PROMPT_MAX_WIDTH);
}

static GdkRectangle prompt_at_pet(GdkRectangle pet, int width, int height, GtkAllocation viewport) {
    int left = pet.x + (pet.width - width) / 2;
    int bottom = pet.y + pet.height;
    int top = bottom + height + 4 <= viewport.height ? bottom + 4 : pet.y - height - 4;
    return (GdkRectangle){
        CLAMP(left, PROMPT_MARGIN, MAX(PROMPT_MARGIN, viewport.width - width - PROMPT_MARGIN)),
        CLAMP(top, 0, MAX(0, viewport.height - height)), width, height
    };
}

static gboolean position_entry(void) {
    GtkAllocation allocation;
    gtk_widget_get_allocation(surface, &allocation);
    int width = MIN(prompt_width, prompt_width_limit(allocation.width));
    if (width < 100) return FALSE;
    int extra = 0;
    if (gtk_widget_get_visible(chat_status)) {
        int status_height;
        gtk_widget_get_preferred_height_for_width(chat_status, width - 20, NULL, &status_height);
        extra += status_height;
    }
    if (gtk_widget_get_visible(approval_panel)) {
        int review_height;
        gtk_widget_get_preferred_height(approval_panel, NULL, &review_height);
        extra += review_height;
    }
    PangoContext *context = gtk_widget_get_pango_context(entry);
    PangoFontMetrics *metrics = pango_context_get_metrics(context, NULL, NULL);
    int line_height = PANGO_PIXELS_CEIL(pango_font_metrics_get_ascent(metrics))
        + PANGO_PIXELS_CEIL(pango_font_metrics_get_descent(metrics));
    pango_font_metrics_unref(metrics);
    int editor_height = MAX(prompt_height, line_height + gtk_text_view_get_top_margin(GTK_TEXT_VIEW(entry))
        + gtk_text_view_get_bottom_margin(GTK_TEXT_VIEW(entry)));
    int height = MIN(editor_height + 16 + suggestion_count * 28 + extra, allocation.height);
    gtk_widget_set_size_request(entry_scroll, -1, editor_height);
    GdkRectangle pet = dragging && moved && drag_output == output
        ? pet_bounds_at(drag_x, drag_y, drag_size) : pet_bounds();
    GdkRectangle next = prompt_at_pet(pet, width, height, allocation);
    if (!gdk_rectangle_equal(&next, &entry_bounds)) {
        entry_bounds = next;
        gtk_widget_queue_allocate(positioner);
    }
    return TRUE;
}

static gboolean clip_editor(GtkWidget *widget, cairo_t *cr, gpointer data) {
    cairo_rectangle(cr, 0, 0, gtk_widget_get_allocated_width(widget),
        gtk_widget_get_allocated_height(widget));
    cairo_clip(cr);
    return FALSE;
}

static gboolean allocate_panel(GtkOverlay *overlay, GtkWidget *child, GdkRectangle *allocation, gpointer data) {
    if (child == reply_scroll || child == menu) {
        *allocation = child == reply_scroll ? reply_bounds : menu_bounds;
        return TRUE;
    }
    *allocation = entry_bounds;
    // Keep the real widget mapped for drawing it on the destination monitor during a drag.
    if (pending_drop || (dragging && moved && drag_output != output)) {
        allocation->x = -allocation->width;
        allocation->y = -allocation->height;
    }
    return TRUE;
}

static void open_entry(void) {
    if (click_through || dragging || gtk_widget_get_visible(menu)) return;
    if (gtk_widget_get_visible(prompt)) {
        cancel_dismiss();
        fade_prompt_to(1);
        gtk_widget_grab_focus(entry);
        return;
    }
    if (!position_entry()) return;
    action_callback(-3, x, y, NULL);
    gtk_widget_set_opacity(prompt, 0);
    gtk_widget_show(prompt);
    fade_prompt_to(prompt_opacity());
    gtk_widget_grab_focus(entry);
    update_keyboard_mode();
    apply_input();
    gtk_widget_queue_draw(surface);
}

static void show_entry(double pointer_x, double pointer_y) {
    if (!submitting && !gtk_widget_get_visible(prompt) && over_pet(pointer_x, pointer_y))
        open_entry();
}

void tanuki_overlay_set_conversation(int unread) {
    gchar *label = unread > 0 ? g_strdup_printf("Conversation (%d unread)", unread) : g_strdup("Conversation");
    gtk_label_set_text(GTK_LABEL(conversation_label), label);
    g_free(label);
}

void tanuki_overlay_set_chat_status(const char *status) {
    if (g_strcmp0(gtk_label_get_text(GTK_LABEL(chat_status)), status) == 0) return;
    gtk_label_set_text(GTK_LABEL(chat_status), status);
    gtk_widget_set_tooltip_text(chat_status, *status ? status : NULL);
    gtk_widget_set_visible(chat_status, *status != '\0');
    if (gtk_widget_get_visible(prompt)) {
        position_entry();
        apply_input();
        gtk_widget_queue_draw(surface);
    }
}

void tanuki_overlay_set_approval(int token, const char *review, int can_approve,
                                int has_next, int pending) {
    if (approval_token != token || g_strcmp0(approval_review, review)) {
        approval_token = token;
        g_free(approval_review);
        approval_review = g_strdup(review);
        gtk_text_buffer_set_text(gtk_text_view_get_buffer(GTK_TEXT_VIEW(approval_view)), review, -1);
    }
    gtk_widget_set_sensitive(approval_buttons, !pending);
    gtk_widget_set_visible(approve_button, can_approve);
    gboolean changed = gtk_widget_get_visible(approval_panel) != (token != 0)
        || gtk_widget_get_visible(next_approval_button) != has_next;
    gtk_widget_set_visible(next_approval_button, has_next);
    gtk_widget_set_visible(approval_panel, token != 0);
    if (changed && gtk_widget_get_visible(prompt)) {
        position_entry();
        apply_input();
        gtk_widget_queue_draw(surface);
    }
}

static void approval_clicked(GtkButton *button, gpointer data) {
    int choice = GPOINTER_TO_INT(data);
    if (!approval_token || !gtk_widget_is_sensitive(GTK_WIDGET(button))) return;
    cancel_dismiss();
    gtk_widget_set_sensitive(approval_buttons, FALSE);
    action_callback(choice, approval_token, 0, NULL);
}

static gboolean dismiss_entry(gpointer data) {
    dismiss_timeout = 0;
    if (gtk_widget_get_visible(menu)) close_menu();
    else close_entry(FALSE);
    return G_SOURCE_REMOVE;
}

static void defer_dismiss(void) {
    if (resizing_prompt || dismiss_timeout || (submitting && gtk_widget_get_visible(prompt))) return;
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
    if (dragging || resizing_prompt || pending_drop || !surface_point(window, &px, &py)) return;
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
    } else if (gtk_widget_has_focus(reply_label) && contains_point(bubble_bounds, px, py)) {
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
    } else if (entry_focused && !resizing_prompt && !dragging && !pending_drop) {
        close_entry(FALSE);
    }
    return FALSE;
}

static void entry_changed(GtkTextBuffer *buffer, gpointer data);

static gboolean follow_entry_caret(gpointer data) {
    caret_scroll_idle = 0;
    if (gtk_widget_get_mapped(entry))
        gtk_text_view_scroll_mark_onscreen(GTK_TEXT_VIEW(entry),
            gtk_text_buffer_get_insert(entry_buffer()));
    return G_SOURCE_REMOVE;
}

static void set_entry_buffer(GtkTextBuffer *buffer) {
    g_signal_handlers_disconnect_by_func(entry_buffer(), G_CALLBACK(entry_changed), NULL);
    gtk_text_view_set_buffer(GTK_TEXT_VIEW(entry), buffer);
    g_signal_connect(buffer, "changed", G_CALLBACK(entry_changed), NULL);
    entry_changed(buffer, NULL);
}

static void submit_entry(void) {
    if (submitting) return;
    GtkTextBuffer *buffer = entry_buffer();
    GPtrArray *images = g_ptr_array_new();
    gchar *text = prompt_text(buffer, images);
    g_strstrip(text);
    if (*text || images->len) {
        draft_generation++;
        submitting = TRUE;
        gtk_text_view_set_editable(GTK_TEXT_VIEW(entry), FALSE);
        cancel_dismiss();
        if (talk_mode && *text != '/') {
            submitted_draft = entry_text();
            submitted_buffer = g_object_ref(buffer);
            GtkTextBuffer *empty = gtk_text_buffer_new(NULL);
            set_entry_buffer(empty);
            g_object_unref(empty);
        } else {
            entry_changed(buffer, NULL);
        }
        submit_callback(text, (const char *const *)images->pdata, images->len);
    }
    g_ptr_array_unref(images);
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

static void entry_changed(GtkTextBuffer *buffer, gpointer data) {
    gtk_widget_set_visible(entry_placeholder, gtk_text_buffer_get_char_count(buffer) == 0 && !submitting);
    guint images = update_image_labels();
    gchar *text = entry_text();
    char choices[MAX_SUGGESTIONS * SUGGESTION_LENGTH];
    suggestion_count = 0;
    if (!submitting && !images && complete_callback(text, choices, sizeof choices)) {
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
    g_free(text);
    for (int i = 0; i < MAX_SUGGESTIONS; i++)
        gtk_widget_set_visible(suggestion_buttons[i], i < suggestion_count);
    select_suggestion(0);
    gtk_widget_set_visible(suggestion_row, suggestion_count > 0);
    if (gtk_widget_get_visible(prompt)) {
        position_entry();
        // Let GTK reflow the wrapped lines and update the insertion mark first.
        if (!caret_scroll_idle)
            caret_scroll_idle = g_idle_add(follow_entry_caret, NULL);
        if (!dismiss_timeout) fade_prompt_to(prompt_opacity());
        apply_input();
        gtk_widget_queue_draw(surface);
    }
}

void tanuki_overlay_set_talk_mode(int enabled) {
    talk_mode = enabled;
    gtk_widget_set_visible(conversation_item, enabled);
    gtk_label_set_text(GTK_LABEL(entry_placeholder), enabled
        ? "Talk to the Assistant" : "Type a command");
    entry_changed(entry_buffer(), NULL);
}

static void accept_suggestion(void) {
    if (submitting || suggestion_count == 0) return;
    gchar *text = entry_text();
    gchar *completion = g_strdup_printf("%s%s ", *text == '/' ? "/" : "", suggestions[suggestion_selected]);
    gtk_text_buffer_set_text(entry_buffer(), completion, -1);
    g_free(text);
    g_free(completion);
}

static void suggestion_clicked(GtkButton *button, gpointer data) {
    select_suggestion(GPOINTER_TO_INT(data));
    accept_suggestion();
    gtk_widget_grab_focus(entry);
}

static void clipboard_image(GtkClipboard *clipboard, GdkPixbuf *source, gpointer data) {
    if (GPOINTER_TO_UINT(data) != draft_generation || submitting || !talk_mode) return;
    GtkTextBuffer *draft = entry_buffer();
    if (!source) {
        gtk_text_buffer_paste_clipboard(draft, clipboard, NULL, TRUE);
        return;
    }
    if (update_image_labels() < 4) {
        gchar *buffer = NULL;
        gsize length = 0;
        if (gdk_pixbuf_save_to_buffer(source, &buffer, &length, "png", NULL, NULL) && length <= 4 * 1024 * 1024) {
            gchar *encoded = g_base64_encode((const guchar *)buffer, length);
            gtk_text_buffer_delete_selection(draft, TRUE, TRUE);
            GtkTextIter cursor;
            gtk_text_buffer_get_iter_at_mark(draft, &cursor, gtk_text_buffer_get_insert(draft));
            GtkTextChildAnchor *anchor = gtk_text_buffer_create_child_anchor(draft, &cursor);
            g_object_set_data_full(G_OBJECT(anchor), "tanuki-image", g_strconcat("data:image/png;base64,", encoded, NULL), g_free);
            g_free(encoded);
            gtk_text_buffer_place_cursor(draft, &cursor);
            entry_changed(draft, NULL);
            gtk_text_view_scroll_to_mark(GTK_TEXT_VIEW(entry), gtk_text_buffer_get_insert(draft),
                0, FALSE, 0, 0);
        }
        g_free(buffer);
    }
}

static gboolean paint_grip(GtkWidget *widget, cairo_t *cr, gpointer data) {
    double right = gtk_widget_get_allocated_width(widget) - 4.5;
    double bottom = gtk_widget_get_allocated_height(widget) - 4.5;
    gdk_cairo_set_source_rgba(cr, &bubble_accent);
    cairo_set_line_width(cr, 1.2);
    for (int i = 3; i <= 9; i += 3) {
        cairo_move_to(cr, right - i, bottom);
        cairo_line_to(cr, right, bottom - i);
    }
    cairo_stroke(cr);
    return FALSE;
}

static gboolean resize_pointer(GtkGestureDrag *gesture, double *px, double *py) {
    GdkEventSequence *sequence = gtk_gesture_single_get_current_sequence(GTK_GESTURE_SINGLE(gesture));
    const GdkEvent *event = gtk_gesture_get_last_event(GTK_GESTURE(gesture), sequence);
    return event && gdk_event_get_coords(event, px, py)
        && surface_point(gdk_event_get_window(event), px, py);
}

static void resize_begin(GtkGestureDrag *gesture, gdouble x, gdouble y, gpointer data) {
    if (!gtk_widget_get_visible(prompt)) return;
    resize_width = entry_bounds.width;
    resize_height = prompt_height;
    resize_x = resize_y = 0;
    resize_pointer(gesture, &resize_x, &resize_y);
    resizing_prompt = TRUE;
    cancel_dismiss();
    fade_prompt_to(1);
    gtk_gesture_set_state(GTK_GESTURE(gesture), GTK_EVENT_SEQUENCE_CLAIMED);
    apply_input();
}

static void resize_update(GtkGestureDrag *gesture, gdouble dx, gdouble dy, gpointer data) {
    if (!resizing_prompt) return;
    double px, py;
    if (resize_pointer(gesture, &px, &py)) {
        dx = px - resize_x;
        dy = py - resize_y;
    }
    GtkAllocation allocation;
    gtk_widget_get_allocation(surface, &allocation);
    int limit = prompt_width_limit(allocation.width);
    if (limit == 0) return;
    // The grip moves by half the width change while both edges resize around the pet.
    prompt_width = CLAMP(resize_width + (int)round(2 * dx), MIN(PROMPT_MIN_WIDTH, limit), limit);
    prompt_height = CLAMP(resize_height + (int)dy, 32, MAX(32, MIN(320, allocation.height - 20)));
    position_entry();
}

static void resize_end(GtkGestureDrag *gesture, gdouble dx, gdouble dy, gpointer data) {
    if (!resizing_prompt) return;
    resizing_prompt = FALSE;
    position_entry();
    cancel_dismiss();
    gtk_widget_grab_focus(entry);
    apply_input();
}

static void realize_grip(GtkWidget *widget, gpointer data) {
    GdkCursor *cursor = gdk_cursor_new_from_name(gtk_widget_get_display(widget), "se-resize");
    gdk_window_set_cursor(gtk_widget_get_window(widget), cursor);
    g_clear_object(&cursor);
}

static void resize_cancel(GtkGesture *gesture, GdkEventSequence *sequence, gpointer data) {
    resize_end(GTK_GESTURE_DRAG(gesture), 0, 0, NULL);
}

static gboolean entry_key(GtkWidget *widget, GdkEventKey *event, gpointer data) {
    if (talk_mode && !submitting && (event->state & GDK_CONTROL_MASK)
        && (event->keyval == GDK_KEY_v || event->keyval == GDK_KEY_V)) {
        gtk_clipboard_request_image(gtk_clipboard_get(GDK_SELECTION_CLIPBOARD), clipboard_image,
            GUINT_TO_POINTER(draft_generation));
        return TRUE;
    }
    switch (event->keyval) {
    case GDK_KEY_Return:
    case GDK_KEY_KP_Enter:
        if (event->state & GDK_SHIFT_MASK) return FALSE;
        if (gtk_text_view_im_context_filter_keypress(GTK_TEXT_VIEW(entry), event)) return TRUE;
        submit_entry();
        return TRUE;
    case GDK_KEY_Up:
    case GDK_KEY_Down:
        if (event->state & (GDK_SHIFT_MASK | GDK_CONTROL_MASK | GDK_MOD1_MASK | GDK_SUPER_MASK))
            return FALSE;
        if (!suggestion_count) {
            GtkTextBuffer *buffer = entry_buffer();
            gboolean up = event->keyval == GDK_KEY_Up;
            if (!talk_mode || submitting || !history->len || gtk_text_buffer_get_has_selection(buffer)
                || (up ? history_index == 0 : history_index == history->len) || update_image_labels())
                return FALSE;
            GtkTextIter start, end;
            GdkRectangle first, last;
            gtk_text_buffer_get_bounds(buffer, &start, &end);
            gtk_text_view_get_iter_location(GTK_TEXT_VIEW(entry), &start, &first);
            gtk_text_view_get_iter_location(GTK_TEXT_VIEW(entry), &end, &last);
            if (first.y != last.y) {
                // Only resume history from the outer lines of a recalled multiline draft.
                if (history_index == history->len) return FALSE;
                GtkTextIter cursor;
                GdkRectangle caret;
                gtk_text_buffer_get_iter_at_mark(buffer, &cursor, gtk_text_buffer_get_insert(buffer));
                gtk_text_view_get_iter_location(GTK_TEXT_VIEW(entry), &cursor, &caret);
                if (caret.y != (up ? first.y : last.y)) return FALSE;
            }
            if (up && history_index == history->len) {
                g_free(history_draft);
                history_draft = entry_text();
            }
            if (event->keyval == GDK_KEY_Up && history_index > 0) history_index--;
            if (event->keyval == GDK_KEY_Down && history_index < history->len) history_index++;
            gtk_text_buffer_set_text(buffer, history_index < history->len
                ? g_ptr_array_index(history, history_index) : (history_draft ? history_draft : ""), -1);
            gtk_text_buffer_get_end_iter(buffer, &end);
            gtk_text_buffer_place_cursor(buffer, &end);
            gtk_text_view_scroll_to_mark(GTK_TEXT_VIEW(entry), gtk_text_buffer_get_insert(buffer),
                0, FALSE, 0, 0);
            return TRUE;
        }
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
    gtk_text_view_set_editable(GTK_TEXT_VIEW(entry), TRUE);
    if (succeeded) {
        if (submitted_draft && *submitted_draft) {
            if (history->len >= 50) g_ptr_array_remove_index(history, 0);
            g_ptr_array_add(history, g_strdup(submitted_draft));
        }
        history_index = history->len;
        g_clear_pointer(&history_draft, g_free);
        gtk_text_buffer_set_text(entry_buffer(), "", 0);
    } else if (submitted_buffer) {
        set_entry_buffer(submitted_buffer);
    }
    g_clear_pointer(&submitted_draft, g_free);
    g_clear_object(&submitted_buffer);
    entry_changed(entry_buffer(), NULL);
}

static void menu_action(GtkButton *item, gpointer data) {
    close_menu();
    action_callback(GPOINTER_TO_INT(data), x, y, NULL);
}

static gboolean menu_key(GtkWidget *widget, GdkEventKey *event, gpointer data) {
    if (event->keyval != GDK_KEY_Escape) return FALSE;
    if (!gtk_widget_get_visible(menu)) return FALSE;
    close_menu();
    return TRUE;
}

static GtkWidget *new_layer(const char *name) {
    GtkWidget *window = gtk_window_new(GTK_WINDOW_TOPLEVEL);
    gtk_window_set_decorated(GTK_WINDOW(window), FALSE);
    gtk_widget_set_app_paintable(window, TRUE);
    GdkVisual *visual = gdk_screen_get_rgba_visual(gtk_widget_get_screen(window));
    if (visual) gtk_widget_set_visual(window, visual);
    if (layer_shell) {
        gtk_layer_init_for_window(GTK_WINDOW(window));
        gtk_layer_set_namespace(GTK_WINDOW(window), name);
        gtk_layer_set_layer(GTK_WINDOW(window), GTK_LAYER_SHELL_LAYER_OVERLAY);
        set_keyboard_mode(window, GTK_LAYER_SHELL_KEYBOARD_MODE_NONE);
        gtk_layer_set_exclusive_zone(GTK_WINDOW(window), -1);
        for (int i = 0; i < GTK_LAYER_SHELL_EDGE_ENTRY_NUMBER; i++)
            gtk_layer_set_anchor(GTK_WINDOW(window), i, TRUE);
#ifdef TANUKI_LAYER_RESPECT_CLOSE
        gtk_layer_set_respect_close(GTK_WINDOW(window), TRUE);
#endif
    } else {
        gtk_window_set_focus_on_map(GTK_WINDOW(window), FALSE);
        gtk_widget_realize(window);
        gdk_window_set_override_redirect(gtk_widget_get_window(window), TRUE);
    }
    return window;
}

static void place_overlay(GtkWidget *window, GdkMonitor *monitor) {
    if (layer_shell) {
        gtk_layer_set_monitor(GTK_WINDOW(window), monitor);
    } else {
        GdkRectangle rect;
        gdk_monitor_get_geometry(monitor, &rect);
        if (!gtk_widget_get_realized(window)) {
            gtk_widget_realize(window);
            gdk_window_set_override_redirect(gtk_widget_get_window(window), TRUE);
        }
        gtk_window_move(GTK_WINDOW(window), rect.x, rect.y);
        gtk_window_resize(GTK_WINDOW(window), rect.width, rect.height);
    }
}

static GtkWidget *window_on(GdkMonitor *monitor) {
    if (monitor == output) return surface;
    for (guint i = 0; drag_windows && i < drag_windows->len; i++) {
        GtkWidget *window = g_ptr_array_index(drag_windows, i);
        if (g_object_get_data(G_OBJECT(window), "drag-monitor") == monitor) return window;
    }
    return NULL;
}

static gboolean paint_drag(GtkWidget *widget, cairo_t *cr, gpointer data) {
    clear_surface(cr);
    if (dragging && drag_output == data) {
        paint_sprite(cr, drag_x, drag_y, drag_size);
        if (gtk_widget_get_visible(prompt)) {
            GtkAllocation viewport;
            gtk_widget_get_allocation(widget, &viewport);
            int drawn_width = gtk_widget_get_allocated_width(prompt);
            int width = MIN(drawn_width, prompt_width_limit(viewport.width));
            GdkRectangle bounds = prompt_at_pet(pet_bounds_at(drag_x, drag_y, drag_size),
                width, gtk_widget_get_allocated_height(prompt), viewport);
            cairo_save(cr);
            cairo_translate(cr, bounds.x, bounds.y);
            cairo_scale(cr, (double)width / drawn_width, 1);
            gtk_widget_draw(prompt, cr);
            cairo_restore(cr);
        }
    }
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
        pending_drop = drag_output != output;
        if (!pending_drop) {
            x = drag_x;
            y = drag_y;
            if (gtk_widget_get_visible(prompt)) {
                position_entry();
                fade_prompt_to(prompt_opacity());
            }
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
    gtk_widget_queue_allocate(positioner);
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
    if (monitor == drag_output && next_x == drag_x && next_y == drag_y) return;
    moved = TRUE;
    GdkMonitor *previous_output = drag_output;
    GtkWidget *previous = window_on(previous_output);
    if (previous) gtk_widget_queue_draw(previous);
    drag_output = monitor;
    drag_x = next_x;
    drag_y = next_y;
    drag_size = extent;
    if (gtk_widget_get_visible(prompt)) {
        if (monitor == output) position_entry();
        if (previous_output != monitor) gtk_widget_queue_allocate(positioner);
    }
    GtkWidget *next = window_on(monitor);
    if (next) gtk_widget_queue_draw(next);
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
        place_overlay(window, monitor);
        g_object_set_data_full(G_OBJECT(window), "drag-monitor", g_object_ref(monitor), g_object_unref);
        gtk_widget_add_events(window, GDK_ENTER_NOTIFY_MASK | GDK_POINTER_MOTION_MASK | GDK_BUTTON_RELEASE_MASK);
        g_signal_connect(window, "draw", G_CALLBACK(paint_drag), monitor);
        g_signal_connect(window, "enter-notify-event", G_CALLBACK(drag_enter), monitor);
        g_signal_connect(window, "motion-notify-event", G_CALLBACK(motion), monitor);
        g_signal_connect(window, "button-release-event", G_CALLBACK(release), monitor);
        g_signal_connect(window, "delete-event", G_CALLBACK(drag_window_closed), NULL);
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
        open_entry();
        return TRUE;
    }
    if (message_style == BUBBLE_ASSISTANT_REPLY && contains_point(bubble_bounds, event->x, event->y))
        return FALSE;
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
    if (position_entry() && !gdk_rectangle_equal(&previous, &entry_bounds)) apply_input();
}

int tanuki_overlay_init(Action callback, Submit submit, Complete complete) {
    GdkDisplay *display = gdk_display_get_default();
    if (!display) return 0;
    layer_shell = gtk_layer_is_supported();
    if (!layer_shell &&
        (!GDK_IS_X11_DISPLAY(display) || !gdk_display_supports_input_shapes(display) ||
         !gdk_screen_is_composited(gdk_display_get_default_screen(display)))) return 0;
    action_callback = callback;
    submit_callback = submit;
    complete_callback = complete;
    surface = new_layer("tanuki");
    positioner = gtk_overlay_new();
    gtk_container_add(GTK_CONTAINER(surface), positioner);
    gtk_widget_show(positioner);
    GtkWidget *canvas = gtk_fixed_new();
    gtk_container_add(GTK_CONTAINER(positioner), canvas);
    gtk_widget_show(canvas);
    reply_scroll = gtk_scrolled_window_new(NULL, NULL);
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(reply_scroll), GTK_POLICY_EXTERNAL, GTK_POLICY_AUTOMATIC);
    reply_label = gtk_label_new(NULL);
    gtk_label_set_selectable(GTK_LABEL(reply_label), TRUE);
    gtk_label_set_xalign(GTK_LABEL(reply_label), 0);
    gtk_label_set_yalign(GTK_LABEL(reply_label), 0);
    gtk_label_set_line_wrap(GTK_LABEL(reply_label), TRUE);
    gtk_label_set_line_wrap_mode(GTK_LABEL(reply_label), PANGO_WRAP_WORD_CHAR);
    gtk_style_context_add_class(gtk_widget_get_style_context(reply_label), "tanuki-reply");
    gtk_container_add(GTK_CONTAINER(reply_scroll), reply_label);
    gtk_widget_show(reply_label);
    gtk_overlay_add_overlay(GTK_OVERLAY(positioner), reply_scroll);
    g_signal_connect(reply_label, "button-press-event", G_CALLBACK(focus_reply), NULL);
    gtk_widget_add_events(reply_label, GDK_ENTER_NOTIFY_MASK | GDK_LEAVE_NOTIFY_MASK | GDK_POINTER_MOTION_MASK);
    g_signal_connect(reply_label, "enter-notify-event", G_CALLBACK(enter_area), NULL);
    g_signal_connect(reply_label, "leave-notify-event", G_CALLBACK(leave_area), NULL);
    prompt = gtk_box_new(GTK_ORIENTATION_VERTICAL, 0);
    GtkWidget *input_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 6);
    gtk_style_context_add_class(gtk_widget_get_style_context(input_row), "tanuki-quick-input");
    gtk_box_pack_start(GTK_BOX(prompt), input_row, FALSE, FALSE, 0);
    gtk_widget_show(input_row);
    gtk_style_context_add_class(gtk_widget_get_style_context(prompt), "tanuki-quick");
    GtkWidget *mark = gtk_label_new("›");
    gtk_style_context_add_class(gtk_widget_get_style_context(mark), "tanuki-quick-mark");
    gtk_box_pack_start(GTK_BOX(input_row), mark, FALSE, FALSE, 0);
    gtk_widget_set_valign(mark, GTK_ALIGN_START);
    gtk_widget_show(mark);
    entry = gtk_text_view_new();
    gtk_text_view_set_wrap_mode(GTK_TEXT_VIEW(entry), GTK_WRAP_WORD_CHAR);
    gtk_text_view_set_accepts_tab(GTK_TEXT_VIEW(entry), FALSE);
    gtk_text_view_set_top_margin(GTK_TEXT_VIEW(entry), 6);
    gtk_text_view_set_left_margin(GTK_TEXT_VIEW(entry), 4);
    gtk_text_view_set_right_margin(GTK_TEXT_VIEW(entry), 4);
    gtk_text_view_set_bottom_margin(GTK_TEXT_VIEW(entry), 6);
    entry_scroll = gtk_scrolled_window_new(NULL, NULL);
    gtk_style_context_add_class(gtk_widget_get_style_context(entry_scroll), "tanuki-composer-scroll");
    // Let the text view wrap to the viewport even when its content requests more width.
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(entry_scroll), GTK_POLICY_EXTERNAL, GTK_POLICY_AUTOMATIC);
    gtk_scrolled_window_set_overlay_scrolling(GTK_SCROLLED_WINDOW(entry_scroll), FALSE);
    gtk_widget_set_size_request(entry_scroll, -1, prompt_height);
    gtk_container_add(GTK_CONTAINER(entry_scroll), entry);
    GtkWidget *editor = gtk_overlay_new();
    gtk_container_add(GTK_CONTAINER(editor), entry_scroll);
    g_signal_connect(editor, "draw", G_CALLBACK(clip_editor), NULL);
    gtk_box_pack_start(GTK_BOX(input_row), editor, TRUE, TRUE, 0);
    entry_placeholder = gtk_label_new("Type a command");
    gtk_widget_set_halign(entry_placeholder, GTK_ALIGN_START);
    gtk_widget_set_valign(entry_placeholder, GTK_ALIGN_START);
    gtk_widget_set_margin_start(entry_placeholder, 4);
    gtk_widget_set_margin_top(entry_placeholder, 6);
    gtk_style_context_add_class(gtk_widget_get_style_context(entry_placeholder), "tanuki-input-placeholder");
    gtk_overlay_add_overlay(GTK_OVERLAY(editor), entry_placeholder);
    gtk_overlay_set_overlay_pass_through(GTK_OVERLAY(editor), entry_placeholder, TRUE);

    GtkWidget *grip = gtk_event_box_new();
    GtkWidget *grip_art = gtk_drawing_area_new();
    gtk_widget_set_size_request(grip_art, 19, 19);
    gtk_container_add(GTK_CONTAINER(grip), grip_art);
    gtk_widget_set_valign(grip, GTK_ALIGN_END);
    gtk_box_pack_end(GTK_BOX(input_row), grip, FALSE, FALSE, 0);
    gtk_widget_show_all(grip);
    gtk_widget_set_tooltip_text(grip, "Drag to resize input");
    g_signal_connect(grip_art, "draw", G_CALLBACK(paint_grip), NULL);
    g_signal_connect(grip, "realize", G_CALLBACK(realize_grip), NULL);
    GtkGesture *resize = gtk_gesture_drag_new(grip);
    g_object_set_data_full(G_OBJECT(grip), "tanuki-resize", resize, g_object_unref);
    g_signal_connect(resize, "drag-begin", G_CALLBACK(resize_begin), NULL);
    g_signal_connect(resize, "drag-update", G_CALLBACK(resize_update), NULL);
    g_signal_connect(resize, "drag-end", G_CALLBACK(resize_end), NULL);
    g_signal_connect(resize, "cancel", G_CALLBACK(resize_cancel), NULL);
    gtk_widget_show_all(editor);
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
    chat_status = gtk_label_new("");
    gtk_label_set_xalign(GTK_LABEL(chat_status), 0);
    gtk_label_set_line_wrap(GTK_LABEL(chat_status), TRUE);
    gtk_label_set_line_wrap_mode(GTK_LABEL(chat_status), PANGO_WRAP_WORD_CHAR);
    gtk_label_set_lines(GTK_LABEL(chat_status), 2);
    gtk_label_set_ellipsize(GTK_LABEL(chat_status), PANGO_ELLIPSIZE_END);
    gtk_widget_set_margin_start(chat_status, 6);
    gtk_widget_set_margin_end(chat_status, 6);
    gtk_box_pack_end(GTK_BOX(prompt), chat_status, FALSE, FALSE, 0);


    approval_panel = gtk_box_new(GTK_ORIENTATION_VERTICAL, 3);
    gtk_style_context_add_class(gtk_widget_get_style_context(approval_panel), "tanuki-approval");
    GtkWidget *review_scroll = gtk_scrolled_window_new(NULL, NULL);
    gtk_scrolled_window_set_policy(GTK_SCROLLED_WINDOW(review_scroll), GTK_POLICY_NEVER, GTK_POLICY_AUTOMATIC);
    gtk_widget_set_size_request(review_scroll, -1, 94);
    approval_view = gtk_text_view_new();
    gtk_text_view_set_editable(GTK_TEXT_VIEW(approval_view), FALSE);
    gtk_text_view_set_cursor_visible(GTK_TEXT_VIEW(approval_view), FALSE);
    gtk_text_view_set_wrap_mode(GTK_TEXT_VIEW(approval_view), GTK_WRAP_WORD_CHAR);
    gtk_text_view_set_left_margin(GTK_TEXT_VIEW(approval_view), 6);
    gtk_container_add(GTK_CONTAINER(review_scroll), approval_view);
    gtk_box_pack_start(GTK_BOX(approval_panel), review_scroll, FALSE, FALSE, 0);
    approval_buttons = gtk_box_new(GTK_ORIENTATION_VERTICAL, 3);
    GtkWidget *decision_row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 3);
    approve_button = gtk_button_new_with_label("Approve");
    deny_button = gtk_button_new_with_label("Deny");
    next_approval_button = gtk_button_new_with_label("Next request");
    gtk_style_context_add_class(gtk_widget_get_style_context(approve_button), "tanuki-approval-approve");
    gtk_style_context_add_class(gtk_widget_get_style_context(next_approval_button), "tanuki-approval-next");
    gtk_box_pack_start(GTK_BOX(decision_row), approve_button, TRUE, TRUE, 0);
    gtk_box_pack_start(GTK_BOX(decision_row), deny_button, TRUE, TRUE, 0);
    gtk_box_pack_start(GTK_BOX(approval_buttons), decision_row, FALSE, FALSE, 0);
    gtk_box_pack_start(GTK_BOX(approval_buttons), next_approval_button, FALSE, FALSE, 0);
    gtk_box_pack_start(GTK_BOX(approval_panel), approval_buttons, FALSE, FALSE, 0);
    gtk_box_pack_start(GTK_BOX(prompt), approval_panel, FALSE, FALSE, 0);
    g_signal_connect(approve_button, "clicked", G_CALLBACK(approval_clicked), GINT_TO_POINTER(APPROVE));
    g_signal_connect(deny_button, "clicked", G_CALLBACK(approval_clicked), GINT_TO_POINTER(DENY));
    g_signal_connect(next_approval_button, "clicked", G_CALLBACK(approval_clicked), GINT_TO_POINTER(NEXT_APPROVAL));
    GtkWidget *review_targets[] = {approval_view, approve_button, deny_button, next_approval_button};
    for (guint i = 0; i < G_N_ELEMENTS(review_targets); i++) {
        GtkWidget *target = review_targets[i];
        gtk_widget_add_events(target, GDK_ENTER_NOTIFY_MASK | GDK_LEAVE_NOTIFY_MASK);
        g_signal_connect(target, "enter-notify-event", G_CALLBACK(enter_area), NULL);
        g_signal_connect(target, "leave-notify-event", G_CALLBACK(leave_area), NULL);
    }
    gtk_widget_show_all(approval_panel);
    gtk_widget_hide(approval_panel);
    // Allocate the composer to its viewport bounds independently of child natural widths.
    gtk_overlay_add_overlay(GTK_OVERLAY(positioner), prompt);
    g_signal_connect(positioner, "get-child-position", G_CALLBACK(allocate_panel), NULL);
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
    g_signal_connect(entry, "button-press-event", G_CALLBACK(focus_x11_editor), NULL);
    history = g_ptr_array_new_with_free_func(g_free);
    g_signal_connect(entry_buffer(), "changed", G_CALLBACK(entry_changed), NULL);
    entry_changed(entry_buffer(), NULL);
    g_signal_connect(surface, "draw", G_CALLBACK(paint), NULL);
    g_signal_connect(surface, "scroll-event", G_CALLBACK(scroll_bubble), NULL);
    g_signal_connect(surface, "delete-event", G_CALLBACK(layer_closed), NULL);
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
    gtk_overlay_add_overlay(GTK_OVERLAY(positioner), menu);
    const struct {
        int action;
        const char *label;
        const char *icon;
    } items[] = {
        {SETTINGS, "Settings", "emblem-system-symbolic"},
        {CONVERSATION, "Conversation", "mail-message-new-symbolic"},
        {FLIP, "Flip sprite", "object-flip-horizontal-symbolic"},
        {GROW, "Increase size (+0.1×)", "zoom-in-symbolic"},
        {SHRINK, "Decrease size (−0.1×)", "zoom-out-symbolic"},
        {HIDE, "Hide pet", "view-conceal-symbolic"},
        {QUIT, "Quit Tanuki", "application-exit-symbolic"},
    };
    for (guint i = 0; i < G_N_ELEMENTS(items); i++) {
        int action = items[i].action;
        if (action == QUIT)
            gtk_box_pack_start(GTK_BOX(menu), gtk_separator_new(GTK_ORIENTATION_HORIZONTAL), FALSE, FALSE, 0);
        GtkWidget *item = gtk_button_new();
        GtkWidget *row = gtk_box_new(GTK_ORIENTATION_HORIZONTAL, 9);
        GtkWidget *icon = gtk_image_new_from_icon_name(items[i].icon, GTK_ICON_SIZE_MENU);
        GtkWidget *label = gtk_label_new(items[i].label);
        gtk_box_pack_start(GTK_BOX(row), icon, FALSE, FALSE, 0);
        gtk_box_pack_start(GTK_BOX(row), label, FALSE, FALSE, 0);
        gtk_container_add(GTK_CONTAINER(item), row);
        g_signal_connect(item, "clicked", G_CALLBACK(menu_action), GINT_TO_POINTER(action));
        gtk_box_pack_start(GTK_BOX(menu), item, FALSE, FALSE, 0);
        if (action == CONVERSATION) {
            conversation_item = item;
            conversation_label = label;
        }
    }
    gtk_widget_show_all(menu);
    gtk_widget_set_visible(conversation_item, talk_mode);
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
    if (pending_drop) {
        if (gtk_widget_get_visible(prompt))
            gtk_widget_queue_allocate(positioner);
        redraw = TRUE;
        pending_drop = FALSE;
    }
    if (!visible) {
        pointer_inside_surface = FALSE;
        if (!gtk_widget_get_visible(surface)) return;
        end_drag(FALSE);
        close_entry(FALSE);
        close_menu();
        set_bubble_bounds((GdkRectangle){0});
        gtk_widget_hide(surface);
        return;
    }
    gboolean remapping = output != monitor || remap;
    if (remapping) {
        pointer_inside_surface = FALSE;
        set_bubble_bounds((GdkRectangle){0});
        end_drag(FALSE);
        gboolean reopen_prompt = gtk_widget_get_visible(prompt);
        entry_focused = FALSE;
        close_menu();
        gtk_widget_hide(surface);
        if (gtk_widget_get_realized(surface)) gtk_widget_unrealize(surface);
        remap = FALSE;
        g_set_object(&output, monitor);
        place_overlay(surface, monitor);
        if (reopen_prompt) {
            gtk_widget_queue_allocate(positioner);
            gtk_widget_grab_focus(entry);
            update_keyboard_mode();
        }
        redraw = TRUE;
        pending_drop = FALSE;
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
        // A remapped surface gets its new dimensions in size_allocated().
        if (!remapping && gtk_widget_get_visible(prompt)) position_entry();
        apply_input();
        redraw = TRUE;
    }
    if (g_strcmp0(message, bubble) || message_style != bubble_style) {
        bubble_scroll = 0;
        message_style = bubble_style;
        g_free(message);
        message = g_strdup(bubble);
        if (bubble_style == BUBBLE_ASSISTANT_REPLY) {
            gtk_label_set_markup(GTK_LABEL(reply_label), bubble);
            GtkAdjustment *scroll = gtk_scrolled_window_get_vadjustment(GTK_SCROLLED_WINDOW(reply_scroll));
            gtk_adjustment_set_value(scroll, 0);
        }
        redraw = TRUE;
    }
    gtk_widget_show(surface);
    if (!layer_shell && !dragging) {
        gint64 now = g_get_monotonic_time();
        if (now - last_raise >= G_TIME_SPAN_SECOND / 4) {
            gdk_window_raise(gtk_widget_get_window(surface));
            last_raise = now;
        }
    }
    if (redraw) gtk_widget_queue_draw(surface);
    else if (frame != index && !dragging) gtk_widget_queue_draw_area(surface, x, y, size, size);
    if (dragging && moved && frame != index) {
        GtkWidget *window = window_on(drag_output);
        if (window) gtk_widget_queue_draw_area(window, drag_x, drag_y, drag_size, drag_size);
    }
    frame = index;
}
