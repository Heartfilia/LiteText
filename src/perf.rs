//! Opt-in in-memory performance sampling for the diagnostics page.
//! Nothing is written to disk and no document text or paths are stored.
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::time::Duration;

const MAX_SAMPLES: usize = 240;

// Sampling lives on the UI thread only. Thread-local storage keeps parallel
// tests independent and avoids locking on every frame.
thread_local! {
    static ENABLED: Cell<bool> = const { Cell::new(false) };
    static FRAMES: RefCell<VecDeque<f32>> = const { RefCell::new(VecDeque::new()) };
    static PHASES: RefCell<HashMap<&'static str, VecDeque<f32>>> = RefCell::new(HashMap::new());
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Stats {
    pub current: f32,
    pub average: f32,
    pub p95: f32,
    pub max: f32,
    pub samples: usize,
}

impl Stats {
    fn of(values: &VecDeque<f32>) -> Option<Self> {
        if values.is_empty() {
            return None;
        }
        let mut sorted: Vec<f32> = values.iter().copied().collect();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let average = sorted.iter().sum::<f32>() / sorted.len() as f32;
        let index = ((sorted.len() as f32 - 1.0) * 0.95).round() as usize;
        Some(Self {
            current: *values.back().unwrap_or(&0.0),
            average,
            p95: sorted[index.min(sorted.len() - 1)],
            max: *sorted.last().unwrap_or(&0.0),
            samples: sorted.len(),
        })
    }
}

pub(crate) fn enabled() -> bool {
    ENABLED.with(Cell::get)
}

pub(crate) fn set_enabled(enabled: bool) {
    ENABLED.with(|flag| flag.set(enabled));
    if !enabled {
        reset();
    }
}

pub(crate) fn reset() {
    FRAMES.with(|frames| frames.borrow_mut().clear());
    PHASES.with(|phases| phases.borrow_mut().clear());
}

pub(crate) fn record_frame(elapsed: Duration) {
    if !enabled() {
        return;
    }
    FRAMES.with(|frames| push_values(&mut frames.borrow_mut(), elapsed));
}

pub(crate) fn record_phase(name: &'static str, elapsed: Duration) {
    if !enabled() {
        return;
    }
    PHASES.with(|phases| push_values(phases.borrow_mut().entry(name).or_default(), elapsed));
}

fn push_values(values: &mut VecDeque<f32>, elapsed: Duration) {
    values.push_back(elapsed.as_secs_f32() * 1000.0);
    while values.len() > MAX_SAMPLES {
        values.pop_front();
    }
}

pub(crate) fn frame_stats() -> Option<Stats> {
    FRAMES.with(|frames| Stats::of(&frames.borrow()))
}

/// Phase timings ordered by average cost, most expensive first.
pub(crate) fn phase_stats() -> Vec<(&'static str, Stats)> {
    PHASES.with(|phases| {
        let mut stats: Vec<_> = phases
            .borrow()
            .iter()
            .filter_map(|(name, values)| Stats::of(values).map(|stats| (*name, stats)))
            .collect();
        stats.sort_by(|a, b| {
            b.1.average
                .partial_cmp(&a.1.average)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        stats
    })
}

/// Document shape shown next to the timings. Deliberately excludes the path.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DocumentInfo {
    pub bytes: usize,
    pub lines: usize,
    pub view: String,
    pub large: bool,
}

pub(crate) fn report_text(document: Option<&DocumentInfo>) -> String {
    let mut report = String::from("LiteText performance report (ms)\n");
    match frame_stats() {
        Some(stats) => report.push_str(&format!(
            "frame: n={} current={:.2} avg={:.2} p95={:.2} max={:.2}\n",
            stats.samples, stats.current, stats.average, stats.p95, stats.max
        )),
        None => report.push_str("frame: no samples\n"),
    }
    for (name, stats) in phase_stats() {
        report.push_str(&format!(
            "{name}: n={} current={:.2} avg={:.2} p95={:.2} max={:.2}\n",
            stats.samples, stats.current, stats.average, stats.p95, stats.max
        ));
    }
    if let Some(document) = document {
        report.push_str(&format!(
            "document: bytes={} lines={} view={} large={}\n",
            document.bytes, document.lines, document.view, document.large
        ));
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clear_all() {
        set_enabled(false);
        set_enabled(true);
    }

    // Run one mode per process: syntect compiles grammar patterns lazily.
    #[test]
    #[ignore = "manual first Markdown tab latency; run with --ignored --nocapture"]
    fn benchmark_markdown_switch() {
        use crate::{DARK, Lang, LoadedFile, markdown::Mode, workspace_theme};
        use eframe::egui;
        use std::{sync::atomic::AtomicU64, time::Instant};
        let mode = match std::env::var("LITETEXT_MD_MODE").as_deref() {
            Ok("live") => Mode::Live,
            Ok("split") => Mode::Split,
            _ => Mode::Source,
        };
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        workspace_theme::preload_syntaxes();
        let load = |name: &str, id| {
            let mut file = crate::background_io::load_with_encoding(
                std::path::Path::new(name),
                &false.into(),
                &AtomicU64::new(0),
                &AtomicU64::new(0),
                None,
            )
            .unwrap();
            file.id = id;
            file.markdown_mode = mode;
            file
        };
        let mut plain = load("README.md", 1);
        plain.language_override = Some("text".into());
        // The same text isolates tokenization; a different document avoids
        // warming egui's exact plain-text galley for the first Markdown frame.
        if std::env::var_os("LITETEXT_MD_DISTINCT").is_some() {
            plain.draft_text = Some("Plain text control.\n".into());
        }
        let mut md = load("README.md", 2);
        let mut other = load("README.md", 3);
        let draw = |file: &mut LoadedFile, label: &str| {
            let start = Instant::now();
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200., 800.),
                )),
                ..Default::default()
            };
            let output = ctx.run(input, |ctx| {
                workspace_theme::configure(file, &Default::default(), true);
                egui::CentralPanel::default().show(ctx, |ui| {
                    crate::draft_editor(ui, file, &DARK, false, Lang::ZhCn);
                });
            });
            let ui = start.elapsed();
            let _ = ctx.tessellate(output.shapes, output.pixels_per_point);
            eprintln!("{mode:?} {label} ui={ui:?} total={:?}", start.elapsed());
        };
        draw(&mut plain, "plain");
        let start = Instant::now();
        draw(&mut md, "first");
        workspace_theme::finish_markdown_jobs(&ctx);
        draw(&mut md, "colored");
        eprintln!("{mode:?} through-colored={:?}", start.elapsed());
        draw(&mut plain, "away");
        draw(&mut md, "return");
        draw(&mut other, "fresh-tab");
        workspace_theme::finish_markdown_jobs(&ctx);
    }

    // The editor-frame benchmark uses a test-only open path and keeps a second
    // copy for comparison. Measure the actual loader separately for peak RSS.
    #[test]
    #[ignore = "synthetic 256-byte log records from scripts/benchmark_macos.py"]
    fn benchmark_large_file_load() {
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
        let path = std::path::PathBuf::from(std::env::var_os("LITETEXT_BENCH_FILE").unwrap());
        let bytes = std::fs::metadata(&path).unwrap().len();
        let progress = AtomicU64::new(0);
        let total = AtomicU64::new(0);
        let start = std::time::Instant::now();
        let file = crate::background_io::load_with_encoding(
            &path,
            &AtomicBool::new(false),
            &progress,
            &total,
            None,
        )
        .unwrap();
        let elapsed = start.elapsed();
        assert_eq!(total.load(Ordering::Relaxed), bytes);
        assert_eq!(progress.load(Ordering::Relaxed), bytes);
        assert_eq!(file.draft_text.as_ref().unwrap().len() as u64, bytes);
        assert!(file.editor_state.large.active);
        let lines = file.editor_state.large.line_count();
        assert_eq!(lines as u64, bytes / 256 + 1);
        eprintln!("loaded {bytes} bytes, {lines} lines in {elapsed:?}");
    }

    #[test]
    fn statistics_report_average_p95_and_max() {
        clear_all();
        for value in 1..=100 {
            record_frame(Duration::from_micros(value * 1000));
        }
        let stats = frame_stats().expect("samples");
        assert_eq!(stats.samples, 100);
        assert_eq!(stats.current, 100.0);
        assert!((stats.average - 50.5).abs() < 0.01);
        assert_eq!(stats.max, 100.0);
        assert!((stats.p95 - 95.0).abs() < 1.5, "{stats:?}");
        set_enabled(false);
    }

    #[test]
    fn samples_are_bounded_reset_and_only_recorded_while_enabled() {
        clear_all();
        for value in 0..(MAX_SAMPLES + 40) {
            record_frame(Duration::from_millis(value as u64));
        }
        assert_eq!(frame_stats().unwrap().samples, MAX_SAMPLES);
        reset();
        assert!(frame_stats().is_none());
        set_enabled(false);
        record_frame(Duration::from_millis(5));
        assert!(frame_stats().is_none(), "disabled sampling must be free");
    }

    #[test]
    fn report_lists_expensive_phases_and_document_shape() {
        clear_all();
        record_phase("editor", Duration::from_millis(2));
        record_phase("editor", Duration::from_millis(4));
        record_phase("minimap", Duration::from_millis(1));
        record_frame(Duration::from_millis(8));
        let document = DocumentInfo {
            bytes: 2048,
            lines: 120,
            view: "Source".into(),
            large: false,
        };
        let report = report_text(Some(&document));
        assert!(report.contains("frame: n=1"));
        let editor = report.find("editor:").unwrap();
        let minimap = report.find("minimap:").unwrap();
        assert!(editor < minimap, "expensive phases first: {report}");
        assert!(report.contains("document: bytes=2048 lines=120 view=Source"));
        set_enabled(false);
    }
}
