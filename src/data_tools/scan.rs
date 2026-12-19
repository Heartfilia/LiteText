use super::{Options, Tool};
use regex::{Regex, RegexBuilder};
use serde_json::Value;
use serde_json_path::JsonPath;
use std::{
    collections::BTreeSet,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) const LIMIT: usize = 64 * 1024 * 1024;
pub(super) const LEVELS: [&str; 5] = ["ERROR", "WARN", "INFO", "DEBUG", "OTHER"];
const TOO_MUCH: &str = "结果过大，请缩小范围 / Result too large; narrow the query";

#[derive(Default)]
pub(super) struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<Row>,
    pub total: usize,
    pub errors: usize,
    pub error_rows: Vec<usize>,
    pub levels: [usize; 5],
    pub delimiter: Option<u8>,
    cells: usize,
    bytes: usize,
}

pub(super) struct Row {
    pub line: usize,
    // Byte address of the original CSV record, independent of the displayed
    // order and of line breaks inside quoted fields. Input is capped at 64 MiB.
    pub byte: u32,
    pub cells: Vec<String>,
    pub error: bool,
    pub level: usize,
}

impl Row {
    pub fn single(line: usize, value: String) -> Self {
        Self {
            line,
            byte: 0,
            cells: vec![value],
            error: false,
            level: 4,
        }
    }
}

impl Table {
    fn push(&mut self, row: Row) -> Result<(), String> {
        self.bytes += row.cells.iter().map(String::len).sum::<usize>();
        self.cells += row.cells.len();
        if self.rows.len() >= 500_000 || self.bytes > LIMIT || self.cells > 2_000_000 {
            return Err(TOO_MUCH.into());
        }
        if row.error {
            self.error_rows.push(self.rows.len());
        }
        self.rows.push(row);
        Ok(())
    }

    pub fn extract(&self, column: Option<usize>) -> Result<String, String> {
        self.extract_columns(column.as_slice())
    }

    /// An empty selection means all columns. Reuse the same TSV quoting and
    /// size limit for clipboard, new tabs and disk exports.
    pub(super) fn extract_columns(&self, selected: &[usize]) -> Result<String, String> {
        let mut out = String::new();
        if self.headers.is_empty() {
            for row in &self.rows {
                out.push_str(&row.cells[0]);
            }
            return Ok(out);
        }
        let all;
        let columns = if selected.is_empty() {
            all = (0..self.headers.len()).collect::<Vec<_>>();
            &all[..]
        } else {
            selected
        };
        if columns.iter().any(|&i| i >= self.headers.len()) {
            return Err("所选列已不存在 / Selected column no longer exists".into());
        }
        let mut writer = csv::WriterBuilder::new()
            .delimiter(b'\t')
            .from_writer(Vec::new());
        for row in self.rows.iter().filter(|row| !row.error) {
            writer
                .write_record(
                    columns
                        .iter()
                        .map(|&i| row.cells.get(i).map_or("", String::as_str)),
                )
                .map_err(|e| e.to_string())?;
            if writer.get_ref().len() > LIMIT {
                return Err(TOO_MUCH.into());
            }
        }
        let bytes = writer.into_inner().map_err(|e| e.to_string())?;
        if bytes.len() > LIMIT {
            return Err(TOO_MUCH.into());
        }
        String::from_utf8(bytes).map_err(|e| e.to_string())
    }
}

pub(super) struct Filter {
    include: Option<Regex>,
    exclude: Option<Regex>,
    enabled: [bool; 5],
}
impl Filter {
    pub fn new(opt: &Options) -> Result<Self, String> {
        let build = |s: &str| -> Result<Option<Regex>, String> {
            if s.is_empty() {
                return Ok(None);
            }
            let pattern = if opt.regex {
                s.to_owned()
            } else {
                regex::escape(s)
            };
            RegexBuilder::new(&pattern)
                .case_insensitive(opt.ignore_case)
                .build()
                .map(Some)
                .map_err(|e| e.to_string())
        };
        Ok(Self {
            include: build(&opt.include)?,
            exclude: build(&opt.exclude)?,
            enabled: opt.levels,
        })
    }
    pub fn check(&self, text: &str) -> (usize, bool) {
        static RE: OnceLock<Regex> = OnceLock::new();
        let level = RE
            .get_or_init(|| {
                Regex::new(
                    r"(?i)\b(?:fatal|critical|error|err|warn|warning|info|notice|debug|trace)\b",
                )
                .unwrap()
            })
            .find(text)
            .map_or(4, |m| match m.as_str().to_ascii_uppercase().as_str() {
                "ERROR" | "ERR" | "FATAL" | "CRITICAL" => 0,
                "WARNING" | "WARN" => 1,
                "INFO" | "NOTICE" => 2,
                _ => 3,
            });
        let hit = self.enabled[level]
            && self.include.as_ref().is_none_or(|r| r.is_match(text))
            && !self.exclude.as_ref().is_some_and(|r| r.is_match(text));
        (level, hit)
    }
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("已取消 / Canceled".into())
    } else {
        Ok(())
    }
}

pub(super) fn scan(
    text: &str,
    opt: &Options,
    points: &BTreeSet<usize>,
    cancel: &AtomicBool,
) -> Result<Table, String> {
    match opt.tool {
        Tool::Json | Tool::JsonLines => json(text, opt, cancel),
        Tool::Csv => csv_table(text, opt, cancel),
        Tool::Logs | Tool::Bookmarks => {
            let filter = Filter::new(opt)?;
            let mut table = Table::default();
            let mut start = 0;
            let mut bookmarks = points.iter().copied().peekable();
            for (i, line) in text.split_inclusive('\n').enumerate() {
                check(cancel)?;
                table.total += 1;
                let end = start + line.len();
                let body = line.trim_end_matches(['\r', '\n']);
                let (level, hit) = if opt.tool == Tool::Bookmarks {
                    let hit = bookmarks
                        .peek()
                        .is_some_and(|&p| p < end || p == end && !line.ends_with('\n'));
                    while bookmarks.peek().is_some_and(|&p| p < end) {
                        bookmarks.next();
                    }
                    (4, hit)
                } else {
                    filter.check(body)
                };
                table.levels[level] += 1;
                if hit {
                    table.push(Row {
                        level,
                        ..Row::single(i + 1, line.into())
                    })?;
                }
                start = end;
            }
            if opt.tool == Tool::Bookmarks
                && (text.is_empty() || text.ends_with('\n'))
                && points.contains(&text.len())
            {
                table.total += 1;
                table.push(Row::single(table.total, String::new()))?;
            }
            Ok(table)
        }
        _ => Err("Unsupported source".into()),
    }
}

fn cell(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        _ => value.to_string(),
    }
}

fn json(text: &str, opt: &Options, cancel: &AtomicBool) -> Result<Table, String> {
    let paths: Vec<_> = opt
        .paths
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if paths.is_empty() || paths.len() > 64 || opt.paths.len() > 4096 {
        return Err(
            "请输入 1–64 条 JSONPath（最多 4096 字节） / Enter 1–64 paths (4096 bytes max)".into(),
        );
    }
    // Bound recursion in the expression parser independently of document depth.
    if paths
        .iter()
        .any(|path| path.matches(['[', '(']).count() > 64)
    {
        return Err("JSONPath 过于复杂 / JSONPath is too complex".into());
    }
    let queries = paths
        .iter()
        .map(|p| JsonPath::parse(p).map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    let mut table = Table {
        headers: paths.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    };
    let mut parse = |line: usize, src: &str| -> Result<(), String> {
        check(cancel)?;
        table.total += 1;
        let value: Value = match serde_json::from_str(src) {
            Ok(value) => value,
            Err(e) => {
                table.errors += 1;
                let mut row = Row::single(line + e.line().saturating_sub(1), e.to_string());
                row.error = true;
                return table.push(row);
            }
        };
        let mut cells = Vec::with_capacity(queries.len());
        let mut bytes = table.bytes;
        for path in &queries {
            check(cancel)?;
            let hits = path.query(&value).all();
            if hits.len() > 500_000 {
                return Err(TOO_MUCH.into());
            }
            if queries.len() == 1 {
                for value in hits {
                    check(cancel)?;
                    table.push(Row::single(line, cell(value)))?;
                }
                return Ok(());
            }
            // Correlate by record, not by the position of a possibly missing key.
            let field = match hits.as_slice() {
                [] => String::new(),
                [v] => cell(v),
                _ => serde_json::to_string(&hits).map_err(|e| e.to_string())?,
            };
            bytes += field.len();
            if bytes > LIMIT {
                return Err(TOO_MUCH.into());
            }
            cells.push(field);
        }
        table.push(Row {
            line,
            byte: 0,
            cells,
            error: false,
            level: 4,
        })
    };
    if opt.tool == Tool::JsonLines {
        for (i, line) in text.lines().enumerate() {
            if !line.trim().is_empty() {
                parse(i + 1, line)?;
            }
        }
    } else if opt.array_rows {
        let records: Vec<&serde_json::value::RawValue> = serde_json::from_str(text)
            .map_err(|e| format!("需要 JSON 数组 / Expected array: {e}"))?;
        let mut prev = 0;
        let mut line = 1;
        for record in records {
            let start = record.get().as_ptr() as usize - text.as_ptr() as usize;
            line += text[prev..start].bytes().filter(|&b| b == b'\n').count();
            prev = start;
            parse(line, record.get())?;
        }
    } else {
        parse(1, text)?;
    }
    Ok(table)
}

fn reader(text: &str, sep: u8) -> csv::Reader<&[u8]> {
    csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(sep)
        .from_reader(text.as_bytes())
}

fn detect(text: &str) -> u8 {
    (*b",\t;|")
        .into_iter()
        .map(|sep| {
            let widths: Vec<_> = reader(text, sep)
                .records()
                .take(12)
                .flatten()
                .map(|row| row.len())
                .collect();
            let score = widths
                .iter()
                .filter(|&&w| w > 1)
                .map(|w| (widths.iter().filter(|v| *v == w).count(), *w))
                .max()
                .unwrap_or_default();
            (score, sep)
        })
        .max_by_key(|v| v.0)
        .filter(|v| v.0.0 > 0)
        .map_or(b',', |v| v.1)
}

fn csv_matches<'a>(
    opt: &Options,
    fields: impl Iterator<Item = &'a str>,
    get: impl Fn(usize) -> Option<&'a str>,
) -> bool {
    opt.filters
        .iter()
        .all(|(&col, keyword)| get(col).is_some_and(|value| value.contains(keyword)))
        && (opt.include.is_empty()
            || fields
                .enumerate()
                .any(|(i, s)| opt.column.is_none_or(|col| col == i) && s.contains(&opt.include)))
}

fn csv_table(text: &str, opt: &Options, cancel: &AtomicBool) -> Result<Table, String> {
    let sep = opt.delimiter.unwrap_or_else(|| detect(text));
    let mut table = Table {
        delimiter: Some(sep),
        ..Default::default()
    };
    let mut previous = 0;
    let mut line = 1;
    for (i, result) in reader(text, sep).records().enumerate() {
        check(cancel)?;
        let record = result.map_err(|e| e.to_string())?;
        if record.len() > 512 {
            return Err("列数超过 512 / More than 512 columns".into());
        }
        let mut at = record.position().unwrap().byte() as usize;
        if at == 0 && text.starts_with('\u{feff}') {
            at = '\u{feff}'.len_utf8();
        }
        let at = at
            + text[at..]
                .bytes()
                .take_while(|b| matches!(b, b'\r' | b'\n'))
                .count();
        line += text[previous..at].bytes().filter(|&b| b == b'\n').count();
        previous = at;
        if i == 0 && opt.header {
            table.headers = record.iter().map(str::to_owned).collect();
            continue;
        }
        while table.headers.len() < record.len() {
            table.headers.push(format!("#{}", table.headers.len() + 1));
        }
        table.total += 1;
        if !csv_matches(opt, record.iter(), |i| record.get(i)) {
            continue;
        }
        table.push(Row {
            line,
            byte: at as u32,
            cells: record.iter().map(str::to_owned).collect(),
            error: false,
            level: 4,
        })?;
    }
    if opt.column.is_some_and(|i| i >= table.headers.len())
        || opt.filters.keys().any(|&i| i >= table.headers.len())
    {
        return Err("筛选列已不存在，请重新选择 / Filter column no longer exists".into());
    }
    if let Some(sort) = opt.sort {
        table.rows.sort_by(|a, b| csv_order(a, b, sort));
    }
    Ok(table)
}

fn csv_order(a: &Row, b: &Row, (col, desc): (usize, bool)) -> std::cmp::Ordering {
    let x = a.cells.get(col).map_or("", String::as_str);
    let y = b.cells.get(col).map_or("", String::as_str);
    let order = match (x.parse::<f64>(), y.parse::<f64>()) {
        (Ok(x), Ok(y)) => x.total_cmp(&y),
        (Ok(_), _) => std::cmp::Ordering::Less,
        (_, Ok(_)) => std::cmp::Ordering::Greater,
        _ => x.cmp(y),
    };
    (if desc { order.reverse() } else { order }).then_with(|| a.byte.cmp(&b.byte))
}

impl Table {
    /// Update just the edited record. The document has already accepted the
    /// replacement; re-evaluate the filter and reinsert only if the sort key moved.
    pub(super) fn edited(
        &mut self,
        opt: &Options,
        index: usize,
        col: usize,
        value: String,
        delta: isize,
    ) -> Option<usize> {
        let row = &mut self.rows[index];
        let byte = row.byte;
        if col >= row.cells.len() {
            self.cells += col + 1 - row.cells.len();
            row.cells.resize(col + 1, String::new());
        }
        let old = std::mem::replace(&mut row.cells[col], value);
        self.bytes = self.bytes - old.len() + row.cells[col].len();
        let breaks = |s: &str| s.bytes().filter(|&b| b == b'\n').count() as isize;
        let lines = breaks(&row.cells[col]) - breaks(&old);
        let matches = csv_matches(opt, row.cells.iter().map(String::as_str), |i| {
            row.cells.get(i).map(String::as_str)
        });
        if delta != 0 || lines != 0 {
            let start = if opt.sort.is_some() { 0 } else { index + 1 };
            for other in &mut self.rows[start..] {
                if other.byte > byte {
                    other.byte = (other.byte as isize + delta) as u32;
                    other.line = other.line.saturating_add_signed(lines);
                }
            }
        }
        if !matches {
            let removed = self.rows.remove(index);
            self.cells -= removed.cells.len();
            self.bytes -= removed.cells.iter().map(String::len).sum::<usize>();
            return None;
        }
        if let Some(sort) = opt.sort.filter(|&(key, _)| key == col) {
            let row = self.rows.remove(index);
            let dest = self
                .rows
                .partition_point(|other| csv_order(other, &row, sort).is_lt());
            self.rows.insert(dest, row);
            return Some(dest);
        }
        Some(index)
    }

    pub(super) fn can_fill(&self, row: &Row, col: usize) -> bool {
        self.cells + (col + 1).saturating_sub(row.cells.len()) <= 2_000_000
    }
}
