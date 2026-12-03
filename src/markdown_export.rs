//! Standalone HTML export for the Markdown workspace.
//!
//! [`to_html`] renders the buffer as one self-contained page: the stylesheet is
//! embedded, no external asset is referenced, and every piece of source text is
//! escaped, so raw HTML in the document is displayed instead of executed.
use std::collections::HashMap;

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

/// Opening tags of the six ATX heading levels, indexed by nesting depth.
const HEADING_TAGS: [&str; 7] = ["", "1", "2", "3", "4", "5", "6"];

/// URL prefixes that must never become a link or image target. Leading
/// whitespace and control characters are removed before matching, so
/// `java\nscript:` cannot slip through.
const BLOCKED_SCHEMES: [&str; 3] = ["javascript:", "data:", "vbscript:"];

/// Anchor names already handed out, mapped to the next numeric suffix.
type Slugs = HashMap<String, usize>;

/// Renders `markdown` as a self-contained HTML document titled `title`.
///
/// The document embeds a small stylesheet with light and dark variants and
/// references no external resource. All text is escaped, `javascript:` and
/// `data:` targets are dropped, and an empty source still yields a valid,
/// titled document.
pub(crate) fn to_html(markdown: &str, title: &str) -> String {
    let mut body = String::new();
    render_blocks(&parse_blocks(markdown), &mut body, &mut Slugs::new());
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

// ---------------------------------------------------------------------------
// Block structure
// ---------------------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
enum Block {
    Heading { level: usize, text: String },
    Paragraph(String),
    Code { language: String, body: String },
    List(List),
    Quote(Vec<Block>),
    Rule,
    Table(Table),
}

#[derive(Debug, PartialEq, Eq)]
struct List {
    ordered: bool,
    start: u64,
    items: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct Table {
    align: Vec<Align>,
    head: Vec<String>,
    rows: Vec<Vec<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Left,
    Center,
    Right,
    Unset,
}

/// Start of a list item: the marker kind, its number and the byte offset where
/// the item text begins.
#[derive(Clone, Copy)]
struct ItemStart {
    ordered: bool,
    number: u64,
    text_at: usize,
}

/// Maximum nesting parsed for quotes. Deeper markers degrade to plain text so
/// crafted input cannot exhaust the stack.
const MAX_NESTING: usize = 16;

fn parse_blocks(source: &str) -> Vec<Block> {
    let lines: Vec<&str> = source.lines().collect();
    parse_lines(&lines, 0)
}

fn parse_lines(lines: &[&str], depth: usize) -> Vec<Block> {
    let mut blocks = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        if line.trim().is_empty() {
            index += 1;
            continue;
        }
        if let Some(fence) = open_fence(line) {
            let (language, body, next) = consume_fence(lines, index, fence);
            blocks.push(Block::Code { language, body });
            index = next;
            continue;
        }
        if let Some((level, text)) = heading(line) {
            blocks.push(Block::Heading { level, text });
            index += 1;
            continue;
        }
        if is_rule(line) {
            blocks.push(Block::Rule);
            index += 1;
            continue;
        }
        if quote_prefix(line).is_some() {
            if depth >= MAX_NESTING {
                blocks.push(Block::Paragraph(line.to_string()));
                index += 1;
                continue;
            }
            let (inner, next) = consume_quote(lines, index);
            blocks.push(Block::Quote(parse_lines(&inner, depth + 1)));
            index = next;
            continue;
        }
        if let Some(item) = item_start(line) {
            let (list, next) = consume_list(lines, index, item);
            blocks.push(Block::List(list));
            index = next;
            continue;
        }
        if let Some((table, next)) = table_at(lines, index) {
            blocks.push(Block::Table(table));
            index = next;
            continue;
        }
        let (text, next) = consume_paragraph(lines, index);
        blocks.push(Block::Paragraph(text));
        index = next;
    }
    blocks
}

fn open_fence(line: &str) -> Option<&'static str> {
    let trimmed = line.trim_start();
    if trimmed.starts_with("```") {
        Some("```")
    } else if trimmed.starts_with("~~~") {
        Some("~~~")
    } else {
        None
    }
}

/// Consumes a fenced block. An unterminated fence runs to the end of the
/// document, which keeps the remaining text inside a `<pre>` instead of
/// inventing markup for it.
fn consume_fence(lines: &[&str], start: usize, fence: &str) -> (String, String, usize) {
    let opening = lines[start].trim_start();
    let language = fence_language(&opening[fence.len()..]);
    let mut body = String::new();
    let mut index = start + 1;
    while index < lines.len() {
        let line = lines[index];
        if line.trim_start().starts_with(fence) {
            index += 1;
            break;
        }
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str(line);
        index += 1;
    }
    (language, body, index)
}

/// Keeps only the characters a `language-*` class may safely contain.
fn fence_language(info: &str) -> String {
    let token = info
        .split(|c: char| c.is_whitespace() || c == ',')
        .next()
        .unwrap_or("");
    token
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '+' | '#'))
        .collect()
}

fn heading(line: &str) -> Option<(usize, String)> {
    let trimmed = line.trim_start();
    if line.len() - trimmed.len() > 3 {
        return None;
    }
    let level = trimmed.bytes().take_while(|b| *b == b'#').count();
    if level == 0 || level > HEADING_TAGS.len() - 1 {
        return None;
    }
    let rest = &trimmed[level..];
    if rest.is_empty() {
        return Some((level, String::new()));
    }
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    Some((level, strip_closing_hashes(rest).to_string()))
}

/// Drops an optional CommonMark closing sequence such as `# Title ###`.
fn strip_closing_hashes(text: &str) -> &str {
    let trimmed = text.trim();
    let stripped = trimmed.trim_end_matches('#');
    if stripped.len() == trimmed.len()
        || !(stripped.is_empty() || stripped.ends_with(' ') || stripped.ends_with('\t'))
    {
        return trimmed;
    }
    stripped.trim_end()
}

fn is_rule(line: &str) -> bool {
    let compact: String = line.chars().filter(|c| *c != ' ' && *c != '\t').collect();
    if compact.len() < 3 {
        return false;
    }
    let mut chars = compact.chars();
    let first = chars.next().unwrap_or_default();
    matches!(first, '-' | '*' | '_') && chars.all(|c| c == first)
}

fn quote_prefix(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix('>')?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

fn consume_quote<'a>(lines: &[&'a str], start: usize) -> (Vec<&'a str>, usize) {
    let mut inner = Vec::new();
    let mut index = start;
    while let Some(line) = lines.get(index) {
        match quote_prefix(line) {
            Some(rest) => {
                inner.push(rest);
                index += 1;
            }
            None => break,
        }
    }
    (inner, index)
}

fn item_start(line: &str) -> Option<ItemStart> {
    let trimmed = line.trim_start();
    let indent = line.len() - trimmed.len();
    let bytes = trimmed.as_bytes();
    let (ordered, number, marker_len) = match bytes.first()? {
        b'-' | b'*' | b'+' => (false, 1, 1),
        b'0'..=b'9' => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            let delimiter = *bytes.get(digits)?;
            if delimiter != b'.' && delimiter != b')' {
                return None;
            }
            let number = trimmed.get(..digits)?.parse().ok()?;
            (true, number, digits + 1)
        }
        _ => return None,
    };
    let after = trimmed.get(marker_len..)?;
    let spaces = after.len() - after.trim_start_matches([' ', '\t']).len();
    if spaces == 0 {
        return None;
    }
    Some(ItemStart {
        ordered,
        number,
        text_at: indent + marker_len + spaces,
    })
}

fn consume_list(lines: &[&str], start: usize, first: ItemStart) -> (List, usize) {
    let mut items: Vec<String> = Vec::new();
    let mut number = first.number;
    let mut index = start;
    while let Some(line) = lines.get(index) {
        if line.trim().is_empty() {
            break;
        }
        match item_start(line) {
            Some(item) if item.ordered == first.ordered => {
                if items.is_empty() {
                    number = item.number;
                }
                items.push(line[item.text_at..].to_string());
                index += 1;
            }
            _ if !items.is_empty() && line.starts_with([' ', '\t']) && !starts_block(line) => {
                if let Some(last) = items.last_mut() {
                    last.push('\n');
                    last.push_str(line.trim());
                }
                index += 1;
            }
            _ => break,
        }
    }
    (
        List {
            ordered: first.ordered,
            start: number,
            items,
        },
        index,
    )
}

fn starts_block(line: &str) -> bool {
    open_fence(line).is_some()
        || heading(line).is_some()
        || is_rule(line)
        || quote_prefix(line).is_some()
        || item_start(line).is_some()
}

fn consume_paragraph(lines: &[&str], start: usize) -> (String, usize) {
    let mut text = String::new();
    let mut index = start;
    while let Some(line) = lines.get(index) {
        if line.trim().is_empty() {
            break;
        }
        if !text.is_empty() && (starts_block(line) || table_at(lines, index).is_some()) {
            break;
        }
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(line);
        index += 1;
    }
    (text, index)
}

// ---------------------------------------------------------------------------
// Tables
// ---------------------------------------------------------------------------

fn table_at(lines: &[&str], index: usize) -> Option<(Table, usize)> {
    let header = lines.get(index)?;
    if !header.contains('|') {
        return None;
    }
    let align = parse_alignments(lines.get(index + 1)?)?;
    let head = split_row(header);
    if head.len() != align.len() {
        return None;
    }
    let mut rows = Vec::new();
    let mut next = index + 2;
    while let Some(line) = lines.get(next) {
        if line.trim().is_empty() || !line.contains('|') {
            break;
        }
        let mut cells = split_row(line);
        cells.resize(align.len(), String::new());
        cells.truncate(align.len());
        rows.push(cells);
        next += 1;
    }
    Some((Table { align, head, rows }, next))
}

fn parse_alignments(line: &str) -> Option<Vec<Align>> {
    if !line.contains('|') {
        return None;
    }
    let mut align = Vec::new();
    for cell in split_row(line) {
        let cell = cell.trim();
        let left = cell.starts_with(':');
        let right = cell.ends_with(':');
        let dashes = cell.trim_start_matches(':').trim_end_matches(':');
        if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') {
            return None;
        }
        align.push(match (left, right) {
            (true, true) => Align::Center,
            (true, false) => Align::Left,
            (false, true) => Align::Right,
            (false, false) => Align::Unset,
        });
    }
    if align.is_empty() { None } else { Some(align) }
}

/// Splits one table row on unescaped pipes that are outside inline code.
fn split_row(line: &str) -> Vec<String> {
    let trimmed = line.trim();
    let inner = trimmed.strip_prefix('|').unwrap_or(trimmed);
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut in_code = false;
    let mut escaped = false;
    for ch in inner.chars() {
        if escaped {
            if ch != '|' && ch != '\\' {
                cell.push('\\');
            }
            cell.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '`' => {
                in_code = !in_code;
                cell.push(ch);
            }
            '|' if !in_code => {
                cells.push(cell.trim().to_string());
                cell.clear();
            }
            _ => cell.push(ch),
        }
    }
    if escaped {
        cell.push('\\');
    }
    cells.push(cell.trim().to_string());
    if trimmed.ends_with('|') && cells.len() > 1 && cells.last().is_some_and(String::is_empty) {
        cells.pop();
    }
    cells
}

// ---------------------------------------------------------------------------
// Block rendering
// ---------------------------------------------------------------------------

fn render_blocks(blocks: &[Block], out: &mut String, slugs: &mut Slugs) {
    for block in blocks {
        match block {
            Block::Heading { level, text } => {
                let id = slug(text, slugs);
                let tag = HEADING_TAGS[*level];
                out.push_str("<h");
                out.push_str(tag);
                out.push_str(" id=\"");
                push_escaped(out, &id);
                out.push_str("\">");
                inline(out, text, true);
                out.push_str("</h");
                out.push_str(tag);
                out.push_str(">\n");
            }
            Block::Paragraph(text) => render_paragraph(out, text),
            Block::Code { language, body } => {
                out.push_str("<pre><code");
                if !language.is_empty() {
                    out.push_str(" class=\"language-");
                    push_escaped(out, language);
                    out.push('"');
                }
                out.push('>');
                push_escaped(out, body);
                out.push_str("\n</code></pre>\n");
            }
            Block::List(list) => {
                let tag = if list.ordered { "ol" } else { "ul" };
                out.push('<');
                out.push_str(tag);
                if list.ordered && list.start != 1 {
                    out.push_str(" start=\"");
                    out.push_str(&list.start.to_string());
                    out.push('"');
                }
                out.push_str(">\n");
                for item in &list.items {
                    out.push_str("<li>");
                    inline(out, item, true);
                    out.push_str("</li>\n");
                }
                out.push_str("</");
                out.push_str(tag);
                out.push_str(">\n");
            }
            Block::Quote(inner) => {
                out.push_str("<blockquote>\n");
                render_blocks(inner, out, slugs);
                out.push_str("</blockquote>\n");
            }
            Block::Rule => out.push_str("<hr>\n"),
            Block::Table(table) => render_table(out, table),
        }
    }
}

fn render_paragraph(out: &mut String, text: &str) {
    out.push_str("<p>");
    let lines: Vec<&str> = text.split('\n').collect();
    let last = lines.len().saturating_sub(1);
    for (index, line) in lines.iter().enumerate() {
        let trailing = line.len() - line.trim_end_matches(' ').len();
        if index > 0 {
            out.push('\n');
        }
        inline(out, line.trim_end_matches(' '), true);
        if trailing >= 2 && index < last {
            out.push_str("<br>");
        }
    }
    out.push_str("</p>\n");
}

fn render_table(out: &mut String, table: &Table) {
    out.push_str("<table>\n<thead>\n<tr>");
    for (index, cell) in table.head.iter().enumerate() {
        out.push_str("<th");
        push_align(out, table.align.get(index).copied().unwrap_or(Align::Unset));
        out.push('>');
        inline(out, cell, true);
        out.push_str("</th>");
    }
    out.push_str("</tr>\n</thead>\n");
    if !table.rows.is_empty() {
        out.push_str("<tbody>\n");
        for row in &table.rows {
            out.push_str("<tr>");
            for (index, cell) in row.iter().enumerate() {
                out.push_str("<td");
                push_align(out, table.align.get(index).copied().unwrap_or(Align::Unset));
                out.push('>');
                inline(out, cell, true);
                out.push_str("</td>");
            }
            out.push_str("</tr>\n");
        }
        out.push_str("</tbody>\n");
    }
    out.push_str("</table>\n");
}

fn push_align(out: &mut String, align: Align) {
    let style = match align {
        Align::Left => " style=\"text-align:left\"",
        Align::Center => " style=\"text-align:center\"",
        Align::Right => " style=\"text-align:right\"",
        Align::Unset => "",
    };
    out.push_str(style);
}

// ---------------------------------------------------------------------------
// Inline rendering
// ---------------------------------------------------------------------------

fn inline(out: &mut String, text: &str, allow_links: bool) {
    let mut index = 0;
    while index < text.len() {
        let rest = &text[index..];
        let ch = rest.chars().next().unwrap_or_default();
        match ch {
            '\\' => index += escape_literal(out, rest),
            '`' => index += code_span(out, rest),
            '!' if rest.starts_with("![") => index += image(out, rest),
            '[' if allow_links => index += link(out, rest),
            '~' if rest.starts_with("~~") => index += emphasis(out, rest, "~~", "del", allow_links),
            '*' if rest.starts_with("**") => {
                index += emphasis(out, rest, "**", "strong", allow_links)
            }
            '*' => index += emphasis(out, rest, "*", "em", allow_links),
            _ => {
                push_char_escaped(out, ch);
                index += ch.len_utf8();
            }
        }
    }
}

/// Renders a backslash-escaped punctuation character and returns how many
/// bytes of `rest` were consumed.
fn escape_literal(out: &mut String, rest: &str) -> usize {
    let mut chars = rest.chars();
    chars.next();
    match chars.next() {
        Some(next) if next.is_ascii_punctuation() => {
            push_char_escaped(out, next);
            1 + next.len_utf8()
        }
        _ => {
            out.push('\\');
            1
        }
    }
}

fn backtick_run(text: &str) -> usize {
    text.bytes().take_while(|byte| *byte == b'`').count()
}

/// Finds a backtick run of exactly `width` backticks, returning its byte offset.
fn find_backticks(text: &str, width: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'`' {
            let run = backtick_run(&text[index..]);
            if run == width {
                return Some(index);
            }
            index += run;
        } else {
            index += 1;
        }
    }
    None
}

fn code_span(out: &mut String, rest: &str) -> usize {
    let width = backtick_run(rest);
    let after = &rest[width..];
    let Some(close) = find_backticks(after, width) else {
        for _ in 0..width {
            out.push('`');
        }
        return width;
    };
    let mut code = after[..close].replace('\n', " ");
    if code.len() > 1 && code.starts_with(' ') && code.ends_with(' ') && !code.trim().is_empty() {
        code = code[1..code.len() - 1].to_string();
    }
    out.push_str("<code>");
    push_escaped(out, &code);
    out.push_str("</code>");
    width + close + width
}

/// Finds the byte offset of the first single `*` in `text`, ignoring runs of
/// several asterisks (those belong to `**` emphasis).
fn find_single_star(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'*' {
            let run = bytes[index..]
                .iter()
                .take_while(|byte| **byte == b'*')
                .count();
            if run == 1 {
                return Some(index);
            }
            index += run;
        } else {
            index += 1;
        }
    }
    None
}

fn emphasis(out: &mut String, rest: &str, marker: &str, tag: &str, allow_links: bool) -> usize {
    let width = marker.len();
    let inner = &rest[width..];
    let close = if marker == "*" {
        find_single_star(inner)
    } else {
        inner.find(marker)
    };
    let Some(close) = close else {
        out.push_str(marker);
        return width;
    };
    let content = &inner[..close];
    if !valid_emphasis(content) {
        out.push_str(marker);
        return width;
    }
    out.push('<');
    out.push_str(tag);
    out.push('>');
    inline(out, content, allow_links);
    out.push_str("</");
    out.push_str(tag);
    out.push('>');
    2 * width + close
}

fn valid_emphasis(content: &str) -> bool {
    !content.is_empty()
        && !content.starts_with(char::is_whitespace)
        && !content.ends_with(char::is_whitespace)
}

/// Finds the closing `]` of a link or image label. Nested brackets and code
/// spans inside the label are skipped.
fn label_end(text: &str) -> Option<usize> {
    let mut depth = 1usize;
    let mut in_code = false;
    let mut escaped = false;
    for (index, ch) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '`' => in_code = !in_code,
            '[' if !in_code => depth += 1,
            ']' if !in_code => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// Parses `(destination)` and returns the destination plus the bytes consumed,
/// including both parentheses.
fn parse_destination(text: &str) -> Option<(String, usize)> {
    let mut depth = 0usize;
    let mut end = None;
    for (index, ch) in text.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end = Some(index);
                    break;
                }
            }
            _ => {}
        }
    }
    let end = end?;
    let inner = text.get(1..end)?.trim();
    let destination = if let Some(rest) = inner.strip_prefix('<') {
        rest.split_once('>').map_or(inner, |(inner, _)| inner)
    } else {
        inner.split_whitespace().next().unwrap_or("")
    };
    Some((destination.to_string(), end + 1))
}

/// Splits `[label](destination)` into its parts and reports how many bytes were
/// consumed from `rest`.
fn link_parts(rest: &str, opener: &str) -> Option<(String, String, usize)> {
    let after = rest.get(opener.len()..)?;
    let close = label_end(after)?;
    let label = &after[..close];
    let tail = after.get(close + 1..)?;
    if !tail.starts_with('(') {
        return None;
    }
    let (destination, consumed) = parse_destination(tail)?;
    Some((
        label.to_string(),
        destination,
        opener.len() + close + 1 + consumed,
    ))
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

fn image(out: &mut String, rest: &str) -> usize {
    let Some((label, destination, consumed)) = link_parts(rest, "![") else {
        out.push('!');
        return 1;
    };
    let alt = label.replace(['*', '~', '`'], "");
    match sanitize_url(&destination) {
        Some(source) => {
            out.push_str("<img src=\"");
            push_escaped(out, &source);
            out.push_str("\" alt=\"");
            push_escaped(out, &alt);
            out.push_str("\" loading=\"lazy\">");
        }
        None => push_escaped(out, &alt),
    }
    consumed
}

fn link(out: &mut String, rest: &str) -> usize {
    let Some((label, destination, consumed)) = link_parts(rest, "[") else {
        out.push('[');
        return 1;
    };
    match sanitize_url(&destination) {
        Some(href) => {
            out.push_str("<a href=\"");
            push_escaped(out, &href);
            out.push_str("\" rel=\"noopener noreferrer\">");
            inline(out, &label, false);
            out.push_str("</a>");
        }
        None => inline(out, &label, false),
    }
    consumed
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
    let entry = slugs.entry(base.clone()).or_insert(0);
    let slug = if *entry == 0 {
        base
    } else {
        format!("{base}-{entry}")
    };
    *entry += 1;
    slug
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
        assert!(
            html.contains("println!(&quot;&lt;b&gt;&amp;&quot;);"),
            "{html}"
        );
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
        assert!(
            html.contains("<img src=\"images/logo.png#v2\" alt=\"logo\" loading=\"lazy\">"),
            "{html}"
        );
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
            "| Left | Center | Right |\n| :--- | :---: | ---: |\n| a | **b** | `c|d` |\n| <x> | 2 | 3 |",
        );
        assert!(html.contains("<table>"), "{html}");
        assert!(
            html.contains("<th style=\"text-align:left\">Left</th>"),
            "{html}"
        );
        assert!(
            html.contains("<th style=\"text-align:center\">Center</th>"),
            "{html}"
        );
        assert!(
            html.contains("<th style=\"text-align:right\">Right</th>"),
            "{html}"
        );
        assert!(
            html.contains("<td style=\"text-align:left\">a</td>"),
            "{html}"
        );
        assert!(
            html.contains("<td style=\"text-align:center\"><strong>b</strong></td>"),
            "{html}"
        );
        assert!(
            html.contains("<td style=\"text-align:right\"><code>c|d</code></td>"),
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
        assert_eq!(html.matches("<hr>").count(), 2, "{html}");
        assert!(!html.contains("<em>"), "{html}");
    }

    #[test]
    fn pathological_quote_nesting_degrades_instead_of_overflowing() {
        let html = body(&format!("{} deep", "> ".repeat(4_000)));
        assert!(html.contains("deep"), "{html}");
        assert!(
            html.matches("<blockquote>").count() <= MAX_NESTING,
            "{html}"
        );
    }

    #[test]
    fn paragraphs_hard_breaks_and_literal_br() {
        let html = body("a  \nb\n\nc <br> d");
        assert!(html.contains("<p>a<br>\nb</p>"), "{html}");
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
        assert!(!html.contains("javascript:"), "{html}");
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
