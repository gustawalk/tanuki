#[cfg(target_os = "linux")]
pub use gtk::glib::markup_escape_text;

#[cfg(windows)]
pub fn markup_escape_text(text: &str) -> String {
    let mut output = String::new();
    for ch in text.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&apos;"),
            ch => output.push(ch),
        }
    }
    output
}
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};

#[derive(Default)]
struct Table {
    headings: Vec<String>,
    in_heading: bool,
    cell_start: usize,
    column: usize,
    has_rows: bool,
}

/// Translate CommonMark into Pango's text-only markup. Only fixed formatting
/// tags are emitted; all parser text (including raw HTML) is escaped.
pub fn pango_markup(reply: &str) -> String {
    let mut markup = String::new();
    let mut lists = Vec::new();
    let mut table = Table::default();
    let extensions =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for event in Parser::new_ext(reply, extensions) {
        match event {
            Event::Start(Tag::Strong | Tag::Heading { .. }) => markup.push_str("<b>"),
            Event::Start(Tag::Emphasis | Tag::BlockQuote(_)) => markup.push_str("<i>"),
            Event::Start(Tag::CodeBlock(_)) => markup.push_str("<tt>"),
            Event::Start(Tag::Strikethrough) => markup.push_str("<s>"),
            Event::Start(Tag::Table(_)) => {
                table = Table::default();
                if !markup.is_empty() && !markup.ends_with("\n\n") {
                    markup.push('\n');
                }
            }
            Event::Start(Tag::TableHead) => table.in_heading = true,
            Event::Start(Tag::TableRow) => {
                table.has_rows = true;
                table.column = 0;
            }
            Event::Start(Tag::TableCell) => {
                if table.in_heading {
                    table.cell_start = markup.len();
                } else if let Some(heading) =
                    table.headings.get(table.column).filter(|h| !h.is_empty())
                {
                    markup.push_str("<b>");
                    markup.push_str(heading);
                    markup.push_str(":</b> ");
                }
            }
            Event::End(TagEnd::TableCell) => {
                if table.in_heading {
                    table.headings.push(markup.split_off(table.cell_start));
                } else {
                    table.column += 1;
                    markup.push('\n');
                }
            }
            Event::End(TagEnd::TableHead) => table.in_heading = false,
            Event::End(TagEnd::TableRow) => markup.push('\n'),
            Event::End(TagEnd::Table) if !table.has_rows => {
                markup.push_str(&table.headings.join(" · "));
                markup.push_str("\n\n");
            }
            Event::Start(Tag::List(start)) => {
                if !lists.is_empty() && !markup.ends_with('\n') {
                    markup.push('\n');
                }
                lists.push(start);
            }
            Event::Start(Tag::Item) => {
                markup.push_str(&"  ".repeat(lists.len().saturating_sub(1)));
                if let Some(Some(number)) = lists.last_mut() {
                    markup.push_str(&format!("{number}. "));
                    *number += 1;
                } else {
                    markup.push_str("• ");
                }
            }
            Event::End(TagEnd::Strong) => markup.push_str("</b>"),
            Event::End(TagEnd::Heading(_)) => markup.push_str("</b>\n"),
            Event::End(TagEnd::Emphasis) => markup.push_str("</i>"),
            Event::End(TagEnd::Strikethrough) => markup.push_str("</s>"),
            Event::End(TagEnd::BlockQuote(_)) => markup.push_str("</i>\n"),
            Event::End(TagEnd::CodeBlock) => {
                markup.truncate(markup.trim_end_matches('\n').len());
                markup.push_str("</tt>\n");
            }
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::End(TagEnd::Paragraph | TagEnd::Item) => {
                if !markup.ends_with('\n') {
                    markup.push('\n');
                }
            }
            Event::Code(text) => {
                markup.push_str("<tt>");
                markup.push_str(&markup_escape_text(&text));
                markup.push_str("</tt>");
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                markup.push_str(&markup_escape_text(&text));
            }
            Event::SoftBreak | Event::HardBreak => markup.push('\n'),
            Event::TaskListMarker(checked) => {
                markup.push_str(if checked { "☑ " } else { "☐ " })
            }
            Event::Rule => markup.push_str("───\n"),
            _ => {}
        }
    }
    markup.truncate(markup.trim_end_matches('\n').len());
    markup
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_common_markdown_in_pango() {
        let markup =
            pango_markup("# Ready\n\n- **Olá** and *yes*\n- `x < y`\n\n```rs\nlet x = 1;\n```");
        assert_eq!(
            markup,
            "<b>Ready</b>\n• <b>Olá</b> and <i>yes</i>\n• <tt>x &lt; y</tt>\n<tt>let x = 1;</tt>"
        );
        #[cfg(target_os = "linux")]
        {
            let (attributes, text, _) = gtk::pango::parse_markup(&markup, '\0').unwrap();
            assert_eq!(text, "Ready\n• Olá and yes\n• x < y\nlet x = 1;");
            assert!(
                attributes
                    .iterator()
                    .get(gtk::pango::AttrType::Weight)
                    .is_some()
            );
        }
    }

    #[test]
    fn tables_use_column_labels_in_the_narrow_balloon() {
        let markup = pango_markup(
            "Results\n\n| Worker | State |\n|---|---|\n| **One** | `ready` |\n| Two | ~~old~~ |\n\nNext",
        );
        assert_eq!(
            markup,
            "Results\n\n<b>Worker:</b> <b>One</b>\n<b>State:</b> <tt>ready</tt>\n\n<b>Worker:</b> Two\n<b>State:</b> <s>old</s>\n\nNext",
        );
        #[cfg(target_os = "linux")]
        gtk::pango::parse_markup(&markup, '\0').unwrap();
    }

    #[test]
    fn raw_html_is_literal_and_link_targets_are_inert() {
        let markup = pango_markup(
            "<span foreground='red'>raw</span> [link](javascript:alert%281%29) ![alt](https://example.com/image)",
        );
        assert_eq!(
            markup,
            "&lt;span foreground=&apos;red&apos;&gt;raw&lt;/span&gt; link alt"
        );
        #[cfg(target_os = "linux")]
        {
            let (_, text, _) = gtk::pango::parse_markup(&markup, '\0').unwrap();
            assert_eq!(text, "<span foreground='red'>raw</span> link alt");
        }
    }
}
