//! Pure text transformations. The caller chooses the range and applies one edit.
use std::{cmp::Ordering, collections::HashMap, fmt::Write, sync::LazyLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operation<'a> {
    Deduplicate,
    Duplicates,
    Unique,
    NaturalAsc,
    NaturalDesc,
    NumericAsc,
    NumericDesc,
    Reverse,
    RemoveEmpty,
    Prefix(&'a str),
    Suffix(&'a str),
    Number,
    Join(&'a str),
    Count,
    Upper,
    Lower,
    Capitalize,
    Camel,
    Pascal,
    Snake,
    Kebab,
}

/// A trailing terminator belongs to the last row, not to a phantom empty row.
/// A bare CR, unlike CRLF, is document content.
fn rows(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.split_inclusive('\n').map(|row| {
        if let Some(body) = row.strip_suffix("\r\n") {
            (body, "\r\n")
        } else if let Some(body) = row.strip_suffix('\n') {
            (body, "\n")
        } else {
            (row, "")
        }
    })
}

/// Preserve existing separators, including mixed LF/CRLF. Only new separators
/// explicitly supplied in an affix or join string use the document preference.
pub(crate) fn transform(text: &str, op: Operation<'_>, eol: &str) -> String {
    use Operation::*;
    match op {
        Upper => return text.to_uppercase(),
        Lower => return text.to_lowercase(),
        NaturalAsc | NaturalDesc | NumericAsc | NumericDesc | Reverse => return reorder(text, op),
        _ => {}
    }

    let mut counts = HashMap::new();
    if matches!(op, Deduplicate | Duplicates | Unique | Count) {
        for line in text.lines() {
            *counts.entry(line).or_insert(0usize) += 1;
        }
    }
    let argument = match op {
        Prefix(s) | Suffix(s) | Join(s) => s.replace("\r\n", "\n").replace('\n', eol),
        _ => String::new(),
    };
    let mut out = String::with_capacity(text.len());
    let mut separator = "";
    let mut emitted = false;
    let mut ending = "";
    for (index, (line, terminator)) in rows(text).enumerate() {
        ending = terminator;
        // Remove on first encounter rather than iterating the hash table: even
        // interleaved duplicates are emitted once, in order of first appearance.
        let mut label = None;
        match op {
            Deduplicate | Duplicates | Unique | Count => {
                let Some(n) = counts.remove(line) else {
                    continue;
                };
                if (op == Duplicates && n == 1) || (op == Unique && n != 1) {
                    continue;
                }
                if op == Count {
                    label = Some(n);
                }
            }
            RemoveEmpty if line.trim().is_empty() => continue,
            Number => label = Some(index + 1),
            _ => {}
        }
        out.push_str(separator);
        if let Some(n) = label {
            write!(out, "{n}\t").unwrap();
        }
        if matches!(op, Prefix(_)) {
            out.push_str(&argument);
        }
        match op {
            Capitalize | Camel | Pascal | Snake | Kebab => convert_words(line, op, &mut out),
            _ => out.push_str(line),
        }
        if matches!(op, Suffix(_)) {
            out.push_str(&argument);
        }
        emitted = true;
        separator = if matches!(op, Join(_)) {
            &argument
        } else {
            terminator
        };
    }
    if emitted {
        out.push_str(ending);
    }
    out
}

fn reorder(text: &str, op: Operation<'_>) -> String {
    use Operation::*;
    let mut lines: Vec<_> = text.lines().collect();
    match op {
        Reverse => lines.reverse(),
        NaturalAsc => lines.sort_by(|a, b| natural(a, b)),
        NaturalDesc => lines.sort_by(|a, b| natural(b, a)),
        NumericAsc | NumericDesc => lines.sort_by(|a, b| match (decimal(a), decimal(b)) {
            (Some(a), Some(b)) if op == NumericDesc => b.compare(a),
            (Some(a), Some(b)) => a.compare(b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }),
        _ => unreachable!(),
    }
    // Only move bodies: moving an unterminated last row must never fuse two rows.
    let mut out = String::with_capacity(text.len());
    for (body, (_, ending)) in lines.into_iter().zip(rows(text)) {
        out.push_str(body);
        out.push_str(ending);
    }
    out
}

fn integer(a: &[u8], b: &[u8]) -> Ordering {
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

fn digit_run(bytes: &[u8]) -> (&[u8], &[u8]) {
    let n = bytes.iter().take_while(|c| c.is_ascii_digit()).count();
    let (digits, rest) = bytes.split_at(n);
    let zeros = digits.iter().take_while(|&&c| c == b'0').count();
    (&digits[zeros..], rest)
}

/// Compare UTF-8 lexically except for paired ASCII digit runs. Equivalent
/// spellings such as `item002` and `item2` retain input order in either direction.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while let (Some(x), Some(y)) = (a.first(), b.first()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let (left, rest_a) = digit_run(a);
            let (right, rest_b) = digit_run(b);
            let cmp = integer(left, right);
            if cmp != Ordering::Equal {
                return cmp;
            }
            (a, b) = (rest_a, rest_b);
        } else if x == y {
            (a, b) = (&a[1..], &b[1..]);
        } else {
            return x.cmp(y);
        }
    }
    a.len().cmp(&b.len())
}

/// Canonical decimal parts borrow the input. Trimming trailing fractional
/// zeros makes plain lexical fraction comparison exact, even beyond f64 range.
struct Decimal<'a> {
    negative: bool,
    whole: &'a str,
    fraction: &'a str,
}

fn decimal(line: &str) -> Option<Decimal<'_>> {
    let line = line.trim();
    let body = line.strip_prefix(['+', '-']).unwrap_or(line);
    let (whole, fraction) = body.split_once('.').unwrap_or((body, ""));
    if (whole.is_empty() && fraction.is_empty())
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let whole = whole.trim_start_matches('0');
    let fraction = fraction.trim_end_matches('0');
    Some(Decimal {
        negative: line.starts_with('-') && !(whole.is_empty() && fraction.is_empty()),
        whole,
        fraction,
    })
}

impl Decimal<'_> {
    fn compare(&self, other: Self) -> Ordering {
        if self.negative != other.negative {
            return other.negative.cmp(&self.negative);
        }
        let abs = integer(self.whole.as_bytes(), other.whole.as_bytes())
            .then_with(|| self.fraction.cmp(other.fraction));
        if self.negative { abs.reverse() } else { abs }
    }
}

// Combining marks stay with their base letters. Capitalize preserves all
// intervening punctuation; naming operations join the words of each line.
static WORD: LazyLock<regex::Regex> =
    LazyLock::new(|| regex::Regex::new(r"[\p{L}\p{N}][\p{L}\p{N}\p{M}]*").unwrap());

fn initial_upper(word: &str, out: &mut String) {
    let mut chars = word.chars();
    if let Some(first) = chars.next() {
        out.extend(first.to_uppercase());
        out.push_str(chars.as_str());
    }
}

fn boundary(prev: char, current: char, next: Option<char>) -> bool {
    let uncased = |c: char| c.is_alphabetic() && !c.is_uppercase() && !c.is_lowercase();
    (current.is_uppercase() && (!prev.is_uppercase() || next.is_some_and(char::is_lowercase)))
        || (uncased(prev) && current.is_lowercase())
        || (uncased(current) && (prev.is_uppercase() || prev.is_lowercase() || prev.is_numeric()))
}

fn convert_words(line: &str, op: Operation<'_>, out: &mut String) {
    use Operation::*;
    if op == Capitalize {
        let mut start = 0;
        for word in WORD.find_iter(line) {
            out.push_str(&line[start..word.start()]);
            initial_upper(word.as_str(), out);
            start = word.end();
        }
        out.push_str(&line[start..]);
        return;
    }
    let body = line.trim();
    let mut words = WORD.find_iter(body).peekable();
    if words.peek().is_none() {
        out.push_str(line);
        return;
    }
    out.push_str(&line[..line.len() - line.trim_start().len()]);
    let mut first = true;
    let mut emit = |word: &str| {
        if !first {
            match op {
                Snake => out.push('_'),
                Kebab => out.push('-'),
                _ => {}
            }
        }
        let lower = word.to_lowercase();
        if op == Pascal || (op == Camel && !first) {
            initial_upper(&lower, out);
        } else {
            out.push_str(&lower);
        }
        first = false;
    };
    for word in words {
        let word = word.as_str();
        let mut chars = word.char_indices().peekable();
        let mut prev = chars.next().unwrap().1;
        let mut start = 0;
        while let Some((at, ch)) = chars.next() {
            if boundary(prev, ch, chars.peek().map(|&(_, ch)| ch)) {
                emit(&word[start..at]);
                start = at;
            }
            if ch.is_alphanumeric() {
                prev = ch;
            }
        }
        emit(&word[start..]);
    }
    out.push_str(&line[line.trim_end().len()..]);
}

#[cfg(test)]
mod tests {
    use super::{Operation::*, transform};

    #[test]
    fn exact_groups_keep_first_seen_order_and_count_empty_rows() {
        let text = "乙\n甲\n\n甲\n乙\n甲 \n\nA\na\n";
        assert_eq!(transform(text, Deduplicate, "\n"), "乙\n甲\n\n甲 \nA\na\n");
        assert_eq!(transform(text, Duplicates, "\n"), "乙\n甲\n\n");
        assert_eq!(transform(text, Unique, "\n"), "甲 \nA\na\n");
        assert_eq!(
            transform(text, Count, "\n"),
            "2\t乙\n2\t甲\n2\t\n1\t甲 \n1\tA\n1\ta\n"
        );
        assert_eq!(transform("x\nx\n", Unique, "\n"), "");
        assert_eq!(transform("x\ny\n", Duplicates, "\n"), "");
    }

    #[test]
    fn no_op_does_not_normalize_a_mixed_document() {
        let text = "alpha\r\nbeta\ngamma\r\nlast";
        for op in [
            Deduplicate,
            Unique,
            NaturalAsc,
            NumericAsc,
            RemoveEmpty,
            Prefix(""),
            Suffix(""),
            Lower,
            Camel,
            Snake,
            Kebab,
        ] {
            for eol in ["\n", "\r\n"] {
                assert_eq!(transform(text, op, eol), text, "{op:?}");
            }
        }
    }

    #[test]
    fn filtering_preserves_retained_separators_and_final_termination() {
        assert_eq!(transform("a\r\na\nb\r\nb", Deduplicate, "\n"), "a\r\nb");
        assert_eq!(transform("a\r\na\n", Count, "\r\n"), "2\ta\n");
        assert_eq!(
            transform("\r\na\n\t \n中\r\n　\r\n", RemoveEmpty, "\n"),
            "a\n中\r\n"
        );
        assert_eq!(transform("\n　\r\n\t", RemoveEmpty, "\n"), "");
        assert_eq!(transform("a\rb\r", Reverse, "\n"), "a\rb\r");
    }

    #[test]
    fn decorations_and_join_preserve_real_empty_lines_not_phantom_ones() {
        let text = "a\r\n\n中\r\n";
        assert_eq!(transform(text, Prefix("→"), "\n"), "→a\r\n→\n→中\r\n");
        assert_eq!(transform(text, Suffix("!"), "\n"), "a!\r\n!\n中!\r\n");
        assert_eq!(transform(text, Number, "\n"), "1\ta\r\n2\t\n3\t中\r\n");
        assert_eq!(transform(text, Join(" / "), "\n"), "a /  / 中\r\n");
        assert_eq!(transform("\n\na", Join("|"), "\n"), "||a");
        assert_eq!(transform("a\nb", Join(",\n"), "\r\n"), "a,\r\nb");
        assert_eq!(transform("\r\n", Prefix("#\r\n"), "\n"), "#\n\r\n");
        for op in [
            Number,
            Prefix("!"),
            Suffix("!"),
            Join("!"),
            Reverse,
            Count,
            Pascal,
        ] {
            assert_eq!(transform("", op, "\n"), "");
        }
    }

    #[test]
    fn stable_natural_order_handles_multiple_runs_and_arbitrary_lengths() {
        let text = "图10\r\n图02\n图2\r\n图2a10\n图2a3";
        assert_eq!(
            transform(text, NaturalAsc, "\n"),
            "图02\r\n图2\n图2a3\r\n图2a10\n图10"
        );
        assert_eq!(
            transform(text, NaturalDesc, "\n"),
            "图10\r\n图2a10\n图2a3\r\n图02\n图2"
        );
        assert_eq!(
            transform(text, Reverse, "\n"),
            "图2a3\r\n图2a10\n图2\r\n图02\n图10"
        );
        let big = "9".repeat(1000);
        assert_eq!(
            transform(&format!("v{big}0\nv{big}"), NaturalAsc, "\n"),
            format!("v{big}\nv{big}0")
        );
    }

    #[test]
    fn numeric_order_is_exact_stable_and_keeps_invalid_rows_at_end() {
        let text = "abc\n 2. \n+.51\n-.501\n-0.0\n0\n-.51\n+02.00\n1e2\n.\n";
        assert_eq!(
            transform(text, NumericAsc, "\n"),
            "-.51\n-.501\n-0.0\n0\n+.51\n 2. \n+02.00\nabc\n1e2\n.\n"
        );
        assert_eq!(
            transform(text, NumericDesc, "\n"),
            " 2. \n+02.00\n+.51\n-0.0\n0\n-.501\n-.51\nabc\n1e2\n.\n"
        );
        let big = "9".repeat(1000);
        let tiny = "0".repeat(1000);
        assert_eq!(
            transform(
                &format!("{big}2\n{big}1\n.{tiny}2\n.{tiny}1"),
                NumericAsc,
                "\n"
            ),
            format!(".{tiny}1\n.{tiny}2\n{big}1\n{big}2")
        );
    }

    #[test]
    fn unicode_case_and_capitalization_preserve_punctuation() {
        assert_eq!(
            transform("straße中文!\r\n", Upper, "\n"),
            "STRASSE中文!\r\n"
        );
        assert_eq!(transform("ÉCOLE中文", Lower, "\n"), "école中文");
        assert_eq!(
            transform(" (hello-wORLD)\télan\r\n中文!", Capitalize, "\n"),
            " (Hello-WORLD)\tÉlan\r\n中文!"
        );
    }

    #[test]
    fn names_split_acronyms_keep_digits_and_convert_per_line() {
        let text = "  XMLHttpRequest2_ID  \r\n用户API-Key\n\n";
        assert_eq!(
            transform(text, Camel, "\n"),
            "  xmlHttpRequest2Id  \r\n用户ApiKey\n\n"
        );
        assert_eq!(
            transform(text, Pascal, "\n"),
            "  XmlHttpRequest2Id  \r\n用户ApiKey\n\n"
        );
        assert_eq!(
            transform(text, Snake, "\n"),
            "  xml_http_request2_id  \r\n用户_api_key\n\n"
        );
        assert_eq!(
            transform(text, Kebab, "\n"),
            "  xml-http-request2-id  \r\n用户-api-key\n\n"
        );
        assert_eq!(
            transform("Cafe\u{301}URL中文\n \t\n---", Snake, "\n"),
            "cafe\u{301}_url_中文\n \t\n---"
        );
    }
}
