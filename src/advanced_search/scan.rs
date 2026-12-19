//! A scan reads one immutable working copy at a time. Display limits never
//! apply to counts, replacement, or extraction, which run independent scans.
use super::*;
use regex::{Regex, RegexBuilder};

pub(super) const PREVIEW_LIMIT: usize = 20_000;
const OUTPUT_LIMIT: usize = 128 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Results {
    pub rows: Vec<Row>,
    pub count: usize,
    pub tabs: usize,
}

pub(super) struct Row {
    pub tab: usize,
    pub line: usize,
    pub column: usize,
    pub characters: Range<usize>,
    pub preview: String,
}

pub(super) struct Change {
    pub preview: Vec<(usize, String, String)>,
    pub range: Range<usize>,
    pub inserted: String,
    pub prepared: Option<Box<crate::large_editor::PreparedReplacement>>,
    pub marks: Vec<(Range<usize>, usize)>,
    pub count: usize,
}

#[derive(Default)]
pub(super) struct Output {
    pub results: Results,
    pub extracted: String,
    pub records: usize,
    pub change: Option<Change>,
}

pub(super) struct Scan {
    matcher: Regex,
    group: usize,
    options: Options,
    pub output: Output,
    canceled: Arc<AtomicBool>,
}

fn check_size(size: usize) -> Result<(), String> {
    if size > OUTPUT_LIMIT {
        Err("输出超过 128 MiB，请缩小范围 / Output exceeds 128 MiB; narrow the search".into())
    } else {
        Ok(())
    }
}

impl Output {
    fn append(&mut self, record: &str, kind: Extract) -> Result<(), String> {
        // Line records already include their terminator. Captures are values:
        // even empty or newline-terminated values need a separate delimiter.
        let separate =
            self.records > 0 && (kind == Extract::Capture || !self.extracted.ends_with('\n'));
        check_size(self.extracted.len() + record.len() + usize::from(separate))?;
        if separate {
            self.extracted.push('\n');
        }
        self.extracted.push_str(record);
        self.records += 1;
        Ok(())
    }
}

impl Scan {
    pub fn new(
        options: Options,
        action: Action,
        canceled: Arc<AtomicBool>,
    ) -> Result<Self, String> {
        if options.query.is_empty() {
            return Err("请输入查找内容 / Enter a search term".into());
        }
        let mut pattern = if options.regex {
            options.query.clone()
        } else {
            regex::escape(&options.query)
        };
        if options.word {
            // Assert non-word neighbours rather than requiring both ends of
            // the match itself to be word characters (e.g. C++).
            pattern = format!(r"\b{{start-half}}(?:{pattern})\b{{end-half}}");
        }
        let matcher = RegexBuilder::new(&pattern)
            .case_insensitive(options.ignore_case)
            .build()
            .map_err(|e| e.to_string())?;
        let mut group = 0;
        if matches!(action, Action::Extract(_)) && options.extract == Extract::Capture {
            let name = options.group.trim();
            group = name
                .parse::<usize>()
                .ok()
                .filter(|&n| n < matcher.captures_len())
                .or_else(|| matcher.capture_names().position(|n| n == Some(name)))
                .ok_or_else(|| "无此捕获组 / Unknown capture group".to_owned())?;
        }
        Ok(Self {
            matcher,
            group,
            options,
            output: Output::default(),
            canceled,
        })
    }

    fn check(&self) -> Result<(), String> {
        if self.canceled.load(Ordering::Relaxed) {
            Err("已取消 / Canceled".into())
        } else {
            Ok(())
        }
    }

    pub fn document(
        &mut self,
        tab: usize,
        target: &Target,
        source: &str,
        action: Action,
    ) -> Result<(), String> {
        self.check()?;
        let range = target.range.clone();
        let text = source.get(range.clone()).ok_or_else(|| STALE.to_owned())?;
        let mut offset = 0;
        let mut line = 1;
        let mut character = 0;
        let mut column = 1;
        let mut line_hit = false;
        let mut line_at = 0;
        let mut inserted = String::new();
        let references = if self.options.regex && action == Action::Replace {
            self.options.replacement.matches('$').count()
        } else {
            0
        };
        let mut marks = Vec::new();
        let mut preview = Vec::new();
        let mut preview_offset = 0;
        let capture = self.options.extract == Extract::Capture;
        let mut locations = self.matcher.capture_locations();
        let mut matches = self.matcher.find_iter(text);
        // For selection-only searches also check real neighbours at the two
        // clipped boundaries. Don't report a selected prefix as a whole word.
        let edge = if self.options.word && range.len() != source.len() {
            Some(Regex::new(r"\w").unwrap())
        } else {
            None
        };
        let left_word = edge.as_ref().is_some_and(|re| {
            source[..range.start]
                .chars()
                .next_back()
                .is_some_and(|c| re.is_match(c.encode_utf8(&mut [0; 4])))
        });
        let right_word = edge.as_ref().is_some_and(|re| {
            source[range.end..]
                .chars()
                .next()
                .is_some_and(|c| re.is_match(c.encode_utf8(&mut [0; 4])))
        });
        let before = self.output.results.count;
        for found in &mut matches {
            self.check()?;
            if (left_word && found.start() == 0) || (right_word && found.end() == text.len()) {
                continue;
            }
            self.output.results.count += 1;
            match action {
                Action::Find => {
                    if self.output.results.rows.len() >= PREVIEW_LIMIT {
                        continue;
                    }
                    let start = range.start + found.start();
                    let skipped = &source[offset..start];
                    character += skipped.chars().count();
                    line += skipped.bytes().filter(|&b| b == b'\n').count();
                    if let Some((_, tail)) = skipped.rsplit_once('\n') {
                        column = 1 + tail.chars().count();
                    } else {
                        column += skipped.chars().count();
                    }
                    offset = start;
                    // Bound the work even for many hits on a single huge line.
                    let mut preview: String = source[..start]
                        .chars()
                        .rev()
                        .take(36)
                        .take_while(|&c| c != '\n')
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect();
                    preview.extend(
                        source[start..]
                            .chars()
                            .take(110)
                            .take_while(|&c| c != '\n' && c != '\r'),
                    );
                    self.output.results.rows.push(Row {
                        tab,
                        line,
                        column,
                        characters: character..character + found.as_str().chars().count(),
                        preview,
                    });
                }
                Action::Extract(_) if capture => {
                    self.matcher
                        .captures_read_at(&mut locations, text, found.start());
                    if let Some((a, b)) = locations.get(self.group) {
                        self.output.append(&text[a..b], Extract::Capture)?;
                    }
                }
                Action::Extract(_) => {
                    // Flush all lines before this hit, then all complete lines
                    // within it. A match ending at a line start excludes the
                    // next line; a zero-width match belongs to its own line.
                    for (end, in_hit) in [(found.start(), false), (found.end(), true)] {
                        for (i, _) in text[offset..end].match_indices('\n') {
                            self.check()?;
                            let next = offset + i + 1;
                            if (line_hit || in_hit) == (self.options.extract == Extract::Matching) {
                                self.output
                                    .append(&text[line_at..next], self.options.extract)?;
                            }
                            line_at = next;
                            line_hit = false;
                        }
                        offset = end;
                    }
                    line_hit = found.is_empty() || line_at < found.end();
                }
                Action::Replace => {
                    let at = inserted.len() + found.start() - offset;
                    // Each `$` can expand to at most one full match. Bound
                    // the allocation *before* regex expands repeated captures.
                    let extra = references.saturating_mul(found.len());
                    check_size((at + self.options.replacement.len()).saturating_add(extra))?;
                    inserted.push_str(&text[offset..found.start()]);
                    if references > 0 {
                        let caps = self.matcher.captures_at(text, found.start()).unwrap();
                        caps.expand(&self.options.replacement, &mut inserted);
                    } else {
                        inserted.push_str(&self.options.replacement);
                    }
                    if preview.len() < 200 {
                        let start = range.start + found.start();
                        line += source[preview_offset..start]
                            .bytes()
                            .filter(|&b| b == b'\n')
                            .count();
                        preview_offset = start;
                        let snippet = |s: &str| {
                            let mut chars = s.chars();
                            let mut value: String = chars.by_ref().take(100).collect();
                            if chars.next().is_some() {
                                value.push('…');
                            }
                            value
                                .replace('\n', "↵")
                                .replace('\r', "␍")
                                .replace('\t', "⇥")
                        };
                        preview.push((line, snippet(found.as_str()), snippet(&inserted[at..])));
                    }
                    if target.marked {
                        check_size(
                            (marks.len() + 1) * std::mem::size_of::<(Range<usize>, usize)>(),
                        )?;
                        marks.push((
                            range.start + found.start()..range.start + found.end(),
                            inserted.len() - at,
                        ));
                    }
                    offset = found.end();
                }
            }
        }
        self.check()?;
        let count = self.output.results.count - before;
        if count > 0 {
            self.output.results.tabs += 1;
        }
        match action {
            Action::Extract(_) if !capture => {
                for record in text[line_at..].split_inclusive('\n') {
                    self.check()?;
                    if line_hit == (self.options.extract == Extract::Matching) {
                        self.output.append(record, self.options.extract)?;
                    }
                    line_hit = false;
                }
            }
            Action::Replace if count > 0 => {
                check_size(inserted.len() + text.len() - offset)?;
                inserted.push_str(&text[offset..]);
                if inserted != text {
                    if target.encoding.is_legacy()
                        || target.encoding == crate::recovery::Encoding::Lossy
                    {
                        target
                            .encoding
                            .encode(&inserted)
                            .map_err(|e| e.to_string())?;
                    }
                    // A small selection on an already indexed file can use
                    // the incremental editor instead of rebuilding its index.
                    let local = target.large
                        && self.options.scope == Scope::Selection
                        && range.len().max(inserted.len()) < crate::large_editor::THRESHOLD;
                    let prepared = if !local
                        && (target.large
                            || source
                                .len()
                                .max(source.len() - range.len() + inserted.len())
                                >= crate::large_editor::THRESHOLD)
                    {
                        let cursor = egui::text::CCursorRange::one(egui::text::CCursor::new(
                            source[..range.start].chars().count(),
                        ));
                        Some(Box::new(crate::large_editor::prepare_replacement(
                            source,
                            range.clone(),
                            std::mem::take(&mut inserted),
                            cursor,
                            target.encoding,
                        )))
                    } else {
                        None
                    };
                    self.output.change = Some(Change {
                        preview,
                        range,
                        inserted,
                        prepared,
                        marks,
                        count,
                    });
                }
            }
            _ => {}
        }
        Ok(())
    }
}
