//! Offscreen application-level measurements. Run one benchmark per process.
use crate::LiteTextApp;
use eframe::{App, egui};
use std::time::{Duration, Instant};

struct Window {
    app: LiteTextApp,
    ctx: egui::Context,
    frame: eframe::Frame,
    clock: Instant,
    dir: tempfile::TempDir,
}

impl Window {
    fn new() -> Self {
        let win = Self::without_fonts();
        crate::setup_fonts(&win.ctx);
        win
    }

    fn without_fonts() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut app = LiteTextApp {
            scratch_dir: Some(dir.path().join("drafts")),
            recovery_path_override: Some(dir.path().join("session.json")),
            ..Default::default()
        };
        app.updater.skip_status_file();
        let ctx = egui::Context::default();
        crate::ime::install(&ctx);
        Self {
            app,
            ctx,
            frame: eframe::Frame::_new_kittest(),
            clock: Instant::now(),
            dir,
        }
    }

    fn tick(&mut self, focused: bool) -> Duration {
        self.input(focused, Vec::new())
    }

    fn input(&mut self, focused: bool, events: Vec<egui::Event>) -> Duration {
        let raw = egui::RawInput {
            events,
            time: Some(self.clock.elapsed().as_secs_f64()),
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1080., 720.),
            )),
            focused,
            ..Default::default()
        };
        let output = self
            .ctx
            .run(raw, |ctx| self.app.update(ctx, &mut self.frame));
        let _ = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
    }

    #[cfg(target_os = "macos")]
    fn load(&mut self, name: &str, body: &str) -> u64 {
        let path = self.dir.path().join(name);
        std::fs::write(&path, body).unwrap();
        let mut file = crate::background_io::load_with_encoding(
            &path,
            &false.into(),
            &0.into(),
            &0.into(),
            None,
        )
        .unwrap();
        let id = self.app.next_file_id;
        self.app.next_file_id += 1;
        file.id = id;
        self.app.files.push(file);
        id
    }

    fn log(&mut self) {
        let path = self.dir.path().join("large.log");
        std::fs::write(&path, format!("{}\n", "a".repeat(255)).repeat(131_072)).unwrap();
        let mut file = crate::background_io::load_with_encoding(
            &path,
            &false.into(),
            &0.into(),
            &0.into(),
            None,
        )
        .unwrap();
        file.id = self.app.next_file_id;
        self.app.next_file_id += 1;
        self.app.focus_opened(file.id, true);
        self.app.files.push(file);
    }
}

#[cfg(target_os = "macos")]
fn resident_mib() -> f64 {
    let mut info = std::mem::MaybeUninit::<libc::proc_taskinfo>::uninit();
    let len = std::mem::size_of::<libc::proc_taskinfo>() as i32;
    // SAFETY: only query this benchmark process, and read a complete structure.
    unsafe {
        assert_eq!(
            libc::proc_pidinfo(
                std::process::id() as i32,
                libc::PROC_PIDTASKINFO,
                0,
                info.as_mut_ptr().cast(),
                len
            ),
            len
        );
        info.assume_init().pti_resident_size as f64 / 1048576.
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "run each font stack in its own isolated macOS test process"]
fn benchmark_empty_workspace() {
    let profile = std::env::var_os("LT_BASE_FONTS").is_none();
    let mut win = Window::without_fonts();
    let snapshot = || (heap_mib(), resident_mib());
    let before = snapshot();
    let start = Instant::now();
    if profile {
        crate::typography::install_font_rendering(&win.ctx);
        win.app.apply_font_choice(&win.ctx);
    } else {
        crate::setup_fonts(&win.ctx);
    }
    let fonts = start.elapsed();
    let definitions = snapshot();
    let first = Instant::now();
    win.tick(false);
    let first = first.elapsed();
    let rendered = snapshot();
    for _ in 0..4 {
        win.tick(false);
    }
    let warm = snapshot();
    // Serialize preloading here so that its allocations can be attributed.
    let syntax = Instant::now();
    crate::workspace_theme::preload_syntaxes();
    let syntax = syntax.elapsed();
    let ready = snapshot();
    eprintln!(
        "profile={profile} fonts_ms={:.3} first_ms={:.3} total_ms={:.3} syntax_ms={:.3}",
        fonts.as_secs_f64() * 1000.,
        first.as_secs_f64() * 1000.,
        (fonts + first).as_secs_f64() * 1000.,
        syntax.as_secs_f64() * 1000.
    );
    for (label, (heap, rss)) in [
        ("initial", before),
        ("definitions", definitions),
        ("first", rendered),
        ("warm", warm),
        ("syntax", ready),
    ] {
        eprintln!("{label} heap={heap:.2} rss={rss:.2} MiB");
    }
    win.ctx.fonts(|fonts| {
        eprintln!(
            "atlas={:?} layouts={}",
            fonts.font_image_size(),
            fonts.num_galleys_in_cache()
        );
        let lock = fonts.lock();
        for (name, data) in &lock.fonts.definitions().font_data {
            let capacity = match &data.font {
                std::borrow::Cow::Borrowed(_) => 0,
                std::borrow::Cow::Owned(bytes) => bytes.capacity(),
            };
            eprintln!(
                "font={name} size={} capacity={} face={}",
                data.font.len(),
                capacity,
                data.index
            );
        }
    });
}

#[cfg(target_os = "macos")]
fn heap_mib() -> f64 {
    #[repr(C)]
    #[derive(Default)]
    struct Stats {
        blocks: u32,
        used: usize,
        peak: usize,
        allocated: usize,
    }
    unsafe extern "C" {
        fn malloc_zone_statistics(zone: *mut std::ffi::c_void, stats: *mut Stats);
    }
    let mut stats = Stats::default();
    // SAFETY: null requests all zones; Stats matches Darwin malloc_statistics_t.
    unsafe { malloc_zone_statistics(std::ptr::null_mut(), &mut stats) };
    stats.used as f64 / 1048576.
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "large paste through App::update, including the first offscreen frame"]
fn benchmark_paste_frame() {
    let mib: usize = std::env::var("LT_PASTE_MIB")
        .unwrap_or_else(|_| "8".into())
        .parse()
        .unwrap();
    assert!(matches!(mib, 4 | 8 | 16 | 32));
    let mut win = Window::new();
    let half = format!("{}\r\n", "a".repeat(126)).repeat(4096);
    let source = format!("{half}选区🙂{half}");
    let id = win.load("paste.txt", &source);
    win.app.focus_opened(id, false);
    win.app.active_mut().unwrap().editor_state.pending_selection = Some(half.len() + 3..half.len());
    for _ in 0..4 {
        win.tick(true);
    }
    let payload = "行🙂\n".repeat(mib * 131_072);
    let inserted = payload.len();
    let heap = heap_mib();
    let start = Instant::now();
    win.input(true, vec![egui::Event::Paste(payload)]);
    let elapsed = start.elapsed();
    let next = Instant::now();
    win.tick(true);
    let next = next.elapsed();
    eprintln!(
        "paste-frame {mib} MiB: first={elapsed:?} next={next:?} heap_delta={:.2} MiB",
        heap_mib() - heap
    );
    let file = win.app.active_mut().unwrap();
    let verify = |file: &crate::LoadedFile| {
        let text = file.draft_text.as_deref().unwrap();
        assert_eq!(text.len(), 2 * half.len() + inserted);
        assert!(text.starts_with(&half) && text.ends_with(&half));
        let (rows, tail) = text.as_bytes()[half.len()..half.len() + inserted].as_chunks::<8>();
        assert!(tail.is_empty() && rows.iter().all(|row| row == "行🙂\n".as_bytes()));
        assert_eq!(file.line_count(), 8193 + mib * 131_072);
        assert_eq!(
            file.editor_state.cursor.unwrap().primary.index,
            half.len() + mib * 131_072 * 3
        );
        assert!(file.is_modified());
    };
    verify(file);
    assert!(crate::text_tools::document_history(file, &win.ctx, false));
    assert!(file.draft_text.as_ref() == Some(&source));
    assert!(!file.is_modified());
    assert!(crate::text_tools::document_history(file, &win.ctx, true));
    verify(file);
    assert!(std::fs::read(&file.path).unwrap() == source.as_bytes());
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "mixed source/preview tabs, syntax scrolling and JSON folding"]
fn benchmark_mixed_tabs() {
    let mut win = Window::new();
    win.ctx.style_mut(|s| s.animation_time = 0.);
    let mut ids = Vec::new();
    for n in 0..3 {
        let row = format!("# {n} {}\n", "prefix ".repeat(7));
        ids.push(win.load(&format!("{n}.py"), &row.repeat(8192)));
        let entry = format!(
            "  {{\n    \"value\": \"{n} 中文🙂 {}\"\n  }}",
            "x".repeat(40)
        );
        ids.push(win.load(
            &format!("{n}.json"),
            &format!("[\n{}{entry}\n]", format!("{entry},\n").repeat(4095)),
        ));
        for mode in [crate::markdown::Mode::Source, crate::markdown::Mode::Live] {
            let markdown = format!(
                "## Section {n}\n\n**中文** `code` and text\n\n```python\nprint({n})\n```\n\n"
            )
            .repeat(64);
            ids.push(win.load(&format!("{n}-{mode:?}.md"), &markdown));
            win.app.files.last_mut().unwrap().markdown_mode = mode;
        }
    }
    for cycle in 0..=100 {
        for (idx, &id) in ids.iter().enumerate() {
            win.app.focus_opened(id, false);
            if idx % 4 == 0 {
                let file = win.app.active_mut().unwrap();
                let at = file
                    .editor_state
                    .large
                    .line_start(file.draft_text.as_deref().unwrap(), cycle * 64)
                    .unwrap();
                file.editor_state.pending_selection = Some(at..at + 2);
            }
            if idx % 4 == 1 && cycle > 0 {
                win.app
                    .active_mut()
                    .unwrap()
                    .editor_state
                    .folds
                    .toggle_depth(1);
            }
            win.tick(true);
            let file = win.app.active().unwrap();
            if idx % 4 == 1 {
                assert_eq!(file.editor_state.folds.collapsed(1), cycle % 2 == 1);
                assert_eq!(file.editor_state.folds.hidden(2), cycle % 2 == 1);
            }
            assert!(!file.is_modified());
        }
        if matches!(cycle, 0 | 10 | 25 | 50 | 75 | 100) {
            crate::workspace_theme::finish_markdown_jobs(&win.ctx);
            eprintln!(
                "mixed {cycle}: heap={:.2} rss={:.2} MiB",
                heap_mib(),
                resident_mib()
            );
        }
    }
    for file in &win.app.files {
        assert_eq!(
            file.draft_text.as_ref().unwrap().as_bytes(),
            file.saved_bytes.as_ref()
        );
    }
    for id in ids {
        win.app.close_tab(id);
    }
    for _ in 0..5 {
        win.tick(false);
    }
    assert!(win.app.files.is_empty());
    eprintln!(
        "mixed closed: heap={:.2} rss={:.2} MiB",
        heap_mib(),
        resident_mib()
    );
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "macOS multi-tab heap, RSS and offscreen switching; run in a fresh process"]
fn benchmark_tab_switches() {
    const SMALL: usize = 24;
    const TOTAL: usize = SMALL + 8;
    let mut win = Window::without_fonts();
    crate::typography::install_font_rendering(&win.ctx);
    win.app.apply_font_choice(&win.ctx);
    crate::workspace_theme::preload_syntaxes();
    win.ctx.style_mut(|s| s.animation_time = 0.);
    for _ in 0..5 {
        win.tick(false);
    }
    let show = |label: &str| {
        eprintln!(
            "{label}: heap={:.2} rss={:.2} MiB",
            heap_mib(),
            resident_mib()
        );
    };
    show("warm");
    let body = |n: usize| {
        let (width, rows) = if n < SMALL { (32, 1536) } else { (128, 8192) };
        let mut row = format!("{n:02} a中🙂 ");
        row.push_str(&"x".repeat(width - row.len() - 2));
        row.push_str("\r\n");
        row.repeat(rows)
    };
    let mut ids = Vec::new();
    for n in 0..TOTAL {
        let path = win.dir.path().join(format!("{n}.txt"));
        std::fs::write(&path, body(n)).unwrap();
        let mut file = crate::background_io::load_with_encoding(
            &path,
            &false.into(),
            &0.into(),
            &0.into(),
            None,
        )
        .unwrap();
        file.id = win.app.next_file_id;
        win.app.next_file_id += 1;
        ids.push(file.id);
        let at = file.character_count / 2;
        file.editor_state.pending_selection = Some(at + 4..at);
        win.app.files.push(file);
        if n + 1 == SMALL {
            show("24 x 48 KiB loaded");
        }
    }
    show("plus 8 x 1 MiB loaded");
    let scroll = |win: &Window, id| {
        win.ctx
            .data(|d| {
                d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                    "editor_scroll_geometry",
                    id,
                )))
            })
            .unwrap()
            .1
    };
    let mut positions = Vec::new();
    let mut times = [Vec::new(), Vec::new()];
    for cycle in 0..=5 {
        for (n, &id) in ids.iter().enumerate() {
            let start = Instant::now();
            win.app.focus_opened(id, false);
            win.tick(true);
            let elapsed = start.elapsed();
            if cycle == 0 {
                for _ in 0..2 {
                    win.tick(true);
                }
                let pos = scroll(&win, id);
                assert!(pos.y > 0.);
                positions.push(pos);
            } else {
                times[usize::from(n >= SMALL)].push(elapsed);
                assert_eq!(scroll(&win, id), positions[n]);
            }
            let file = win.app.active().unwrap();
            let at = file.character_count / 2;
            let cursor = file.editor_state.cursor.unwrap();
            assert_eq!((cursor.secondary.index, cursor.primary.index), (at + 4, at));
            assert!(!file.is_modified());
        }
        show(&format!("cycle {cycle}"));
    }
    for (kind, mut t) in ["48 KiB", "1 MiB"].into_iter().zip(times) {
        t.sort();
        eprintln!(
            "{kind}: n={} median={:?} p95={:?}",
            t.len(),
            t[t.len() / 2],
            t[t.len() * 95 / 100 - 1]
        );
    }
    for file in &mut win.app.files {
        for _ in 0..12 {
            crate::text_tools::replace_range(file, &win.ctx, 0..0, "!".into());
        }
    }
    show("12 edits per tab");
    for (n, &id) in ids.iter().enumerate() {
        win.app.focus_opened(id, false);
        win.tick(true);
        let file = win.app.active_mut().unwrap();
        let original = body(n);
        assert!(file.draft_text.as_deref() == Some(&format!("{}{original}", "!".repeat(12))));
        for _ in 0..12 {
            assert!(crate::text_tools::document_history(file, &win.ctx, false));
        }
        assert!(file.draft_text.as_ref() == Some(&original));
        assert!(!file.is_modified());
    }
    show("after undo");
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "macOS live malloc bytes; use one isolated process"]
fn benchmark_tab_release() {
    let mut win = Window::new();
    let show = |win: &Window, stage: &str| {
        let states = win
            .ctx
            .data(|d| d.count::<egui::text_edit::TextEditState>());
        eprintln!(
            "{stage}: heap={:.2} MiB, TextEdit states={states}",
            heap_mib()
        );
    };
    for _ in 0..4 {
        win.tick(false);
    }
    show(&win, "warm");
    win.log();
    for _ in 0..5 {
        win.tick(false);
    }
    show(&win, "32 MiB log open");
    win.app.close_tab(win.app.active_id.unwrap());
    for _ in 0..4 {
        win.tick(false);
    }
    show(&win, "log closed");
    let body = format!("{}\n", "a".repeat(127)).repeat(384);
    for i in 1..=24 {
        win.app.new_document();
        let id = win.app.active_id.unwrap();
        let file = win.app.active_mut().unwrap();
        file.draft_text = Some(body.clone());
        file.sync_draft();
        for _ in 0..32 {
            crate::text_tools::replace_range(file, &win.ctx, 0..0, "x".into());
        }
        win.app.close_tab(id);
        win.tick(false);
        if i % 8 == 0 {
            show(&win, &format!("{i} edited tabs closed"));
        }
    }
    assert!(win.app.can_reopen_closed());
}

#[test]
#[ignore = "timed egui idle replay, including delayed and worker repaints"]
fn benchmark_idle_frames() {
    let mut win = Window::new();
    let (tx, rx) = std::sync::mpsc::channel();
    win.ctx.set_request_repaint_callback(move |info| {
        if info.delay.is_zero() {
            let _ = tx.send(());
        }
    });
    for (label, focused) in [("blank", false), ("log", false), ("caret", true)] {
        if label == "log" {
            win.log();
        }
        if focused {
            win.app.focus_editor = win.app.active_id;
        }
        win.app.write_recovery().unwrap();
        let warm = Instant::now();
        while warm.elapsed() < Duration::from_millis(400) {
            win.tick(focused);
            std::thread::sleep(Duration::from_millis(16));
        }
        let start = Instant::now();
        let budget = Duration::from_secs(7);
        let mut work = Duration::ZERO;
        let mut frames = 0;
        while start.elapsed() < budget {
            while rx.try_recv().is_ok() {}
            let at = Instant::now();
            let delay = win.tick(focused);
            work += at.elapsed();
            frames += 1;
            let wait = delay
                .max(Duration::from_millis(16))
                .min(budget.saturating_sub(start.elapsed()));
            if delay.is_zero() {
                std::thread::sleep(wait);
            } else {
                let _ = rx.recv_timeout(wait);
            }
        }
        eprintln!(
            "idle {label}: {frames} frames in {:?}, frame work={work:?}",
            start.elapsed()
        );
    }
}
