//! Raw payloads keep the save baseline byte-exact (including binary and
//! non-UTF8 files). Never reopen the document or adopt another process's lease.
use crate::{
    LoadedFile, large_editor, linkage, recent_closed::DiskView, recovery::Encoding, split,
    text_tools,
};
use eframe::egui::{self, Context};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
};

type Undo = egui::util::undoer::Undoer<(egui::text::CCursorRange, String)>;

#[derive(Serialize, Deserialize)]
struct Metadata<F> {
    file: F,
    source: Option<PathBuf>,
    encoding: Encoding,
    saved_encoding: Encoding,
    saved_large_revision: Option<u64>,
    pending: Option<linkage::External>,
    retained: bool,
    #[serde(default)]
    unverified: bool,
    reload_error: Option<String>,
    view: DiskView,
    split: Option<(split::Direction, f32)>,
    marks: Vec<text_tools::Mark>,
    #[serde(default)]
    bookmarks: std::collections::BTreeSet<usize>,
    #[serde(default)]
    read_only: bool,
    #[serde(default)]
    no_pairs: bool,
    history: Option<large_editor::History>,
    undo: Option<Undo>,
    text_len: Option<usize>,
    saved_len: usize,
    current_len: Option<usize>,
    bytes_dirty: bool,
    preview_error: Option<String>,
}

pub(super) struct Snapshot {
    meta: Metadata<serde_json::Value>,
    text: Option<String>,
    baseline: Option<bytes::Bytes>,
    current: Option<bytes::Bytes>,
}

impl Snapshot {
    pub(super) fn capture(ctx: &Context, file: &LoadedFile) -> io::Result<Self> {
        if file.disk.unavailable.is_some() {
            return Err(io::Error::other(
                "文件暂不可用，请先重新加载 / Reload the unavailable file before moving it",
            ));
        }
        let state = &file.editor_state;
        let widget = egui::Id::new("draft_editor").with(file.editor_key());
        let undo = if state.large.active {
            None
        } else {
            egui::TextEdit::load_state(ctx, widget).map(|edit| edit.undoer())
        };
        // LoadedFile's existing preferences representation deliberately omits all
        // live buffers. Use that same metadata without cloning editor caches.
        let current =
            (!file.bytes_dirty && !file.shares_saved_bytes() && file.bytes != file.saved_bytes)
                .then_some(&file.bytes);
        let meta = Metadata {
            file: serde_json::to_value(file)?,
            source: file.source_path.clone(),
            encoding: file.encoding,
            saved_encoding: file.saved_encoding,
            saved_large_revision: file.saved_large_revision,
            pending: file.disk.pending.clone(),
            retained: file.disk.retained,
            unverified: file.disk.unverified,
            reload_error: file.disk.reload_error.clone(),
            view: DiskView::capture(file),
            split: state.split.as_ref().map(|s| s.layout()),
            marks: state.tools.marks.clone(),
            bookmarks: state.tools.bookmarks.clone(),
            read_only: state.read_only,
            no_pairs: state.no_pairs,
            history: state.large.active.then(|| state.large.history()),
            undo,
            text_len: file.draft_text.as_ref().map(String::len),
            saved_len: file.saved_bytes.len(),
            current_len: current.map(bytes::Bytes::len),
            bytes_dirty: file.bytes_dirty,
            preview_error: file.hex_preview_error.clone(),
        };
        let same = file
            .draft_text
            .as_ref()
            .is_some_and(|text| text.as_bytes() == file.saved_bytes);
        Ok(Self {
            meta,
            text: file.draft_text.clone(),
            baseline: (!same).then(|| file.saved_bytes.clone()),
            current: current.cloned(),
        })
    }

    pub(super) fn write(self, path: &Path) -> io::Result<()> {
        let mut writer = BufWriter::new(fs::File::create_new(path.join("tab.json"))?);
        serde_json::to_writer(&mut writer, &self.meta)?;
        writer.flush()?;
        if let Some(text) = &self.text {
            fs::write(path.join("text"), text)?;
        }
        if let Some(bytes) = self.baseline {
            fs::write(path.join("baseline"), bytes)?;
        } else {
            // Keep the v1 layout while sharing identical immutable UTF-8 payloads.
            let text = path.join("text");
            let baseline = path.join("baseline");
            if fs::hard_link(&text, &baseline).is_err() {
                fs::copy(text, baseline)?;
            }
        }
        if let Some(bytes) = self.current {
            fs::write(path.join("bytes"), bytes)?;
        }
        Ok(())
    }
}

fn payload(path: &Path, name: &str, len: usize) -> io::Result<Vec<u8>> {
    let data = fs::read(path.join(name))?;
    if data.len() != len {
        return Err(io::Error::other("Incomplete tab transfer"));
    }
    Ok(data)
}

pub(super) struct Prepared {
    pub file: LoadedFile,
    undo: Option<Undo>,
    split: Option<(split::Direction, f32)>,
}

// Decode, restore the baseline and index the text before touching the UI.
pub(super) fn read(path: &Path) -> io::Result<Prepared> {
    let _timing = crate::timing::phase("tab.read_decode_index");
    let meta: Metadata<LoadedFile> = serde_json::from_slice(&fs::read(path.join("tab.json"))?)?;
    let mut file = meta.file;
    file.pinned = false;
    file.source_path = meta.source;
    file.encoding = meta.encoding;
    file.saved_encoding = meta.saved_encoding;
    file.saved_large_revision = meta.saved_large_revision;
    file.disk.pending = meta.pending;
    file.disk.retained = meta.retained;
    file.disk.unverified = meta.unverified;
    file.disk.reload_error = meta.reload_error;
    file.saved_bytes = payload(path, "baseline", meta.saved_len)?.into();
    file.bytes_dirty = meta.bytes_dirty;
    file.bytes = match meta.current_len {
        Some(len) => payload(path, "bytes", len)?.into(),
        None if file.bytes_dirty => Default::default(),
        None => file.saved_bytes.clone(),
    };
    file.hex_preview_error = meta.preview_error;
    if let Some(len) = meta.text_len {
        let text = String::from_utf8(payload(path, "text", len)?).map_err(io::Error::other)?;
        if let Some(history) = meta.history {
            let large = &mut file.editor_state.large;
            large.prepare_loaded(&text);
            file.character_count = large.characters;
            // An unchanged UTF-8 file already has the exact baseline hashes.
            // Other encodings and dirty files must use the saved bytes below.
            if file.saved_encoding == Encoding::Utf8
                && !text.starts_with('\u{feff}')
                && text.as_bytes() == file.saved_bytes
                && (!file.path.as_os_str().is_empty() || file.source_path.is_some())
            {
                file.editor_state.changes.baseline = Some(large.line_fingerprints().to_vec());
            }
            large.set_encoding(&text, file.encoding);
            large.restore_history(history);
        } else {
            file.character_count = text.chars().count();
        }
        file.draft_text = Some(text);
    }
    file.prepare_changes();
    meta.view.restore(&mut file);
    file.editor_state.tools.marks = meta.marks;
    file.editor_state.tools.bookmarks = meta.bookmarks;
    file.editor_state.read_only = meta.read_only;
    file.editor_state.no_pairs = meta.no_pairs;
    Ok(Prepared {
        file,
        undo: meta.undo,
        split: meta.split,
    })
}

impl Prepared {
    // Only allocate editor identities after the receiving window checks for conflicts.
    pub(super) fn install(self, ctx: &Context, id: u64) -> LoadedFile {
        let mut file = self.file;
        file.id = id;
        if let Some(undo) = self.undo {
            let mut edit = egui::text_edit::TextEditState::default();
            edit.cursor.set_char_range(file.editor_state.cursor);
            edit.set_undoer(undo);
            edit.store(ctx, egui::Id::new("draft_editor").with(id));
        }
        if let Some((direction, fraction)) = self.split {
            file.set_split(ctx, Some(direction));
            if let Some(split) = &mut file.editor_state.split {
                split.set_fraction(fraction);
            }
        }
        file
    }
}
