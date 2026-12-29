//! Assemble one undoable change, without allocating a String for each hit.
use super::{Range, Tools};

const OUTPUT: usize = 128 * 1024 * 1024;
const METADATA: usize = 32 * 1024 * 1024;
// A small byte result consisting mostly of newlines can still require a
// multi-gigabyte line index. Include offsets, fingerprints and visual rows.
const INDEX_LINES: usize = 2 * 1024 * 1024;
const LIMIT: &str = "替换结果或匹配数超限，请缩小范围 / Replacement output or hit count too large; narrow the search";

pub(super) struct Plan {
    pub range: Range<usize>,
    pub inserted: String,
    pub edits: Vec<(Range<usize>, usize)>,
}

pub(super) fn plan(
    tools: &Tools,
    text: &str,
    single: Option<&Range<usize>>,
    cancelled: impl Fn() -> bool,
) -> Result<Option<Plan>, String> {
    let matcher = tools.matcher.as_ref().expect("prepared matcher");
    let replacement = &tools.replacement;
    let references = if tools.regex {
        replacement.matches('$').count()
    } else {
        0
    };
    let mut inserted = String::new();
    let mut edits = Vec::new();
    let mut span = 0..0;
    let mut add = |caps: regex::Captures<'_>| -> Result<(), String> {
        if cancelled() {
            return Err("已取消 / Canceled".into());
        }
        let hit = caps.get(0).unwrap().range();
        if edits.is_empty() {
            span = hit.start..hit.start;
        }
        let gap = &text[span.end..hit.start];
        // Each capture reference can expand to at most the full match.
        // Check before regex allocates, including unchanged bytes between hits.
        let extra = gap
            .len()
            .saturating_add(replacement.len())
            .saturating_add(references.saturating_mul(hit.len()));
        if inserted.len().saturating_add(extra) > OUTPUT
            || edits.len() >= METADATA / std::mem::size_of::<(Range<usize>, usize)>()
        {
            return Err(LIMIT.into());
        }
        inserted.try_reserve(extra).map_err(|_| LIMIT)?;
        edits.try_reserve(1).map_err(|_| LIMIT)?;
        inserted.push_str(gap);
        let start = inserted.len();
        if references == 0 {
            inserted.push_str(replacement);
        } else {
            caps.expand(replacement, &mut inserted);
        }
        span.end = hit.end;
        edits.push((hit, inserted.len() - start));
        Ok(())
    };
    if let Some(range) = single {
        if let Some(caps) = matcher.captures_at(text, range.start)
            && caps.get(0).unwrap().range() == *range
        {
            add(caps)?;
        }
    } else {
        for caps in matcher.captures_iter(text) {
            add(caps)?;
        }
    }
    if cancelled() || edits.is_empty() {
        return Ok(None);
    }
    let size = (text.len() - span.len()).saturating_add(inserted.len());
    if single.is_none() && size > OUTPUT {
        return Err(LIMIT.into());
    }
    if size >= INDEX_LINES {
        let mut lines = 1;
        for part in [&text[..span.start], &inserted, &text[span.end..]] {
            for chunk in part.as_bytes().chunks(256 * 1024) {
                if cancelled() {
                    return Ok(None);
                }
                lines += chunk.iter().filter(|&&b| b == b'\n').count();
                if lines > INDEX_LINES {
                    return Err(LIMIT.into());
                }
            }
        }
    }
    Ok(Some(Plan {
        range: span,
        inserted,
        edits,
    }))
}
