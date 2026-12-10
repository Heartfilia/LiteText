//! Standalone HTML export for the Markdown workspace.
//!
//! [`to_html`] renders the buffer as one self-contained page: the stylesheet is
//! embedded, no external asset is referenced, and every piece of source text is
//! escaped, so raw HTML in the document is displayed instead of executed.
use pulldown_cmark::{Event, LinkType, Tag, TagEnd};
use std::collections::{HashMap, HashSet};

/// Stylesheet embedded in every exported document. It follows the reader's
/// light / dark preference through `prefers-color-scheme`.
const STYLE: &str = "
:root {
  color-scheme: light dark;
  --bg: #ffffff;
  --fg: #1f2328;
  --muted: #59636e;
  --border: #d1d9e0;
  --code-bg: #f6f8fa;
  --link: #0969da;
}
@media (prefers-color-scheme: dark) {
  :root {
    --bg: #0d1117;
    --fg: #e6edf3;
    --muted: #9198a1;
    --border: #3d444d;
    --code-bg: #161b22;
    --link: #4493f8;
  }
}
html { background: var(--bg); }
body {
  margin: 0 auto;
  padding: 2.5rem 1.5rem 4rem;
  max-width: 46rem;
  background: var(--bg);
  color: var(--fg);
  font: 16px/1.65 -apple-system, BlinkMacSystemFont, \"Segoe UI\", \"PingFang SC\", \"Noto Sans CJK SC\", sans-serif;
  overflow-wrap: break-word;
}
h1, h2, h3, h4, h5, h6 { margin: 1.6em 0 0.6em; line-height: 1.25; font-weight: 600; }
h1, h2 { padding-bottom: 0.3em; border-bottom: 1px solid var(--border); }
h1 { font-size: 2em; }
h2 { font-size: 1.5em; }
h3 { font-size: 1.25em; }
h4 { font-size: 1em; }
h5 { font-size: 0.875em; }
h6 { font-size: 0.85em; color: var(--muted); }
p { margin: 0 0 1em; }
a { color: var(--link); text-decoration: none; }
a:hover { text-decoration: underline; }
code {
  padding: 0.15em 0.35em;
  border-radius: 4px;
  background: var(--code-bg);
  font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
  font-size: 0.9em;
}
pre {
  margin: 0 0 1em;
  padding: 0.9em 1.1em;
  border: 1px solid var(--border);
  border-radius: 6px;
  background: var(--code-bg);
  overflow: auto;
}
pre code { padding: 0; background: none; font-size: 0.9em; }
blockquote {
  margin: 0 0 1em;
  padding: 0.1em 1em;
  border-left: 0.25em solid var(--border);
  color: var(--muted);
}
ul, ol { margin: 0 0 1em; padding-left: 1.6em; }
li { margin: 0.2em 0; }
hr { height: 1px; margin: 2em 0; border: 0; background: var(--border); }
table { margin: 0 0 1em; border-collapse: collapse; display: block; overflow: auto; }
th, td { padding: 0.45em 0.8em; border: 1px solid var(--border); text-align: left; }
th { background: var(--code-bg); }
img { max-width: 100%; }
";

/// URL prefixes that must never become a link or image target. Leading
/// whitespace and control characters are removed before matching, so
/// `java\nscript:` cannot slip through.
const BLOCKED_SCHEMES: [&str; 3] = ["javascript:", "data:", "vbscript:"];

/// Heading anchors are unique even when a generated suffix matches another title.
#[derive(Default)]
struct Slugs {
    next: HashMap<String, usize>,
    used: HashSet<String>,
}

/// Renders `markdown` as a self-contained HTML document titled `title`.
///
/// The document embeds a small stylesheet with light and dark variants and
/// references no external resource. All text is escaped, `javascript:` and
/// `data:` targets are dropped, and an empty source still yields a valid,
/// titled document.
pub(crate) fn to_html(markdown: &str, title: &str) -> String {
    let mut body = String::new();
    pulldown_cmark::html::push_html(&mut body, safe_events(markdown).into_iter());
    let mut html = String::with_capacity(body.len() + STYLE.len() + 512);
    html.push_str("<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n");
    html.push_str(
        "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>",
    );
    push_escaped(&mut html, title);
    html.push_str("</title>\n<style>");
    html.push_str(STYLE);
    html.push_str("</style>\n</head>\n<body>\n");
    html.push_str(&body);
    html.push_str("</body>\n</html>\n");
    html
}

// ---------------------------------------------------------------------------
// Escaping
// ---------------------------------------------------------------------------

fn push_escaped(out: &mut String, text: &str) {
    for ch in text.chars() {
        push_char_escaped(out, ch);
    }
}

fn push_char_escaped(out: &mut String, ch: char) {
    match ch {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        '\'' => out.push_str("&#39;"),
        _ => out.push(ch),
    }
}

/// Adapts the shared CommonMark event stream, not the Markdown syntax itself.
/// Only HTML generated here may pass through the HTML writer unescaped. Source
/// HTML becomes text, unsafe links lose their wrapper, and images become their
/// alt text: without a resource resolver no image can be embedded self-contained.
fn safe_events(source: &str) -> Vec<Event<'_>> {
    let events = crate::markdown_parser::events(source);
    let mut out = Vec::with_capacity(events.len());
    let mut slugs = Slugs::default();
    let mut links = Vec::new();
    let mut image_depth = 0usize;
    for (index, (event, _)) in events.iter().enumerate() {
        if image_depth > 0 {
            match event {
                Event::Start(Tag::Image { .. }) => image_depth += 1,
                Event::End(TagEnd::Image) => image_depth -= 1,
                Event::Text(text) | Event::Code(text) => out.push(Event::Text(text.clone())),
                Event::SoftBreak | Event::HardBreak => out.push(Event::Text(" ".into())),
                _ => {}
            }
            continue;
        }
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let mut text = String::new();
                for (inner, _) in &events[index + 1..] {
                    match inner {
                        Event::End(TagEnd::Heading(_)) => break,
                        Event::Text(value) | Event::Code(value) => text.push_str(value),
                        Event::SoftBreak | Event::HardBreak => text.push(' '),
                        _ => {}
                    }
                }
                out.push(Event::Start(Tag::Heading {
                    level: *level,
                    id: Some(slug(&text, &mut slugs).into()),
                    classes: Vec::new(),
                    attrs: Vec::new(),
                }));
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                ..
            }) => {
                let safe = if *link_type == LinkType::Email {
                    sanitize_url(&format!("mailto:{dest_url}"))
                } else {
                    sanitize_url(dest_url)
                };
                links.push(safe.is_some());
                if let Some(href) = safe {
                    let mut tag = String::from("<a href=\"");
                    push_escaped(&mut tag, &href);
                    tag.push_str("\" rel=\"noopener noreferrer\"");
                    if !title.is_empty() {
                        tag.push_str(" title=\"");
                        push_escaped(&mut tag, title);
                        tag.push('"');
                    }
                    tag.push('>');
                    out.push(Event::InlineHtml(tag.into()));
                }
            }
            Event::End(TagEnd::Link) => {
                if links.pop().unwrap_or(false) {
                    out.push(Event::InlineHtml("</a>".into()));
                }
            }
            Event::Start(Tag::Image { .. }) => image_depth = 1,
            Event::Html(text) | Event::InlineHtml(text) => out.push(Event::Text(text.clone())),
            Event::Start(Tag::HtmlBlock) | Event::End(TagEnd::HtmlBlock) => {}
            _ => out.push(event.clone()),
        }
    }
    out
}

/// Returns `Some` for targets that are safe to keep. Relative paths, anchors
/// and the usual web schemes pass; `javascript:`, `data:` and `vbscript:` are
/// rejected after stripping whitespace and control characters, so obfuscated
/// spellings are rejected as well.
fn sanitize_url(raw: &str) -> Option<String> {
    let url = raw.trim();
    let normalized: String = url
        .chars()
        .filter(|ch| !ch.is_whitespace() && !ch.is_control())
        .collect();
    let scheme = normalized.to_ascii_lowercase();
    if BLOCKED_SCHEMES
        .iter()
        .any(|blocked| scheme.starts_with(blocked))
    {
        return None;
    }
    Some(url.to_string())
}

/// Derives the outline anchor for a heading and keeps duplicates unique.
fn slug(text: &str, slugs: &mut Slugs) -> String {
    let mut base = String::new();
    let mut pending_dash = false;
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            base.extend(ch.to_lowercase());
            pending_dash = false;
        } else if (ch.is_whitespace() || ch == '-' || ch == '_')
            && !base.is_empty()
            && !pending_dash
        {
            base.push('-');
            pending_dash = true;
        }
    }
    while base.ends_with('-') {
        base.pop();
    }
    if base.is_empty() {
        base.push_str("section");
    }
    let next = slugs.next.entry(base.clone()).or_insert(0);
    loop {
        let candidate = if *next == 0 {
            base.clone()
        } else {
            format!("{base}-{next}")
        };
        *next += 1;
        if slugs.used.insert(candidate.clone()) {
            return candidate;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(markdown: &str) -> String {
        to_html(markdown, "Doc")
    }

    #[test]
    fn atx_headings_emit_slug_ids() {
        let html = body("# Hello, World!\n\n## 二级 标题\n\n###### deep");
        assert!(
            html.contains("<h1 id=\"hello-world\">Hello, World!</h1>"),
            "{html}"
        );
        assert!(
            html.contains("<h2 id=\"二级-标题\">二级 标题</h2>"),
            "{html}"
        );
        assert!(html.contains("<h6 id=\"deep\">deep</h6>"), "{html}");
        assert!(!html.contains("<h7"), "{html}");
        assert!(body("####### seven").contains("####### seven"));
    }

    #[test]
    fn duplicate_headings_get_unique_ids() {
        let html = body("# Intro\n\n# Intro\n\n## Intro");
        assert!(html.contains("id=\"intro\""), "{html}");
        assert!(html.contains("id=\"intro-1\""), "{html}");
        assert!(html.contains("id=\"intro-2\""), "{html}");
        assert_eq!(html.matches("id=\"intro\"").count(), 1, "{html}");
    }

    #[test]
    fn fenced_code_escapes_markup_and_keeps_language() {
        let html = body("```rust\nfn main() { println!(\"<b>&\"); }\n```");
        assert!(
            html.contains("<pre><code class=\"language-rust\">"),
            "{html}"
        );
        assert!(html.contains("println!(\"&lt;b&gt;&amp;\");"), "{html}");
        assert!(!html.contains("<b>"), "{html}");
        assert!(
            body("```\nplain & <text>\n```")
                .contains("<pre><code>plain &amp; &lt;text&gt;\n</code></pre>")
        );
    }

    #[test]
    fn inline_styles_code_spans_and_escapes() {
        let html = body("Plain **bold**, *italic*, ~~gone~~, `a < b`, \\*literal\\* and **未闭合");
        assert!(html.contains("<strong>bold</strong>"), "{html}");
        assert!(html.contains("<em>italic</em>"), "{html}");
        assert!(html.contains("<del>gone</del>"), "{html}");
        assert!(html.contains("<code>a &lt; b</code>"), "{html}");
        assert!(html.contains("*literal*"), "{html}");
        assert!(html.contains("**未闭合"), "{html}");
    }

    #[test]
    fn links_images_and_safe_targets() {
        let html = body(
            "[docs](https://example.com/a?x=1&y=2) ![logo](images/logo.png#v2) \
             [top](#top) [here](./guide.md) [wiki](https://en.wikipedia.org/wiki/Rust_(language)) \
             [spaced](<./my file.md>)",
        );
        assert!(
            html.contains(
                "<a href=\"https://example.com/a?x=1&amp;y=2\" rel=\"noopener noreferrer\">docs</a>"
            ),
            "{html}"
        );
        assert!(html.contains("logo") && !html.contains("<img "), "{html}");
        assert!(html.contains("<a href=\"#top\""), "{html}");
        assert!(html.contains("<a href=\"./guide.md\""), "{html}");
        assert!(
            html.contains("href=\"https://en.wikipedia.org/wiki/Rust_(language)\""),
            "{html}"
        );
        assert!(html.contains("href=\"./my file.md\""), "{html}");
    }

    #[test]
    fn table_alignment_and_cells() {
        let html = body(
            "| Left | Center | Right |\n| :--- | :---: | ---: |\n| a | **b** | `c\\|d` |\n| <x> | 2 | 3 |",
        );
        assert!(html.contains("<table>"), "{html}");
        assert!(
            html.contains("<th style=\"text-align: left\">Left</th>"),
            "{html}"
        );
        assert!(
            html.contains("<th style=\"text-align: center\">Center</th>"),
            "{html}"
        );
        assert!(
            html.contains("<th style=\"text-align: right\">Right</th>"),
            "{html}"
        );
        assert!(
            html.contains("<td style=\"text-align: left\">a</td>"),
            "{html}"
        );
        assert!(
            html.contains("<td style=\"text-align: center\"><strong>b</strong></td>"),
            "{html}"
        );
        assert!(
            html.contains("<td style=\"text-align: right\"><code>c|d</code></td>"),
            "{html}"
        );
        assert!(html.contains("&lt;x&gt;"), "{html}");
        assert!(!html.contains("| :--- |"), "{html}");
    }

    #[test]
    fn lists_keep_items_and_ordered_start() {
        let html = body("- one\n- two **bold**\n\n3. third\n4. fourth");
        assert!(
            html.contains("<ul>\n<li>one</li>\n<li>two <strong>bold</strong></li>\n</ul>"),
            "{html}"
        );
        assert!(
            html.contains("<ol start=\"3\">\n<li>third</li>\n<li>fourth</li>\n</ol>"),
            "{html}"
        );
        assert!(!html.contains("<ul>\n<li>third"), "{html}");
    }

    #[test]
    fn blockquote_and_rule() {
        let html = body("> quoted **text**\n\n---\n\n* * *");
        assert!(
            html.contains("<blockquote>\n<p>quoted <strong>text</strong></p>\n</blockquote>"),
            "{html}"
        );
        assert_eq!(html.matches("<hr />").count(), 2, "{html}");
        assert!(!html.contains("<em>"), "{html}");
    }

    #[test]
    fn pathological_quote_nesting_is_balanced_without_recursive_export() {
        let html = body(&format!("{} deep", "> ".repeat(4_000)));
        assert!(html.contains("deep"), "{html}");
        assert!(html.matches("<blockquote>").count() > 0, "{html}");
        assert_eq!(
            html.matches("<blockquote>").count(),
            html.matches("</blockquote>").count()
        );
    }

    #[test]
    fn paragraphs_hard_breaks_and_literal_br() {
        let html = body("a  \nb\n\nc <br> d");
        assert!(html.contains("<p>a<br />\nb</p>"), "{html}");
        assert!(html.contains("c &lt;br&gt; d"), "{html}");
        assert!(!html.contains("<br> d"), "{html}");
    }

    #[test]
    fn raw_html_and_dangerous_urls_never_reach_the_document() {
        let markdown = "<script>alert(1)</script>\n\n\
                        [XSS](JaVaScRiPt:alert(1)) ![pixel](data:text/html;base64,PHNjcmlwdD4=)\n\n\
                        [spaced](  javascript:alert(1)  ) [split](java\nscript:alert(1))\n\n\
                        <img src=x onerror=alert(1)>";
        let html = body(markdown);
        assert!(!html.contains("<script>"), "{html}");
        assert!(!html.contains("href=\"javascript:"), "{html}");
        assert!(!html.contains("data:text"), "{html}");
        assert!(!html.contains("<img src=x"), "{html}");
        assert!(
            html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"),
            "{html}"
        );
        assert!(html.contains("XSS"), "{html}");
        assert!(html.contains("pixel"), "{html}");
        assert!(html.contains("spaced"), "{html}");
        assert!(
            html.contains("&lt;img src=x onerror=alert(1)&gt;"),
            "{html}"
        );
        assert_eq!(html.matches("<a ").count(), 0, "{html}");
        assert_eq!(html.matches("<img ").count(), 0, "{html}");
    }

    #[test]
    fn shared_commonmark_handles_nested_containers_and_reference_links() {
        let html = body(
            "> outer\n>\n> > inner **bold**\n\n- parent\n  - child\n\n[reference][docs]\n\n[docs]: https://example.com \"Documentation\"\n",
        );
        assert_eq!(html.matches("<blockquote>").count(), 2, "{html}");
        assert!(html.contains("<strong>bold</strong>"), "{html}");
        assert_eq!(html.matches("<ul>").count(), 2, "{html}");
        assert!(html.contains("<li>child</li>"), "{html}");
        assert!(html.contains("href=\"https://example.com\" rel=\"noopener noreferrer\" title=\"Documentation\">reference</a>"), "{html}");
    }

    #[test]
    fn commonmark_setext_emphasis_and_fence_lengths() {
        let html = body(
            "Setext title\n===\n\n_under_ foo_bar_baz &amp; &#65;\n\n````txt\n```\n<strong>literal</strong>\n````\n",
        );
        assert!(
            html.contains("<h1 id=\"setext-title\">Setext title</h1>"),
            "{html}"
        );
        assert!(
            html.contains("<em>under</em> foo_bar_baz &amp; A"),
            "{html}"
        );
        assert!(
            html.contains("```\n&lt;strong&gt;literal&lt;/strong&gt;"),
            "{html}"
        );
    }

    #[test]
    fn heading_anchors_use_visible_text_and_never_collide() {
        let html = body(
            "# **Hello** [world](#target) `code`\n\n# Intro\n\n# Intro\n\n# Intro-1\n\n# !!!\n\n# ???",
        );
        for id in [
            "hello-world-code",
            "intro",
            "intro-1",
            "intro-1-1",
            "section",
            "section-1",
        ] {
            assert_eq!(html.matches(&format!("id=\"{id}\"")).count(), 1, "{html}");
        }
    }

    #[test]
    fn image_alt_is_retained_without_any_external_resource() {
        let html = body(
            "![remote **logo**](https://example.com/a.png) ![local](./a.png) ![inline](data:image/png;base64,AAAA) ![nested [link](https://example.com)](//example.com/x.png)",
        );
        for alt in ["remote logo", "local", "inline", "nested link"] {
            assert!(html.contains(alt), "{html}");
        }
        assert!(!html.contains("<img"), "{html}");
        assert!(!html.contains("src="), "{html}");
        assert!(!html.contains("<a "), "{html}");
        assert!(!html.contains("example.com"), "{html}");
    }

    #[test]
    fn entity_encoded_dangerous_links_are_unwrapped_and_attributes_escaped() {
        let html = body(
            "[bad](jav&#x61;script:alert(1)) [vb](vbscript:msgbox(1)) [good](https://example.com \"&quot; onmouseover=&quot;alert(1)\")\n\n<iframe src=\"https://example.com\"></iframe>",
        );
        assert!(!html.contains("href=\"javascript:"), "{html}");
        assert!(!html.contains("href=\"vbscript:"), "{html}");
        assert!(html.contains("bad vb"), "{html}");
        assert!(
            html.contains("title=\"&quot; onmouseover=&quot;alert(1)\""),
            "{html}"
        );
        assert!(!html.contains("<iframe"), "{html}");
        assert!(html.contains("&lt;iframe"), "{html}");
    }

    #[test]
    fn autolinks_keep_email_semantics_and_control_obfuscation_is_rejected() {
        let html = body(
            "<user@example.com> <https://example.com> [tab](java&#9;script:alert(1)) [cr](java&#13;script:alert(1))",
        );
        assert!(html.contains("href=\"mailto:user@example.com\""), "{html}");
        assert!(html.contains("href=\"https://example.com\""), "{html}");
        assert_eq!(html.matches("<a ").count(), 2, "{html}");
        assert!(html.contains("tab cr"), "{html}");
    }

    #[test]
    fn raw_html_containers_never_create_active_elements_or_attributes() {
        let html = body(
            "<style>body{background:url(https://example.com)}</style>\n\n<svg onload=alert(1)><a href=\"javascript:alert(1)\">x</a></svg>\n\n<span onclick=\"alert(1)\">text</span>\n\n<!-- <script>alert(1)</script> -->",
        );
        for tag in ["<svg", "<span", "<script", "<a ", "<!--"] {
            assert!(!html.contains(tag), "{html}");
        }
        assert_eq!(
            html.matches("<style>").count(),
            1,
            "only the trusted document stylesheet may be active: {html}"
        );
        assert!(html.contains("&lt;style&gt;"), "{html}");
        assert!(html.contains("&lt;svg"), "{html}");
        assert!(html.contains("&lt;!--"), "{html}");
    }

    #[test]
    fn task_lists_are_disabled_controls_and_math_remains_literal() {
        let html = body("- [x] done\n- [ ] pending\n\n$x+y$\n\n$$z$$");
        assert!(html.contains("type=\"checkbox\""), "{html}");
        assert!(html.contains("disabled=\"\""), "{html}");
        assert!(html.contains("$x+y$"), "{html}");
        assert!(html.contains("$$z$$"), "{html}");
        assert!(!html.contains("class=\"math"), "{html}");
    }

    #[test]
    fn empty_input_yields_a_titled_document() {
        let html = to_html("", "Empty </title><script>alert(1)</script>");
        assert!(html.starts_with("<!DOCTYPE html>"), "{html}");
        assert!(
            html.contains(
                "<title>Empty &lt;/title&gt;&lt;script&gt;alert(1)&lt;/script&gt;</title>"
            ),
            "{html}"
        );
        assert!(
            html.contains("@media (prefers-color-scheme: dark)"),
            "{html}"
        );
        assert!(html.contains("<body>\n</body>"), "{html}");
        assert!(html.ends_with("</body>\n</html>\n"), "{html}");
        assert!(to_html("", "T").contains("<title>T</title>"));
        assert!(to_html("\n\n   \n", "Blank").contains("<body>\n</body>"));
    }
}
