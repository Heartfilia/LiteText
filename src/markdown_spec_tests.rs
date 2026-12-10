//! Grammar conformance tests exercise the shared parser, not a private Parser.
//! Official fixture provenance and license: tests/fixtures/commonmark-0.31.2.md.
use crate::markdown_parser;
use pulldown_cmark::{CodeBlockKind, Event, Tag};
use serde::Deserialize;
use std::ops::Range;

#[derive(Deserialize)]
struct Example {
    markdown: String,
    html: String,
    example: usize,
    section: String,
    start_line: usize,
    end_line: usize,
}

fn examples() -> Vec<Example> {
    let examples: Vec<Example> =
        serde_json::from_str(include_str!("../tests/fixtures/commonmark-0.31.2.json"))
            .expect("the checked-in official CommonMark fixture must be valid JSON");
    assert_eq!(examples.len(), 652, "do not silently drop spec examples");
    for (index, example) in examples.iter().enumerate() {
        assert_eq!(
            example.example,
            index + 1,
            "spec examples must remain ordered"
        );
    }
    examples
}

fn html(events: Vec<(Event<'_>, Range<usize>)>) -> String {
    let mut output = String::new();
    pulldown_cmark::html::push_html(&mut output, events.into_iter().map(|(event, _)| event));
    output
}

#[derive(Debug)]
struct HtmlToken<'a> {
    raw: &'a str,
    tag: Option<(String, bool)>,
    text: bool,
    raw_text: bool,
}

// A deliberately narrow serializer adapter, not an HTML sanitizer or a general
// DOM equivalence engine. Tags, attributes, comments and raw-text bodies stay unchanged.
fn html_tokens(input: &str) -> Vec<HtmlToken<'_>> {
    let mut tokens = Vec::new();
    let mut at = 0;
    let mut raw_element: Option<String> = None;
    while at < input.len() {
        if let Some(name) = raw_element.take() {
            let lower = input[at..].to_ascii_lowercase();
            let closing = format!("</{name}");
            let end = if name == "plaintext" {
                input.len()
            } else {
                lower
                    .match_indices(&closing)
                    .find(|(offset, _)| {
                        lower
                            .as_bytes()
                            .get(offset + closing.len())
                            .is_some_and(|byte| {
                                matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | 0x0c | b'/' | b'>')
                            })
                    })
                    .map_or(input.len(), |(offset, _)| at + offset)
            };
            if end > at {
                tokens.push(HtmlToken {
                    raw: &input[at..end],
                    tag: None,
                    text: true,
                    raw_text: true,
                });
                at = end;
                if at == input.len() {
                    break;
                }
            }
        }
        if input[at..].starts_with('<') {
            let end = if input[at..].starts_with("<!--") {
                input[at + 4..]
                    .find("-->")
                    .map_or(input.len(), |offset| at + 4 + offset + 3)
            } else {
                let mut quote = None;
                let mut end = input.len();
                for (offset, ch) in input[at + 1..].char_indices() {
                    match (quote, ch) {
                        (Some(open), close) if open == close => quote = None,
                        (None, '\'' | '"') => quote = Some(ch),
                        (None, '>') => {
                            end = at + 1 + offset + 1;
                            break;
                        }
                        _ => {}
                    }
                }
                end
            };
            let raw = &input[at..end];
            let body = raw.strip_prefix("</").unwrap_or(&raw[1..]);
            let name: String = body
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .collect();
            let tag =
                (!name.is_empty()).then(|| (name.to_ascii_lowercase(), raw.starts_with("</")));
            if let Some((name, false)) = &tag
                && !raw.ends_with("/>")
                && matches!(
                    name.as_str(),
                    "script"
                        | "style"
                        | "textarea"
                        | "title"
                        | "xmp"
                        | "iframe"
                        | "noembed"
                        | "noframes"
                        | "plaintext"
                )
            {
                raw_element = Some(name.clone());
            }
            tokens.push(HtmlToken {
                raw,
                tag,
                text: false,
                raw_text: false,
            });
            at = end;
        } else {
            let end = input[at..]
                .find('<')
                .map_or(input.len(), |offset| at + offset);
            tokens.push(HtmlToken {
                raw: &input[at..end],
                tag: None,
                text: true,
                raw_text: false,
            });
            at = end;
        }
    }
    tokens
}

fn compatible_html(input: &str) -> String {
    let tokens = html_tokens(input);
    let mut output = String::new();
    let mut verbatim_depth = 0usize;
    for (index, token) in tokens.iter().enumerate() {
        if token.text {
            // Only opening block-container -> opening block-child formatting
            // whitespace is discarded, never inline, pre/code or final newlines.
            let block_boundary = verbatim_depth == 0
                && !token.raw_text
                && token
                    .raw
                    .bytes()
                    .all(|byte| matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | 0x0c))
                && index
                    .checked_sub(1)
                    .and_then(|prev| tokens[prev].tag.as_ref())
                    .is_some_and(|(name, closing)| {
                        !closing
                            && matches!(
                                name.as_str(),
                                "li" | "ul"
                                    | "ol"
                                    | "blockquote"
                                    | "div"
                                    | "section"
                                    | "article"
                                    | "aside"
                                    | "nav"
                                    | "main"
                                    | "header"
                                    | "footer"
                            )
                    })
                && tokens
                    .get(index + 1)
                    .and_then(|next| next.tag.as_ref())
                    .is_some_and(|(name, closing)| {
                        !closing
                            && matches!(
                                name.as_str(),
                                "div"
                                    | "p"
                                    | "ul"
                                    | "ol"
                                    | "li"
                                    | "blockquote"
                                    | "pre"
                                    | "table"
                                    | "h1"
                                    | "h2"
                                    | "h3"
                                    | "h4"
                                    | "h5"
                                    | "h6"
                                    | "section"
                                    | "article"
                                    | "aside"
                                    | "nav"
                                    | "main"
                                    | "header"
                                    | "footer"
                                    | "hr"
                            )
                    });
            if block_boundary {
                continue;
            }
            if token.raw_text {
                output.push_str(token.raw);
            } else {
                output.push_str(&token.raw.replace('"', "&quot;"));
            }
        } else {
            if let Some((name, closing)) = &token.tag
                && matches!(name.as_str(), "pre" | "code")
            {
                if *closing {
                    verbatim_depth = verbatim_depth.saturating_sub(1);
                } else if !token.raw.ends_with("/>") {
                    verbatim_depth += 1;
                }
            }
            output.push_str(token.raw);
        }
    }
    output
}

fn assert_valid_events(source: &str, events: &[(Event<'_>, Range<usize>)]) {
    let mut open = Vec::new();
    for (event, range) in events {
        assert!(
            range.start <= range.end,
            "reversed span {range:?}: {event:?}"
        );
        assert!(
            range.end <= source.len(),
            "span outside source {range:?}: {event:?}"
        );
        assert!(
            source.is_char_boundary(range.start),
            "span starts inside UTF-8: {range:?}"
        );
        assert!(
            source.is_char_boundary(range.end),
            "span ends inside UTF-8: {range:?}"
        );
        match event {
            Event::Start(tag) => open.push(tag.to_end()),
            Event::End(end) => {
                assert_eq!(open.pop(), Some(*end), "unbalanced shared event: {event:?}")
            }
            _ => {}
        }
    }
    assert!(open.is_empty(), "unclosed shared events: {open:?}");
}

fn assert_node_roundtrip(source: &str) -> String {
    let events = markdown_parser::events(source);
    assert_valid_events(source, &events);
    let expected = html(events);
    let flattened: Vec<_> = markdown_parser::parse(source)
        .iter()
        .flat_map(|node| node.events())
        .collect();
    assert_valid_events(source, &flattened);
    let actual = html(flattened);
    assert_eq!(
        actual, expected,
        "Node flattening changed the shared grammar for {source:?}"
    );
    actual
}

#[test]
fn commonmark_0_31_2_all_652_examples_have_compatible_serialized_html() {
    let mut failures = Vec::new();
    for example in examples() {
        // core_events deliberately uses default (no extension) options. Production
        // events() enables tables/strike/tasks, which can change core examples.
        let events = markdown_parser::core_events(&example.markdown);
        assert_valid_events(&example.markdown, &events);
        let actual = html(events);
        // Account only for text quote escaping and block-container indentation
        // serialization. Never normalize tags/attributes/raw-text or skip cases.
        if compatible_html(&actual) != compatible_html(&example.html) {
            failures.push(format!(
                "example {} / {} / spec lines {}-{}\nsource: {:?}\nexpected: {:?}\nactual:   {:?}",
                example.example,
                example.section,
                example.start_line,
                example.end_line,
                example.markdown,
                example.html,
                actual
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} CommonMark mismatches:\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}

#[test]
fn html_compatibility_adapter_only_accepts_documented_serializer_differences() {
    for (left, right) in [
        ("<p>say \"hi\"</p>\n", "<p>say &quot;hi&quot;</p>\n"),
        (
            "<pre><code>\"x\"\n</code></pre>\n",
            "<pre><code>&quot;x&quot;\n</code></pre>\n",
        ),
        (
            "<ul>\n<li>\n<div>\n</li>\n</ul>\n",
            "<ul><li><div>\n</li>\n</ul>\n",
        ),
        (
            "<blockquote>\n<p>x</p>\n</blockquote>\n",
            "<blockquote><p>x</p>\n</blockquote>\n",
        ),
    ] {
        assert_eq!(
            compatible_html(left),
            compatible_html(right),
            "{left:?} vs {right:?}"
        );
    }
    // This is intentionally narrower than general HTML/DOM equivalence.
    for (left, right) in [
        ("<p>x</p>\n", "<div>x</div>\n"),
        ("<ul><li>x</li></ul>", "<ol><li>x</li></ol>"),
        ("<a href=\"/one\">x</a>", "<a href=\"/two\">x</a>"),
        ("<a title=\"&quot;\">x</a>", "<a title='\"'>x</a>"),
        (
            "<a title=\">\">\"x\"</a>",
            "<a title=\">changed\">&quot;x&quot;</a>",
        ),
        ("<p>a b</p>", "<p>ab</p>"),
        ("<p>x</p>\n", "<p>y</p>\n"),
        ("<p>x</p>\n", "<p>x</p>"),
        ("<p>&amp;quot;</p>", "<p>&quot;</p>"),
        (
            "<p><em>x</em> <em>y</em></p>",
            "<p><em>x</em><em>y</em></p>",
        ),
        ("<li>\n<span>x</span></li>", "<li><span>x</span></li>"),
        (
            "<pre><code>\n<div>x</div></code></pre>",
            "<pre><code><div>x</div></code></pre>",
        ),
        (
            "<script>let x = \"hi\";</script>",
            "<script>let x = &quot;hi&quot;;</script>",
        ),
        (
            "<style>p::before {content: \"x\"}</style>",
            "<style>p::before {content: &quot;x&quot;}</style>",
        ),
        (
            "<textarea>\"x\"</textarea>",
            "<textarea>&quot;x&quot;</textarea>",
        ),
        ("<!-- \"x\" -->", "<!-- &quot;x&quot; -->"),
        ("<div><!-- first --></div>", "<div><!-- second --></div>"),
    ] {
        assert_ne!(
            compatible_html(left),
            compatible_html(right),
            "must retain meaningful difference: {left:?} vs {right:?}"
        );
    }
    for raw in [
        "<a title=\"a>b\" data-x='c>d'>text</a>",
        "<!-- \"<div>\" -->",
        "<SCRIPT>\"<div>\"</SCRIPT>",
        "<style>\"<div>\"</style>",
        "<textarea>\"<div>\"</textarea>",
        "<plaintext>\"<div>\"",
    ] {
        assert_eq!(
            compatible_html(raw),
            raw,
            "raw HTML must stay byte-for-byte intact"
        );
    }
}

#[test]
fn official_examples_keep_balanced_spans_and_node_html_under_shared_extensions() {
    for example in examples() {
        // This separately covers the application's actual options and tree
        // representation; merely testing the dependency would miss tree bugs.
        assert_node_roundtrip(&example.markdown);
    }
}

#[test]
fn shared_nested_quotes_lists_and_fenced_code_keep_their_context() {
    let source = "> outer\n>\n> > inner\n> >\n> > - first\n> >   - second\n> >\n> > ```rust\n> > let x = 1 < 2;\n> > ```\n";
    let actual = assert_node_roundtrip(source);
    let expected = concat!(
        "<blockquote>\n<p>outer</p>\n<blockquote>\n<p>inner</p>\n",
        "<ul>\n<li>first\n<ul>\n<li>second</li>\n</ul>\n</li>\n</ul>\n",
        "<pre><code class=\"language-rust\">let x = 1 &lt; 2;\n</code></pre>\n",
        "</blockquote>\n</blockquote>\n"
    );
    assert_eq!(actual, expected);
    let events = markdown_parser::events(source);
    assert_eq!(
        events
            .iter()
            .filter(|(event, _)| matches!(event, Event::Start(Tag::BlockQuote(_))))
            .count(),
        2
    );
    assert!(events.iter().any(|(event, _)| matches!(event, Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(language))) if language.as_ref() == "rust")));
}

#[test]
fn shared_reference_definitions_resolve_across_editable_node_boundaries() {
    let source =
        "[top][key]\n\n> [quoted][key]\n>\n> - [listed][key]\n\n[key]: /target \"title\"\n";
    let actual = assert_node_roundtrip(source);
    assert_eq!(
        actual,
        concat!(
            "<p><a href=\"/target\" title=\"title\">top</a></p>\n",
            "<blockquote>\n<p><a href=\"/target\" title=\"title\">quoted</a></p>\n",
            "<ul>\n<li><a href=\"/target\" title=\"title\">listed</a></li>\n</ul>\n</blockquote>\n"
        )
    );
    // Re-parsing each node's source island would lose the definition at EOF.
    assert_eq!(actual.matches("href=\"/target\"").count(), 3);
    assert!(!actual.contains("[key]"));
}

#[test]
fn shared_list_context_distinguishes_nested_blocks_and_literal_code() {
    let source = "- first\n\n  continuation with **strong**\n\n  > quote\n\n  ```text\n  > not a quote\n  - not a list\n  ```\n\n- last\n";
    let actual = assert_node_roundtrip(source);
    assert_eq!(
        actual,
        concat!(
            "<ul>\n<li>\n<p>first</p>\n<p>continuation with <strong>strong</strong></p>\n",
            "<blockquote>\n<p>quote</p>\n</blockquote>\n",
            "<pre><code class=\"language-text\">&gt; not a quote\n- not a list\n</code></pre>\n",
            "</li>\n<li>\n<p>last</p>\n</li>\n</ul>\n"
        )
    );
}

#[test]
fn shared_extensions_enable_tables_strikethrough_and_task_lists() {
    let source =
        "| name | value |\n| :--- | ---: |\n| **x** | `a|b` |\n\n- [x] ~~done~~\n- [ ] pending\n";
    let events = markdown_parser::events(source);
    assert_valid_events(source, &events);
    assert!(
        events
            .iter()
            .any(|(event, _)| matches!(event, Event::Start(Tag::Table(_))))
    );
    assert!(
        events
            .iter()
            .any(|(event, _)| matches!(event, Event::Start(Tag::Strikethrough)))
    );
    let tasks: Vec<_> = events
        .iter()
        .filter_map(|(event, _)| match event {
            Event::TaskListMarker(checked) => Some(*checked),
            _ => None,
        })
        .collect();
    assert_eq!(tasks, [true, false]);
    let actual = assert_node_roundtrip(source);
    assert!(actual.contains("<table>"));
    assert!(actual.contains("<del>done</del>"));
    assert!(actual.contains("type=\"checkbox\""));
    let core = html(markdown_parser::core_events(source));
    assert!(!core.contains("<table>"));
    assert!(!core.contains("<del>"));
    assert!(!core.contains("type=\"checkbox\""));
}

#[test]
fn shared_footnotes_and_math_are_not_enabled_accidentally() {
    let source = "note[^one] and $x + y$\n\n[^one]: a footnote\n\n$$\nx^2\n$$\n";
    let events = markdown_parser::events(source);
    assert_valid_events(source, &events);
    assert!(!events.iter().any(|(event, _)| matches!(
        event,
        Event::FootnoteReference(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_)
            | Event::Start(Tag::FootnoteDefinition(_))
    )));
    let actual = assert_node_roundtrip(source);
    assert!(actual.contains("$x + y$"));
    assert!(actual.contains("x^2"));
}

#[test]
fn shared_utf8_crlf_and_entities_keep_original_source_byte_offsets() {
    let source = "# 中文🙂\r\n\r\n> - [链接][目标] 与 **粗体** &amp; `码`\r\n\r\n[目标]: /路径\r\n";
    let actual = assert_node_roundtrip(source);
    assert!(actual.contains("中文🙂"));
    assert!(actual.contains("<strong>粗体</strong>"));
    assert!(actual.contains("<code>码</code>"));
    for (event, range) in markdown_parser::events(source) {
        if matches!(event, Event::Code(_)) {
            assert_eq!(&source[range], "`码`");
        }
    }
}

#[test]
fn native_depth_limit_preserves_literal_text_without_truncating_shared_events() {
    let source = format!("{}deep-end 中文🙂\n", "> ".repeat(256));
    let events = markdown_parser::events(&source);
    assert_valid_events(&source, &events);
    assert_eq!(
        events
            .iter()
            .filter(|(event, _)| matches!(event, Event::Start(Tag::BlockQuote(_))))
            .count(),
        256,
        "the shared flat grammar must not inherit the native presentation depth limit"
    );
    let flattened: Vec<_> = markdown_parser::parse(&source)
        .iter()
        .flat_map(|node| node.events())
        .collect();
    assert_valid_events(&source, &flattened);
    assert!(
        flattened.iter().any(
            |(event, _)| matches!(event, Event::Text(text) if text.contains("deep-end 中文🙂"))
        )
    );
    let native_html = html(flattened);
    assert!(native_html.contains("deep-end 中文🙂"));
    assert!(native_html.matches("<blockquote>").count() <= 64);
    // Beyond the native limit the intended contract is literal preservation,
    // not exact presentation HTML equality with the unbounded flat stream.
}

#[test]
fn shared_incomplete_editing_fragments_still_roundtrip_balanced_events() {
    for source in [
        "",
        "\n",
        "**",
        "[label](",
        "> - **中文",
        "```rust\nlet x = 1;\n",
        "| a | b |\n| --- |",
        "- [",
        "[ref]: /url\n\n> [ref]",
        "a\0b\r\n🙂",
        "<script>\nalert('literal grammar input');\n</script>\n",
    ] {
        assert_node_roundtrip(source);
    }
}
