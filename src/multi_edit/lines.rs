use super::*;

// Separate just the *last* terminator of a logical line block. Swapping
// contents rather than the separators also works at an unterminated EOF.
fn split(s: &str) -> (&str, &str) {
    let body = s
        .strip_suffix("\r\n")
        .or_else(|| s.strip_suffix('\n'))
        .unwrap_or(s);
    (body, &s[body.len()..])
}

struct Change {
    range: Range<usize>,
    inserted: String,
    selection: Range<usize>, // characters, after edit
}

fn plan(text: &str, selected: Range<usize>, action: Action, newline: &str) -> Option<Change> {
    let span = line_commands::line_span(text, selected.clone());
    let block = &text[span.clone()];
    let (body, ending) = split(block);
    let mut first = text[..span.start].chars().count();
    let mut after_len = block.chars().count();
    let (range, inserted) = match action {
        DuplicateLineUp | DuplicateLineDown => {
            let (at, value) = if ending.is_empty() {
                (span.end, format!("{newline}{body}"))
            } else {
                (span.start, block.to_owned())
            };
            if action == DuplicateLineDown {
                first += value.chars().count();
            }
            (at..at, value)
        }
        MoveLineUp if span.start > 0 => {
            let prev = line_commands::line_span(text, span.start - 1..span.start);
            let (other, separator) = split(&text[prev.clone()]);
            first -= text[prev.clone()].chars().count();
            after_len = body.chars().count() + separator.len();
            (
                prev.start..span.end,
                format!("{body}{separator}{other}{ending}"),
            )
        }
        MoveLineDown if !ending.is_empty() => {
            let next = line_commands::line_span(text, span.end..span.end);
            let (other, separator) = split(&text[next.clone()]);
            first += other.chars().count() + ending.len();
            after_len = body.chars().count() + separator.len();
            (
                span.start..next.end,
                format!("{other}{ending}{body}{separator}"),
            )
        }
        _ => return None,
    };
    let offset = |byte| {
        if byte == span.end && !ending.is_empty() {
            first + after_len
        } else {
            first + text[span.start..byte].chars().count().min(after_len)
        }
    };
    Some(Change {
        range,
        inserted,
        selection: offset(selected.start)..offset(selected.end),
    })
}

pub(super) fn apply(
    file: &mut LoadedFile,
    ctx: &egui::Context,
    selected: Range<usize>,
    action: Action,
) {
    let text = file.draft_text.as_deref().unwrap();
    let Some(change) = plan(text, selected, action, newline(file)) else {
        return;
    };
    let mut cursor = CCursorRange::two(
        CCursor::new(change.selection.start),
        CCursor::new(change.selection.end),
    );
    if file
        .editor_state
        .cursor
        .is_some_and(|c| c.primary.index < c.secondary.index)
    {
        std::mem::swap(&mut cursor.primary, &mut cursor.secondary);
    }
    file.editor_state.multi = State::default();
    crate::text_tools::replace_range_with_cursor(
        file,
        ctx,
        change.range,
        change.inserted,
        Some(cursor),
    );
    set_primary(file, cursor);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotate_logical_lines_and_keep_separators_and_selection() {
        let original = "头\r\nabc\n末";
        let mut value = original.to_owned();
        let change = plan(&value, 5..9, MoveLineDown, "\n").unwrap();
        value.replace_range(change.range, &change.inserted);
        assert_eq!(value, "头\r\n末\nabc");
        assert_eq!(change.selection, 5..8);
        let change = plan(&value, 9..12, MoveLineUp, "\n").unwrap();
        value.replace_range(change.range, &change.inserted);
        assert_eq!(value, original);
        assert_eq!(change.selection, 3..6);
        assert!(plan(&value, 0..0, MoveLineUp, "\n").is_none());
        assert!(plan(&value, 9..9, MoveLineDown, "\n").is_none());
    }

    #[test]
    fn duplicate_multiline_and_empty_tail() {
        for (action, expected) in [(DuplicateLineDown, 6..9), (DuplicateLineUp, 3..6)] {
            let mut value = "a\r\nb\r\nc".to_owned();
            let change = plan(&value, 3..6, action, "\r\n").unwrap();
            value.replace_range(change.range, &change.inserted);
            assert_eq!(value, "a\r\nb\r\nb\r\nc");
            assert_eq!(change.selection, expected);
        }
        let mut value = "a\r\nb\r\nc".to_owned();
        let change = plan(&value, 3..7, DuplicateLineDown, "\r\n").unwrap();
        value.replace_range(change.range, &change.inserted);
        assert_eq!(value, "a\r\nb\r\nc\r\nb\r\nc");
        assert_eq!(change.selection, 9..13);
        let mut value = "a\r\n".to_owned();
        let change = plan(&value, 3..3, MoveLineUp, "\r\n").unwrap();
        value.replace_range(change.range, &change.inserted);
        assert_eq!(value, "\r\na");
        assert_eq!(change.selection, 0..0);
    }
}
