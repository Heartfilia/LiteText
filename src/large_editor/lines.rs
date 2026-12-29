//! Line offsets are relative to their page. A local edit adjusts subsequent
//! page headers without visiting every line between the caret and EOF.
use std::ops::Range;

const PAGE: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Line {
    pub byte: usize,
    pub character: usize,
    pub len: usize,
    pub columns: usize,
}

impl Line {
    pub fn range(self) -> Range<usize> {
        self.byte..self.byte + self.len
    }
}

// Absolute file positions stay pointer-sized. Only offsets within a page
// and the two line lengths are compressed. Promote the whole page on the
// first outlier, so even a single very wide line keeps its exact metrics.
#[derive(Clone, Copy)]
struct Compact {
    byte: u32,
    character: u32,
    len: u32,
    columns: u32,
}

impl Compact {
    fn expand(self) -> Line {
        Line {
            byte: self.byte as usize,
            character: self.character as usize,
            len: self.len as usize,
            columns: self.columns as usize,
        }
    }
}

#[derive(Clone)]
enum Rows {
    Compact(Vec<Compact>),
    Wide(Vec<Line>),
}

impl Rows {
    fn len(&self) -> usize {
        match self {
            Self::Compact(rows) => rows.len(),
            Self::Wide(rows) => rows.len(),
        }
    }

    fn at(&self, index: usize) -> Line {
        match self {
            Self::Compact(rows) => rows[index].expand(),
            Self::Wide(rows) => rows[index],
        }
    }

    fn push(&mut self, line: Line) {
        if let Self::Compact(rows) = self {
            if (line.byte | line.character | line.len | line.columns) <= u32::MAX as usize {
                rows.push(Compact {
                    byte: line.byte as u32,
                    character: line.character as u32,
                    len: line.len as u32,
                    columns: line.columns as u32,
                });
                return;
            }
            let mut expanded = Vec::with_capacity(rows.capacity());
            expanded.extend(rows.iter().copied().map(Compact::expand));
            *self = Self::Wide(expanded);
        }
        if let Self::Wide(rows) = self {
            rows.push(line);
        }
    }

    fn partition_point(&self, mut predicate: impl FnMut(Line) -> bool) -> usize {
        match self {
            Self::Compact(rows) => rows.partition_point(|l| predicate(l.expand())),
            Self::Wide(rows) => rows.partition_point(|l| predicate(*l)),
        }
    }
}

#[derive(Clone)]
struct Page {
    first: usize,
    byte: usize,
    character: usize,
    max_columns: usize,
    lines: Rows,
}

impl Page {
    fn new(first: usize, line: Line, capacity: usize) -> Self {
        Self {
            first,
            byte: line.byte,
            character: line.character,
            max_columns: 0,
            lines: Rows::Compact(Vec::with_capacity(capacity)),
        }
    }

    fn push(&mut self, mut line: Line) {
        line.byte -= self.byte;
        line.character -= self.character;
        self.max_columns = self.max_columns.max(line.columns);
        self.lines.push(line);
    }

    fn absolute(&self, index: usize) -> Line {
        let mut line = self.lines.at(index);
        line.byte += self.byte;
        line.character += self.character;
        line
    }
}

#[derive(Clone, Default)]
pub(super) struct Index {
    pages: Vec<Page>,
    len: usize,
    pub max_columns: usize,
}

impl Index {
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn push(&mut self, line: Line) {
        if self
            .pages
            .last()
            .is_none_or(|page| page.lines.len() == PAGE)
        {
            self.pages.push(Page::new(self.len, line, PAGE));
        }
        self.pages.last_mut().unwrap().push(line);
        self.len += 1;
        self.max_columns = self.max_columns.max(line.columns);
    }

    fn page(&self, line: usize) -> usize {
        self.pages.partition_point(|p| p.first <= line) - 1
    }

    pub fn at(&self, line: usize) -> Line {
        let p = &self.pages[self.page(line)];
        p.absolute(line - p.first)
    }

    pub fn get(&self, line: usize) -> Option<Line> {
        (line < self.len).then(|| self.at(line))
    }

    pub fn iter(&self, lines: Range<usize>) -> impl Iterator<Item = Line> + '_ {
        let page = self.page(lines.start);
        self.pages[page..]
            .iter()
            .flat_map(move |p| {
                (lines.start.saturating_sub(p.first)..p.lines.len()).map(|i| p.absolute(i))
            })
            .take(lines.len())
    }

    pub fn for_byte(&self, byte: usize) -> usize {
        if self.pages.is_empty() {
            return 0;
        }
        let page = &self.pages[self.pages.partition_point(|p| p.byte <= byte) - 1];
        let local = byte - page.byte;
        page.first + page.lines.partition_point(|l| l.byte <= local) - 1
    }

    pub fn for_char(&self, character: usize) -> usize {
        if self.pages.is_empty() {
            return 0;
        }
        let page = &self.pages[self.pages.partition_point(|p| p.character <= character) - 1];
        let local = character - page.character;
        page.first + page.lines.partition_point(|l| l.character <= local) - 1
    }

    /// Both ranges cover complete logical lines, including the line containing
    /// the end of an edit. Even an empty document has one line.
    pub fn replace(
        &mut self,
        old: Range<usize>,
        lines: impl ExactSizeIterator<Item = Line>,
        bytes: isize,
        chars: isize,
    ) {
        let first = self.page(old.start);
        let last = self.page(old.end - 1);
        let left = &self.pages[first];
        let right = &self.pages[last];
        let start = left.first;
        let prefix = 0..old.start - start;
        let suffix = old.end - right.first..right.lines.len();
        let delta = lines.len() as isize - old.len() as isize;
        let mut count = prefix.len() + lines.len() + suffix.len();
        let mut after = last + 1;
        let shift = |mut line: Line| {
            line.byte = line.byte.checked_add_signed(bytes).unwrap();
            line.character = line.character.checked_add_signed(chars).unwrap();
            line
        };
        // Merge a small remainder with its neighbour to avoid fragmentation
        // after repeated line joins. Split evenly when a page grows too large.
        let neighbour = self.pages.get(after).filter(|_| count < PAGE / 2);
        if let Some(next) = neighbour {
            count += next.lines.len();
            after += 1;
        }
        // Stream replacement lines into the new pages. A multi-megabyte
        // paste should not require another flat copy of all its line records.
        let entries = prefix
            .map(|i| left.absolute(i))
            .chain(lines)
            .chain(suffix.map(|i| shift(right.absolute(i))))
            .chain(
                neighbour
                    .into_iter()
                    .flat_map(|p| (0..p.lines.len()).map(move |i| shift(p.absolute(i)))),
            );
        let page_count = count.div_ceil(PAGE);
        let size = count.div_ceil(page_count);
        let mut pages = Vec::with_capacity(page_count);
        for (i, line) in entries.enumerate() {
            if i % size == 0 {
                pages.push(Page::new(start + i, line, size.min(count - i)));
            }
            pages.last_mut().unwrap().push(line);
        }
        for page in &mut self.pages[after..] {
            page.first = page.first.checked_add_signed(delta).unwrap();
            page.byte = page.byte.checked_add_signed(bytes).unwrap();
            page.character = page.character.checked_add_signed(chars).unwrap();
        }
        self.pages.splice(first..after, pages);
        self.len = self.len.checked_add_signed(delta).unwrap();
        self.max_columns = self
            .pages
            .iter()
            .map(|page| page.max_columns)
            .max()
            .unwrap_or(0);
    }
}

#[cfg(all(test, target_pointer_width = "64"))]
#[test]
fn page_promotes_for_wide_metrics_and_compacts_again_after_replacement() {
    let big = u32::MAX as usize + 1;
    let row = |byte, len| Line {
        byte,
        character: byte,
        len,
        columns: len,
    };
    let mut index = Index::default();
    index.push(row(0, 1));
    index.push(row(2, big));
    index.push(row(3 + big, 2));
    assert!(matches!(index.pages[0].lines, Rows::Wide(_)));
    assert_eq!(index.at(1), row(2, big));
    assert_eq!(index.for_byte(big + 2), 1);
    assert_eq!(index.for_char(big + 3), 2);
    let shift = 1 - big as isize;
    index.replace(1..2, std::iter::once(row(2, 1)), shift, shift);
    assert!(matches!(index.pages[0].lines, Rows::Compact(_)));
    assert_eq!(index.at(2), row(4, 2));
    assert_eq!(index.max_columns, 2);
    let mut page = Page::new(0, row(big, 1), PAGE);
    page.push(row(big, 1));
    page.push(row(big + 2, 1));
    assert!(matches!(page.lines, Rows::Compact(_)));
    assert_eq!(page.absolute(1), row(big + 2, 1));
    page.push(row(2 * big, 1));
    assert!(matches!(page.lines, Rows::Wide(_)));
    assert_eq!(page.absolute(2), row(2 * big, 1));
}
