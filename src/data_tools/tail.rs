//! A tail owns a separate read-only file descriptor. Only deltas cross the
//! bounded channel. Keep incomplete UTF-8 and the last line until the next read.
use super::scan::{Filter, Row, Table};
use same_file::Handle;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    time::SystemTime,
};

const INITIAL: u64 = 2 * 1024 * 1024;
const BLOCK: usize = 256 * 1024;
const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ROWS: usize = 20_000;

#[derive(Default)]
pub(super) struct Tail {
    handle: Option<Handle>,
    offset: u64,
    modified: Option<SystemTime>,
    suffix: Vec<u8>,
    partial: Vec<u8>,
    skip: bool,
    lines: usize,
}

pub(super) struct Delta {
    pub reset: bool,
    pub more: bool,
    pub truncated: bool,
    complete: Table,
    last: Option<Row>,
}

impl Tail {
    pub fn read(&mut self, path: &Path, filter: &Filter) -> io::Result<Option<Delta>> {
        let file = File::open(path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(io::Error::other("需要普通文件 / Regular files only"));
        }
        let mut handle = Handle::from_file(file)?;
        let len = meta.len();
        let modified = meta.modified().ok();
        let mut reset = self.handle.as_ref() != Some(&handle)
            || len < self.offset
            || (len == self.offset && self.modified != modified);
        let file = handle.as_file_mut();
        if !reset && !self.suffix.is_empty() {
            file.seek(SeekFrom::Start(self.offset - self.suffix.len() as u64))?;
            let mut probe = vec![0; self.suffix.len()];
            file.read_exact(&mut probe)?;
            reset = probe != self.suffix;
        }
        if !reset && len == self.offset {
            return Ok(None);
        }
        let start = if reset {
            len.saturating_sub(INITIAL)
        } else {
            self.offset
        };
        // The byte before the initial window may already be a line terminator.
        let skip_fragment = if reset && start > 0 {
            file.seek(SeekFrom::Start(start - 1))?;
            let mut previous = [0];
            file.read_exact(&mut previous)?;
            previous[0] != b'\n'
        } else {
            file.seek(SeekFrom::Start(start))?;
            false
        };
        let mut bytes = vec![0; (len - start).min(BLOCK as u64) as usize];
        file.read_exact(&mut bytes)?;
        if reset {
            self.partial.clear();
            self.suffix.clear();
            self.skip = skip_fragment;
            self.lines = 0;
        }
        self.offset = start + bytes.len() as u64;
        self.modified = modified;
        self.handle = Some(handle);
        self.suffix.extend_from_slice(&bytes);
        self.suffix.drain(..self.suffix.len().saturating_sub(96));
        let mut delta = Delta {
            reset,
            more: self.offset < len,
            truncated: start > 0 && reset,
            complete: Table::default(),
            last: None,
        };
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            if !self.skip {
                if self.partial.len() + part.len() > INITIAL as usize {
                    self.partial.clear();
                    self.skip = true;
                    delta.truncated = true;
                } else {
                    self.partial.extend_from_slice(part);
                }
            }
            if !part.ends_with(b"\n") {
                continue;
            }
            if !self.skip {
                let body = String::from_utf8_lossy(&self.partial);
                let body = body.trim_start_matches('\u{feff}');
                let (level, hit) = filter.check(body.trim_end_matches(['\n', '\r']));
                delta.complete.levels[level] += 1;
                self.lines += 1;
                delta.complete.total += 1;
                if hit {
                    delta.complete.rows.push(Row {
                        level,
                        ..Row::single(self.lines, body.to_owned())
                    });
                }
            }
            self.skip = false;
            self.partial.clear();
        }
        if !self.partial.is_empty()
            && let Ok(s) = std::str::from_utf8(&self.partial)
        {
            let s = s.trim_start_matches('\u{feff}');
            let (level, hit) = filter.check(s.trim_end_matches('\r'));
            if hit {
                delta.last = Some(Row {
                    level,
                    ..Row::single(self.lines + 1, s.to_owned())
                });
            }
        }
        Ok(Some(delta))
    }
}

#[derive(Default)]
pub(super) struct Live {
    partial: bool,
    bytes: usize,
    pub skipped: bool,
    pub rotated: bool,
    pub unseen: usize,
    pub removed: usize,
}

impl Live {
    pub fn append(&mut self, table: &mut Table, delta: Delta) {
        if delta.reset {
            let rotated = table.total > 0 || self.partial;
            *table = Table::default();
            *self = Self {
                rotated,
                ..Default::default()
            };
        }
        if self.partial
            && let Some(row) = table.rows.pop()
        {
            self.bytes -= row.cells[0].len();
        }
        self.skipped |= delta.truncated;
        self.unseen += delta.complete.total;
        table.total += delta.complete.total;
        for (count, added) in table.levels.iter_mut().zip(delta.complete.levels) {
            *count += added;
        }
        self.partial = delta.last.is_some();
        for row in delta.complete.rows.into_iter().chain(delta.last) {
            self.bytes += row.cells[0].len();
            table.rows.push(row);
        }
        let mut cut = 0;
        while table.rows.len() - cut > MAX_ROWS || self.bytes > MAX_BYTES {
            self.bytes -= table.rows[cut].cells[0].len();
            cut += 1;
        }
        if cut > 0 {
            table.rows.drain(..cut);
            self.skipped = true;
            self.removed += cut;
        }
    }
}
