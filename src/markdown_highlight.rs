//! Keep lazy grammar compilation and the first full token pass off the UI thread.
use super::*;
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};

type Work = Box<dyn FnOnce() + Send>;

// One bounded queue, not one thread per scroll, tab or fence. Queued jobs
// hold weak references so closing a tab releases its text without waiting.
fn queue() -> &'static SyncSender<Work> {
    static QUEUE: OnceLock<SyncSender<Work>> = OnceLock::new();
    QUEUE.get_or_init(|| {
        let (tx, rx) = sync_channel::<Work>(32);
        let _ = std::thread::Builder::new()
            .name("markdown-highlight".into())
            .spawn(move || {
                for run in rx {
                    run();
                }
            });
        tx
    })
}

fn submit(ctx: &egui::Context, work: impl FnOnce() + Send + 'static) -> bool {
    match queue().try_send(Box::new(work)) {
        Ok(()) => true,
        Err(TrySendError::Full(_)) => {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            false
        }
        Err(TrySendError::Disconnected(_)) => false,
    }
}

impl Render {
    /// Called only on the layouter's private clone. Warm edits continue to
    /// use the incremental line cache, without flashing uncolored text.
    pub(crate) fn defer_cold_markdown(&mut self, ctx: &egui::Context, text: &str) {
        if !self.syntax || self.language != "Markdown" || text.is_empty() {
            return;
        }
        let mut cache = self.cache.lock().unwrap();
        if !cache.markdown_lines.is_empty()
            || cache
                .last
                .as_ref()
                .is_some_and(|(at, last, _)| *at == 0 && last == text)
        {
            return;
        }
        self.syntax = false;
        if cache.pending_markdown.as_deref() == Some(text) {
            return;
        }
        let snapshot = Arc::<str>::from(text);
        let input = Arc::downgrade(&snapshot);
        let target = Arc::downgrade(&self.cache);
        let repaint = ctx.clone();
        let queued = submit(ctx, move || {
            let Some(input) = input.upgrade() else { return };
            let worker = Render::prepare(
                &WorkspaceTheme::default(),
                true,
                "Markdown".into(),
                (0, 0),
                Default::default(),
            );
            worker.tokens(&input, 0);
            let Some(target) = target.upgrade() else {
                return;
            };
            let mut result = worker.cache.lock().unwrap();
            if target.lock().unwrap().accept_markdown(&input, &mut result) {
                repaint.request_repaint();
            }
        });
        cache.pending_markdown = queued.then_some(snapshot);
    }
}

impl SyntaxCache {
    fn accept_markdown(&mut self, input: &Arc<str>, result: &mut Self) -> bool {
        // A TextEdit can call its layouter twice before the document's
        // revision advances. Check the exact request, not just revision.
        if !self
            .pending_markdown
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(p, input))
        {
            return false;
        }
        self.pending_markdown = None;
        self.markdown_lines = std::mem::take(&mut result.markdown_lines);
        self.last = result.last.take();
        true
    }
}

#[cfg(test)]
pub(crate) fn finish_markdown_jobs(_ctx: &egui::Context) {
    let (tx, rx) = std::sync::mpsc::channel();
    // Only the test barrier waits for a slot. A full queue is expected for
    // documents with many fences; the UI continues to use try_send.
    queue()
        .send(Box::new(move || {
            let _ = tx.send(());
        }))
        .unwrap();
    rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
}

struct Fence {
    label: String,
    text: String,
    tokens: OnceLock<Arc<Vec<Token>>>,
}

/// Per-document slots follow the code fences in display order. Compare both
/// language and body so edits, insertions and undo cannot reuse stale ranges.
#[derive(Clone, Default)]
pub(crate) struct FenceColors {
    slots: Vec<Option<Arc<Fence>>>,
    next: usize,
    full: bool,
}

impl FenceColors {
    pub(crate) fn begin_frame(&mut self) {
        self.slots.truncate(self.next);
        self.next = 0;
        self.full = false;
    }

    pub(crate) fn job(
        &mut self,
        ctx: &egui::Context,
        text: &str,
        label: &str,
        font: egui::FontId,
        width: f32,
        dark: bool,
    ) -> egui::text::LayoutJob {
        let colors = Colors::preset(dark);
        let plain =
            || egui::text::LayoutJob::simple(text.to_owned(), font.clone(), colors.text, width);
        if label.is_empty() || text.is_empty() {
            return plain();
        }
        let index = self.next;
        self.next += 1;
        if let Some(Some(slot)) = self.slots.get(index)
            && slot.label == label
            && slot.text == text
        {
            return match slot.tokens.get() {
                Some(tokens) => Render::colored_job(text, font, width, colors, tokens),
                None => plain(),
            };
        }
        // Keep indices stable even if a frame fills the queue halfway through.
        if index == self.slots.len() {
            self.slots.push(None);
        }
        self.slots[index] = None;
        if self.full {
            return plain();
        }
        let slot = Arc::new(Fence {
            label: label.to_owned(),
            text: text.to_owned(),
            tokens: OnceLock::new(),
        });
        let request = Arc::downgrade(&slot);
        let repaint = ctx.clone();
        if submit(ctx, move || {
            let Some(slot) = request.upgrade() else {
                return;
            };
            let _timing = crate::timing::phase("markdown.fence_tokens");
            let language = code_syntax_name(&slot.label);
            let tokens = if language == "Plain Text" {
                Arc::default()
            } else {
                let worker = Render::prepare(
                    &WorkspaceTheme::default(),
                    dark,
                    language,
                    (0, 0),
                    Default::default(),
                );
                worker.tokens(&slot.text, 0)
            };
            let _ = slot.tokens.set(tokens);
            repaint.request_repaint();
        }) {
            self.slots[index] = Some(slot);
        } else {
            self.full = true;
        }
        plain()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cold_markdown_is_editable_then_matches_incremental_highlighting() {
        let ctx = egui::Context::default();
        let render = Render::prepare(
            &Default::default(),
            true,
            "Markdown".into(),
            (1, 0),
            Default::default(),
        );
        let text = "# 标题\n正文 **强调**\n";
        let mut first = render.clone();
        first.defer_cold_markdown(&ctx, text);
        assert!(!first.syntax);
        let job = first.layout(text, egui::FontId::monospace(14.), 400., 0);
        assert_eq!(job.text, text);
        finish_markdown_jobs(&ctx);
        let mut ready = render.clone();
        ready.defer_cold_markdown(&ctx, text);
        assert!(ready.syntax);
        let expected = Render::prepare(
            &Default::default(),
            true,
            "Markdown".into(),
            (1, 0),
            Default::default(),
        );
        let cached = render
            .cache
            .lock()
            .unwrap()
            .last
            .as_ref()
            .unwrap()
            .2
            .clone();
        assert_eq!(cached, expected.tokens(text, 0));
        let edit = "# 标题\n正文 **新内容**\n";
        assert_eq!(ready.tokens(edit, 0), expected.tokens(edit, 0));
        assert_eq!(render.cache.lock().unwrap().markdown_parsed_lines, 1);
    }

    #[test]
    fn superseded_markdown_request_cannot_publish_even_after_undo() {
        let old: Arc<str> = Arc::from("# draft");
        let new: Arc<str> = Arc::from("# draft");
        let mut cache = SyntaxCache {
            pending_markdown: Some(new.clone()),
            ..Default::default()
        };
        let mut result = SyntaxCache::default();
        assert!(!cache.accept_markdown(&old, &mut result));
        assert!(cache.accept_markdown(&new, &mut result));
        assert!(!cache.accept_markdown(&new, &mut result));
    }

    #[test]
    fn fence_colors_match_sync_and_follow_language_text_and_theme() {
        let ctx = egui::Context::default();
        let mut fences = FenceColors::default();
        let mut draw = |text: &str, label: &str, dark| {
            fences.begin_frame();
            fences.job(&ctx, text, label, egui::FontId::monospace(14.), 400., dark)
        };
        for (text, label) in [
            ("{\"a\":1}", "json"),
            ("{\"字\":2}", "json"),
            ("{\"字\":2}", "unknown-lang"),
        ] {
            assert_eq!(draw(text, label, true).sections.len(), 1);
            finish_markdown_jobs(&ctx);
            for dark in [true, false] {
                let expected = code_job(text, label, egui::FontId::monospace(14.), 400., dark);
                assert_eq!(draw(text, label, dark), expected);
            }
        }
    }
}
