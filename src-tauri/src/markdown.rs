use gtk::glib::markup_escape_text;
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

/// Translate CommonMark into Pango's text-only markup. Only fixed formatting
/// tags are emitted; all parser text (including raw HTML) is escaped.
pub fn pango_markup(reply: &str) -> String {
    let mut markup = String::new();
    let mut lists = Vec::new();
    for event in Parser::new(reply) {
        match event {
            Event::Start(Tag::Strong | Tag::Heading { .. }) => markup.push_str("<b>"),
            Event::Start(Tag::Emphasis | Tag::BlockQuote(_)) => markup.push_str("<i>"),
            Event::Start(Tag::CodeBlock(_)) => markup.push_str("<tt>"),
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
        let (attributes, text, _) = gtk::pango::parse_markup(&markup, '\0').unwrap();
        assert_eq!(text, "Ready\n• Olá and yes\n• x < y\nlet x = 1;");
        assert!(
            attributes
                .iterator()
                .get(gtk::pango::AttrType::Weight)
                .is_some()
        );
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
        let (_, text, _) = gtk::pango::parse_markup(&markup, '\0').unwrap();
        assert_eq!(text, "<span foreground='red'>raw</span> link alt");
    }
}
