//! Popups over text must be opaque from their first visible frame.

#[test]
fn navigation_rows_have_visible_focus_and_activate_with_enter() {
    for pal in [&DARK, &LIGHT] {
        for lang in [Lang::En, Lang::ZhCn] {
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let label = crate::i18n::tr(lang).workspace_theme;
            let mut target = None;
            let mut activated = false;
            let mut render = |events, focus| {
                ctx.run(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            ui.set_width(300.0);
                            let response = crate::ui_material::navigation(
                                ui,
                                pal,
                                label,
                                crate::ui_material::SettingsIcon::Theme,
                            );
                            if focus {
                                response.request_focus();
                            }
                            target = Some(response.rect);
                            activated |= response.clicked();
                        });
                    },
                )
            };
            render(vec![], false);
            render(
                vec![egui::Event::Key {
                    key: egui::Key::Tab,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                false,
            );
            let output = render(vec![], false);
            assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.stroke.width == 1.5 && r.stroke.color == crate::ui_material::accent(pal))));
            render(
                vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: Default::default(),
                }],
                false,
            );
            assert!(activated, "keyboard navigation: {lang:?}");
            assert_eq!(target.unwrap().height(), 36.0);
        }
    }
}

#[test]
fn subpage_navigation_is_single_compact_row_and_returns_without_closing() {
    for pal in [&DARK, &LIGHT] {
        for lang in [Lang::En, Lang::ZhCn] {
            for page in 0..7 {
                let ctx = egui::Context::default();
                crate::setup_fonts(&ctx);
                let mut app = LiteTextApp {
                    show_settings: true,
                    lang,
                    terminal_installed: Some(vec![]),
                    ..Default::default()
                };
                app.diagnostics_settings.unlocked = true;
                // Navigation tests must not race background font discovery, which
                // changes the centered window size between pointer down/up.
                app.font_scan.seed(vec![]);
                // Prevent cache inventory from inspecting the user's actual scratch directory.
                app.scratch_dir = Some(
                    std::env::temp_dir()
                        .join(format!("litetext-nav-no-directory-{}", std::process::id())),
                );
                match page {
                    0 => app.workspace_theme_page = true,
                    1 => app.font_page = true,
                    2 => app.shortcuts_page = true,
                    3 => app.about_page = true,
                    4 => app.diagnostics.page = true,
                    5 => app.updater.diagnostics.open = true,
                    _ => {
                        // Async inventory completion also resizes the centered window.
                        // Use a settled empty page before measuring the back button.
                        app.seed_empty_cache_inventory();
                        app.cache_center_page = true;
                    }
                }
                let mut output = draw(&ctx, &mut app, pal, vec![]);
                for _ in 0..5 {
                    output = draw(&ctx, &mut app, pal, vec![]);
                }
                let rect = |id| {
                    ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new(id)))
                        .unwrap()
                };
                let header = rect("settings_header_rect");
                let back = rect("settings_back_rect");
                let close = rect("settings_close_rect");
                assert_eq!(back.size(), egui::vec2(32.0, 32.0));
                assert_eq!(close.size(), back.size());
                assert!(header.height() <= 34.0, "page {page}: {header:?}");
                assert!((back.center().y - close.center().y).abs() <= 1.0);
                assert!(back.right() < close.left());
                assert!(
                    header.width() > 300.0,
                    "header must fill the page width: {page} {header:?}"
                );
                assert!(
                    (header.right() - close.right()).abs() <= 1.0,
                    "close button belongs at the far right"
                );
                assert!(!output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == crate::i18n::tr(lang).settings && header.contains(t.pos))), "subpage header must not repeat home title: page {page}");
                click(&ctx, &mut app, pal, back.center());
                assert!(
                    app.show_settings
                        && !app.workspace_theme_page
                        && !app.font_page
                        && !app.shortcuts_page
                        && !app.about_page
                        && !app.diagnostics.page
                        && !app.updater.diagnostics.open
                        && !app.cache_center_page,
                    "return failed for page {page}, language {lang:?}, dark {}",
                    pal.dark
                );
                assert!(app.io_error.is_none());
            }
        }
    }
}

#[test]
fn theme_reset_reports_live_palette_without_resetting_other_options() {
    for lang in [Lang::ZhCn, Lang::En] {
        for pal in [&DARK, &LIGHT] {
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let mut app = LiteTextApp {
                lang,
                show_settings: true,
                workspace_theme_page: true,
                ..Default::default()
            };
            app.workspace_theme.texture = crate::workspace_theme::Texture::Notebook;
            app.workspace_theme.syntax = false;
            app.workspace_theme.custom = Some(app.workspace_theme.colors(pal.dark));
            let mut output = draw(&ctx, &mut app, pal, vec![]);
            for _ in 0..5 {
                output = draw(&ctx, &mut app, pal, vec![]);
            }
            option_text(
                &output,
                if lang == Lang::ZhCn {
                    "使用自定义配色 · 即时生效"
                } else {
                    "Custom colors · applied live"
                },
            );
            let reset = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("theme_reset_rect")))
                .unwrap();
            click(&ctx, &mut app, pal, reset.center());
            let output = draw(&ctx, &mut app, pal, vec![]);
            assert!(app.workspace_theme.custom.is_none());
            assert!(!app.workspace_theme.syntax);
            assert_eq!(
                app.workspace_theme.texture,
                crate::workspace_theme::Texture::Notebook
            );
            option_text(
                &output,
                if lang == Lang::ZhCn {
                    "使用预设配色 · 即时生效"
                } else {
                    "Preset colors · applied live"
                },
            );
        }
    }
}

#[test]
fn font_feedback_reports_fallback_instead_of_claiming_success() {
    for lang in [Lang::ZhCn, Lang::En] {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let root = tempfile::tempdir().unwrap();
        let choice = crate::fonts::Choice {
            family: "Unavailable".into(),
            path: root.path().join("missing.ttf"),
            index: 0,
        };
        crate::fonts::apply(&ctx, Some(&choice));
        let mut app = LiteTextApp {
            lang,
            show_settings: true,
            font_page: true,
            workspace_font: Some(choice),
            ..Default::default()
        };
        app.font_scan.seed(vec![]);
        for _ in 0..5 {
            draw(&ctx, &mut app, &LIGHT, vec![]);
        }
        let output = draw(&ctx, &mut app, &LIGHT, vec![]);
        let expected = if lang == Lang::ZhCn {
            "字体不可用，已回退内置字体"
        } else {
            "Font unavailable; using the built-in font"
        };
        option_text(&output, expected);
        assert!(output.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == expected && t.galley.job.sections.iter().all(|section| section.format.color == LIGHT.danger))));
        let reset = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("font_reset_rect")))
            .unwrap();
        click(&ctx, &mut app, &LIGHT, reset.center());
        let output = draw(&ctx, &mut app, &LIGHT, vec![]);
        assert!(app.workspace_font.is_none());
        option_text(
            &output,
            if lang == Lang::ZhCn {
                "正在使用内置字体"
            } else {
                "Using the built-in font"
            },
        );
    }
}

#[test]
fn settings_scroll_hint_disappears_at_bottom_and_footer_stays_separate() {
    for pal in [&DARK, &LIGHT] {
        for lang in [Lang::En, Lang::ZhCn] {
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let mut app = LiteTextApp {
                show_settings: true,
                lang,
                terminal_installed: Some(vec![]),
                ..Default::default()
            };
            for _ in 0..8 {
                draw(&ctx, &mut app, pal, vec![]);
            }
            let (boundary, below) = ctx
                .data(|d| {
                    d.get_temp::<(egui::Rect, bool)>(egui::Id::new("settings_scroll_boundary"))
                })
                .unwrap();
            let viewport = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings_home_scroll_rect")))
                .unwrap();
            assert!(below);
            assert!(boundary.top() >= viewport.bottom());
            assert!(
                boundary.height() <= 40.0,
                "footer must stay a single compact row: {boundary:?}"
            );
            assert!(
                boundary.bottom() - viewport.bottom() <= 46.0,
                "footer must not regain a large chin"
            );
            for id in [
                "settings_repository_rect",
                "settings_version_rect",
                "settings_about_rect",
            ] {
                let control = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(id)))
                    .unwrap();
                assert!(
                    boundary.contains_rect(control),
                    "footer control clipped: {id} {control:?}"
                );
                assert!(
                    (control.center().y - boundary.center().y).abs() <= 1.0,
                    "footer control must be vertically centered: {id} {control:?} {boundary:?}"
                );
                assert!(
                    control.top() - boundary.top() >= 7.0,
                    "footer control must not touch separator: {id}"
                );
            }
            draw(
                &ctx,
                &mut app,
                pal,
                vec![
                    egui::Event::PointerMoved(viewport.center()),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -5000.0),
                        modifiers: Default::default(),
                    },
                ],
            );
            for _ in 0..40 {
                draw(&ctx, &mut app, pal, vec![]);
            }
            let (bottom, below) = ctx
                .data(|d| {
                    d.get_temp::<(egui::Rect, bool)>(egui::Id::new("settings_scroll_boundary"))
                })
                .unwrap();
            assert!(!below, "hint must disappear at bottom {lang:?}");
            assert!((bottom.top() - boundary.top()).abs() < 1.0);
            assert!(app.show_settings && app.io_error.is_none());
        }
    }
}

#[test]
fn settings_material_is_opaque_and_controls_fit_bilingual_narrow_windows() {
    for pal in [&DARK, &LIGHT] {
        for lang in [Lang::En, Lang::ZhCn] {
            for size in [egui::vec2(420.0, 760.0), egui::vec2(1200.0, 800.0)] {
                let ctx = egui::Context::default();
                crate::setup_fonts(&ctx);
                let mut app = LiteTextApp {
                    show_settings: true,
                    lang,
                    terminal_installed: Some(vec![]),
                    ..Default::default()
                };
                let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
                let mut output = None;
                for _ in 0..8 {
                    output = Some(ctx.run(
                        egui::RawInput {
                            screen_rect: Some(bounds),
                            ..Default::default()
                        },
                        |ctx| app.settings_window(ctx, pal),
                    ));
                }
                let output = output.unwrap();
                let close = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings_close_rect")))
                    .unwrap();
                assert!(bounds.contains_rect(close), "{size:?} {close:?}");
                let header = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings_header_rect")))
                    .unwrap();
                let content = ctx
                    .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings_home_scroll_rect")))
                    .unwrap();
                assert!(
                    header.height() <= 36.0,
                    "header should remain compact: {header:?}"
                );
                assert!(
                    (close.center().y - header.center().y).abs() <= 1.0,
                    "close button must be centered in header"
                );
                assert!(
                    content.top() - header.bottom() <= 14.0,
                    "header-to-content gap should stay compact"
                );
                let labels = [
                    crate::i18n::tr(lang).language,
                    if lang == Lang::ZhCn {
                        "标签栏排布"
                    } else {
                        "Tab bar layout"
                    },
                ];
                for (key, label) in ["settings_lang", "settings_tab_layout"]
                    .into_iter()
                    .zip(labels)
                {
                    let rect = ctx
                        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(key).with("button_rect")))
                        .unwrap();
                    assert!(bounds.contains_rect(rect), "{lang:?} {size:?}: {rect:?}");
                    assert_eq!(rect.height(), crate::SETTINGS_ROW_HEIGHT);
                    let label_rect = output
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::Shape::Text(t) if t.galley.text() == label => {
                                Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                            }
                            _ => None,
                        })
                        .unwrap();
                    assert!(
                        !label_rect.intersects(rect),
                        "label overlaps control: {label} {label_rect:?} {rect:?}"
                    );
                    assert_eq!(fill_at(&output, rect.center(), 20.0).a(), 255);
                }
                assert!(app.show_settings && app.io_error.is_none());
            }
        }
    }
}

use crate::{DARK, LIGHT, Lang, LiteTextApp, Palette};
use eframe::egui;

#[test]
fn long_dropdown_stays_on_screen_and_scrolls_to_last_option() {
    let ctx = egui::Context::default();
    let id = egui::Id::new("long-theme-list-test");
    let render = |events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(640.0, 420.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    crate::dropdown(
                        ui,
                        &DARK,
                        id,
                        "Theme 0".into(),
                        (0..25).map(|i| (format!("Theme {i}"), i)).collect(),
                        230.0,
                    );
                });
            },
        )
    };
    render(vec![]);
    ctx.memory_mut(|m| m.open_popup(id));
    for _ in 0..4 {
        render(vec![]);
    }
    let viewport = ctx
        .data(|d| d.get_temp::<egui::Rect>(id.with("options_viewport")))
        .unwrap();
    assert!(viewport.top() >= 0.0 && viewport.bottom() <= 420.0);
    assert!(
        (290.0..=301.0).contains(&viewport.height()),
        "long selector must show multiple rows: {viewport:?}"
    );
    render(vec![
        egui::Event::PointerMoved(viewport.center()),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -2000.0),
            modifiers: Default::default(),
        },
    ]);
    for _ in 0..30 {
        render(vec![]);
    }
    let last = ctx
        .data(|d| d.get_temp::<egui::Rect>(id.with(("option_rect", "Theme 24"))))
        .unwrap();
    assert!(
        viewport.intersects(last),
        "last option must be reachable: {last:?} / {viewport:?}"
    );
}

#[test]
fn general_and_terminal_selectors_share_width_and_centered_values() {
    for pal in [&DARK, &LIGHT] {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = LiteTextApp {
            show_settings: true,
            ..Default::default()
        };
        for _ in 0..3 {
            draw(&ctx, &mut app, pal, vec![]);
        }
        let output = draw(&ctx, &mut app, pal, vec![]);
        for (id, label) in [
            ("settings_lang", app.lang.native_name()),
            ("settings_tab_layout", "垂直"),
            ("settings_terminal", "系统默认"),
        ] {
            let rect = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(id).with("button_rect")))
                .unwrap();
            assert_eq!(rect.width(), crate::SETTINGS_SELECT_WIDTH);
            let text_center = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.text() == label => {
                        Some(text.pos.x + text.galley.size().x * 0.5)
                    }
                    _ => None,
                })
                .unwrap();
            assert!(
                (text_center - rect.center().x).abs() < 0.1,
                "{id}: {text_center} / {rect:?}"
            );
        }
    }
}

fn draw(
    ctx: &egui::Context,
    app: &mut LiteTextApp,
    pal: &Palette,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1000.0, 800.0),
            )),
            events,
            ..Default::default()
        },
        |ctx| app.settings_window(ctx, pal),
    )
}

fn click(
    ctx: &egui::Context,
    app: &mut LiteTextApp,
    pal: &Palette,
    pos: egui::Pos2,
) -> egui::FullOutput {
    let mut last = draw(ctx, app, pal, vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        last = draw(
            ctx,
            app,
            pal,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                },
            ],
        );
    }
    last
}

/// Find the language selector's shared-width painted background.
fn chip_rect(output: &egui::FullOutput) -> egui::Rect {
    output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect)
                if (rect.rect.width() - crate::SETTINGS_SELECT_WIDTH).abs() < 1.0
                    && (rect.rect.height() - crate::SETTINGS_ROW_HEIGHT).abs() < 1.0 =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .expect("language chip background must be painted")
}

/// Topmost painted rectangle containing `pos`; later shapes paint over earlier ones.
fn fill_at(output: &egui::FullOutput, pos: egui::Pos2, min_height: f32) -> egui::Color32 {
    output
        .shapes
        .iter()
        .rev()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Rect(rect)
                if rect.rect.height() >= min_height && rect.rect.contains(pos) =>
            {
                Some(rect.fill)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no background painted at {pos:?}"))
}

fn maybe_option_text(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    output.shapes.iter().find_map(|shape| match &shape.shape {
        egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos),
        _ => None,
    })
}

fn option_text(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
    output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == label => Some(text.pos),
            _ => None,
        })
        .unwrap_or_else(|| panic!("popup option {label:?} was not painted"))
}

#[test]
fn language_popup_and_selected_row_are_opaque_from_the_first_painted_frame() {
    for pal in [&DARK, &LIGHT] {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = LiteTextApp {
            lang: Lang::ZhCn,
            show_settings: true,
            terminal_installed: Some(vec![]),
            ..Default::default()
        };
        for _ in 0..4 {
            draw(&ctx, &mut app, pal, vec![]);
        }
        let rect = chip_rect(&draw(&ctx, &mut app, pal, vec![]));
        assert_eq!(
            fill_at(&draw(&ctx, &mut app, pal, vec![]), rect.center(), 20.0).a(),
            255
        );
        click(&ctx, &mut app, pal, rect.center());
        // While the list is open the chip keeps an opaque tint, and the list
        // frame/selected row must be opaque as soon as they are first painted
        // instead of fading over the settings text behind them.
        let mut checked_popup = false;
        for _ in 0..6 {
            let output = draw(&ctx, &mut app, pal, vec![]);
            assert_eq!(
                fill_at(&output, rect.center(), 20.0).a(),
                255,
                "open language chip must stay opaque"
            );
            if let Some(pos) = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.text() == "English" => Some(text.pos),
                _ => None,
            }) {
                assert_eq!(
                    fill_at(&output, pos, 40.0).a(),
                    255,
                    "language popup frame must not be translucent"
                );
                assert_eq!(
                    fill_at(&output, pos, 20.0).a(),
                    255,
                    "selected option row must not be translucent"
                );
                checked_popup = true;
                break;
            }
        }
        assert!(checked_popup, "language popup never painted");
        let english = option_text(&draw(&ctx, &mut app, pal, vec![]), "English");
        click(&ctx, &mut app, pal, english);
        for _ in 0..3 {
            draw(&ctx, &mut app, pal, vec![]);
        }
        assert_eq!(app.lang, Lang::En);
        let output = draw(&ctx, &mut app, pal, vec![]);
        assert!(
            !ctx.memory(|m| m.is_popup_open(egui::Id::new("settings_lang"))),
            "selecting a language must close the list"
        );
        assert_eq!(
            fill_at(&output, rect.center(), 20.0).a(),
            255,
            "closed language chip must be opaque"
        );
    }
}

#[test]
fn general_rows_share_one_uniform_gap() {
    let ctx = egui::Context::default();
    crate::setup_fonts(&ctx);
    let mut app = LiteTextApp {
        lang: Lang::ZhCn,
        show_settings: true,
        ..Default::default()
    };
    let mut output = draw(&ctx, &mut app, &DARK, vec![]);
    for _ in 0..3 {
        output = draw(&ctx, &mut app, &DARK, vec![]);
    }
    let labels = [
        "界面语言",
        "标签栏排布",
        "草稿首行作为标签标题",
        "编辑器预览视图",
        "启动时恢复上次会话",
        "本地文件改动自动保存",
        "撤销步数",
        "文字删除特效",
    ];
    let mut ys: Vec<f32> = labels
        .iter()
        .map(|label| option_text(&output, label).y)
        .collect();
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let gaps: Vec<f32> = ys.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let min = gaps.iter().copied().fold(f32::INFINITY, f32::min);
    let max = gaps.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(max - min < 0.6, "row gaps must match: {gaps:?}");
    assert!(
        (max - (crate::SETTINGS_ROW_HEIGHT + crate::SETTINGS_ROW_GAP)).abs() < 0.6,
        "row pitch must follow the shared control rhythm: {gaps:?}"
    );
}

#[test]
fn general_page_toggles_draft_titles_and_startup_restore() {
    let ctx = egui::Context::default();
    crate::setup_fonts(&ctx);
    let mut app = LiteTextApp {
        lang: Lang::ZhCn,
        show_settings: true,
        ..Default::default()
    };
    for _ in 0..3 {
        draw(&ctx, &mut app, &DARK, vec![]);
    }
    for (id, next) in [
        ("settings_draft_first_line_titles", true),
        ("settings_restore_session", false),
    ] {
        let chip = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(id).with("button_rect")))
            .unwrap();
        click(&ctx, &mut app, &DARK, chip.center());
        for _ in 0..3 {
            draw(&ctx, &mut app, &DARK, vec![]);
        }
        let wanted = if next { "是" } else { "否" };
        let option = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(id).with(("option_rect", wanted))))
            .unwrap();
        click(&ctx, &mut app, &DARK, option.center());
        let actual = match id {
            "settings_draft_first_line_titles" => app.draft_first_line_titles,
            _ => app.restore_session_on_startup,
        };
        assert_eq!(actual, next, "{id} must switch to the picked value");
    }
}

#[test]
fn editor_preview_dropdown_selects_all_three_modes() {
    for pal in [&DARK, &LIGHT] {
        for lang in [Lang::ZhCn, Lang::En] {
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let mut app = LiteTextApp { lang, show_settings: true, ..Default::default() };
            for _ in 0..3 { draw(&ctx, &mut app, pal, vec![]); }
            let id = egui::Id::new("settings_minimap_mode");
            for (mode, zh, en) in [
                (crate::minimap::Mode::Persistent, "常驻", "Persistent"),
                (crate::minimap::Mode::Off, "关闭", "Off"),
                (crate::minimap::Mode::Dynamic, "动态", "Dynamic"),
            ] {
                let chip = ctx.data(|d| d.get_temp::<egui::Rect>(id.with("button_rect"))).unwrap();
                click(&ctx, &mut app, pal, chip.center());
                for _ in 0..3 { draw(&ctx, &mut app, pal, vec![]); }
                let wanted = if lang == Lang::ZhCn { zh } else { en };
                let option = ctx.data(|d| d.get_temp::<egui::Rect>(id.with(("option_rect", wanted)))).unwrap();
                click(&ctx, &mut app, pal, option.center());
                assert_eq!(app.minimap_mode, mode);
                assert!(!ctx.memory(|m| m.is_popup_open(id)));
            }
        }
    }
}

#[test]
fn general_page_typing_effects_dropdown_toggles_both_ways() {
    for pal in [&DARK, &LIGHT] {
        for lang in [Lang::ZhCn, Lang::En] {
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let mut app = LiteTextApp {
                lang,
                show_settings: true,
                terminal_installed: Some(vec![]),
                ..Default::default()
            };
            app.font_scan.seed(vec![]);
            assert!(!app.typing_effects);
            for _ in 0..4 {
                draw(&ctx, &mut app, pal, vec![]);
            }
            let id = egui::Id::new("settings_typing_effects");
            let home = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings_home_scroll_rect")))
                .unwrap();
            // Keep this extra row's scrolling separate from the existing general
            // toggle smoke test, whose early controls should remain stationary.
            for _ in 0..20 {
                let chip = ctx
                    .data(|d| d.get_temp::<egui::Rect>(id.with("button_rect")))
                    .unwrap();
                if home.shrink(12.0).contains_rect(chip) {
                    break;
                }
                draw(
                    &ctx,
                    &mut app,
                    pal,
                    vec![
                        egui::Event::PointerMoved(home.center()),
                        egui::Event::MouseWheel {
                            unit: egui::MouseWheelUnit::Point,
                            delta: egui::vec2(0.0, -50.0),
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
            for _ in 0..8 {
                draw(&ctx, &mut app, pal, vec![]);
            }
            let output = draw(&ctx, &mut app, pal, vec![]);
            option_text(&output, if lang == Lang::ZhCn { "文字删除特效" } else { "Text deletion effects" });
            for enabled in [true, false] {
                let chip = ctx
                    .data(|d| d.get_temp::<egui::Rect>(id.with("button_rect")))
                    .unwrap();
                assert!(home.shrink(8.0).contains_rect(chip), "typing effects must be reachable: {chip:?}");
                assert_eq!(chip.width(), crate::SETTINGS_SELECT_WIDTH);
                assert_eq!(chip.height(), crate::SETTINGS_ROW_HEIGHT);
                click(&ctx, &mut app, pal, chip.center());
                for _ in 0..3 {
                    draw(&ctx, &mut app, pal, vec![]);
                }
                let wanted = match (lang == Lang::ZhCn, enabled) {
                    (true, true) => "是",
                    (true, false) => "否",
                    (false, true) => "Yes",
                    (false, false) => "No",
                };
                let option = ctx
                    .data(|d| d.get_temp::<egui::Rect>(id.with(("option_rect", wanted))))
                    .expect("typing effects must use the shared yes/no dropdown");
                click(&ctx, &mut app, pal, option.center());
                assert_eq!(app.typing_effects, enabled, "{lang:?}, dark {}", pal.dark);
                assert!(!ctx.memory(|m| m.is_popup_open(id)));
                assert_eq!(app.minimap_mode, crate::minimap::Mode::Dynamic);
                assert!(app.restore_session_on_startup);
                assert_eq!(app.auto_save_seconds, 0);
                assert_eq!(app.undo_limit, 50);
            }
        }
    }
}

#[test]
fn font_page_lists_system_fonts_and_applies_the_choice() {
    let ctx = egui::Context::default();
    crate::setup_fonts(&ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("HarmonyOS_Sans_Regular.ttf");
    std::fs::write(
        &path,
        include_bytes!("../assets/fonts/HarmonyOS_Sans_Regular.ttf"),
    )
    .unwrap();
    let mut app = LiteTextApp {
        lang: Lang::ZhCn,
        show_settings: true,
        ..Default::default()
    };
    app.font_scan.seed(vec![
        crate::fonts::SystemFont {
            family: "HarmonyOS Sans".into(),
            path: path.clone(),
            index: 0,
            chinese: true,
        },
        // With a Chinese UI this Latin-only row must not be listed.
        crate::fonts::SystemFont {
            family: "Latin Only".into(),
            path: path.clone(),
            index: 0,
            chinese: false,
        },
    ]);
    let mut output = draw(&ctx, &mut app, &DARK, vec![]);
    for _ in 0..3 {
        output = draw(&ctx, &mut app, &DARK, vec![]);
    }
    // Rows are taller now; scroll the card so the font entry is clickable.
    let home = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings_home_scroll_rect")))
        .unwrap();
    for _ in 0..20 {
        output = draw(
            &ctx,
            &mut app,
            &DARK,
            vec![
                egui::Event::PointerMoved(home.center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, -60.0),
                    modifiers: Default::default(),
                },
            ],
        );
        let rect = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings_font_rect")))
            .unwrap();
        if home.shrink(12.0).contains_rect(rect) {
            break;
        }
    }
    for _ in 0..12 {
        output = draw(&ctx, &mut app, &DARK, vec![]);
    }
    let entry = option_text(&output, "工作区字体");
    let _ = click(&ctx, &mut app, &DARK, entry);
    assert!(app.font_page && !app.shortcuts_page && !app.workspace_theme_page);
    // Let the centered window settle at the subpage's new dimensions before
    // turning a font row rect into a pointer target.
    for _ in 0..4 {
        draw(&ctx, &mut app, &DARK, vec![]);
    }
    let output = draw(&ctx, &mut app, &DARK, vec![]);
    assert!(
        output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, egui::Shape::Text(t)
        if t.galley.text() == "内置默认字体"))
    );
    // A Chinese UI hides faces that cannot set Chinese text.
    let latin_row = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("font_row", "Latin Only".to_owned()))));
    assert!(
        latin_row.is_none(),
        "non-Chinese fonts must be filtered out"
    );
    // Selecting the row stores the choice and applies it live.
    let row = ctx
        .data(|d| {
            d.get_temp::<egui::Rect>(egui::Id::new(("font_row", "HarmonyOS Sans".to_owned())))
        })
        .expect("the scanned family must be listed");
    click(&ctx, &mut app, &DARK, row.center());
    let choice = app.workspace_font.clone().expect("choice stored");
    assert_eq!(choice.family, "HarmonyOS Sans");
    assert_eq!(choice.path, path);
    // The current choice is painted in its own font: the preview image is a
    // mesh with a non-atlas texture inside the row.
    let output = draw(&ctx, &mut app, &DARK, vec![]);
    let row = ctx
        .data(|d| {
            d.get_temp::<egui::Rect>(egui::Id::new(("font_row", "HarmonyOS Sans".to_owned())))
        })
        .unwrap();
    let painted = output.shapes.iter().any(|s| match &s.shape {
        egui::Shape::Mesh(mesh) => {
            mesh.texture_id != egui::TextureId::default()
                && mesh.vertices.iter().any(|vertex| row.contains(vertex.pos))
        }
        _ => false,
    });
    assert!(
        painted,
        "the family name must be painted with its own font as a preview image"
    );
    // The size row edits the same field the zoom shortcuts adjust.
    let value = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("font_size_value_rect")))
        .expect("the size control must be visible");
    let plus = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("font_size_plus_rect")))
        .unwrap();
    let minus = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("font_size_minus_rect")))
        .unwrap();
    assert!(value.width() > 0.0);
    assert_eq!(app.workspace_font_size, 14.0);
    click(&ctx, &mut app, &DARK, plus.center());
    assert_eq!(app.workspace_font_size, 15.0);
    click(&ctx, &mut app, &DARK, minus.center());
    click(&ctx, &mut app, &DARK, minus.center());
    assert_eq!(app.workspace_font_size, 13.0);
    // The number shown here follows the field, so shortcut changes appear too.
    app.workspace_font_size = 20.0;
    let output = draw(&ctx, &mut app, &DARK, vec![]);
    assert!(
        output
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, egui::Shape::Text(t)
        if t.galley.text() == "20"))
    );
    // Clamping matches the shortcut bounds.
    app.workspace_font_size = 10.0;
    let _ = draw(&ctx, &mut app, &DARK, vec![]);
    click(&ctx, &mut app, &DARK, minus.center());
    assert_eq!(app.workspace_font_size, 10.0);
    let reset = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("font_reset_rect")))
        .unwrap();
    click(&ctx, &mut app, &DARK, reset.center());
    assert!(app.workspace_font.is_none());
    // Outside Chinese the full list is available again.
    app.lang = Lang::En;
    let _ = draw(&ctx, &mut app, &DARK, vec![]);
    let latin_row = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new(("font_row", "Latin Only".to_owned()))));
    assert!(latin_row.is_some(), "an English UI must list every family");
}

#[test]
fn shortcuts_page_offers_tab_close_modes_below_the_back_button() {
    for pal in [&DARK, &LIGHT] {
        let ctx = egui::Context::default();
        crate::setup_fonts(&ctx);
        let mut app = LiteTextApp {
            lang: Lang::ZhCn,
            show_settings: true,
            shortcuts_page: true,
            ..Default::default()
        };
        assert_eq!(app.tab_close_mode, crate::TabCloseMode::DoubleClick);
        let mut output = None;
        for _ in 0..4 {
            output = Some(draw(&ctx, &mut app, pal, vec![]));
        }
        let output = output.unwrap();
        let back = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings_back_rect")))
            .unwrap();
        let label = option_text(&output, "关闭标签方式");
        assert!(
            label.y > back.bottom(),
            "the tab-close row belongs below the back button"
        );
        assert_eq!(option_text(&output, "双击关闭").y, label.y);
        let chip = ctx
            .data(|d| {
                d.get_temp::<egui::Rect>(
                    egui::Id::new("settings_tab_close_mode").with("button_rect"),
                )
            })
            .expect("tab-close chip must be painted");
        click(&ctx, &mut app, pal, chip.center());
        let mut opened = None;
        for _ in 0..4 {
            let output = draw(&ctx, &mut app, pal, vec![]);
            if let Some(pos) = maybe_option_text(&output, "中键关闭") {
                opened = Some(pos);
                break;
            }
        }
        let option = opened.expect("the tab-close list must offer middle-click");
        click(&ctx, &mut app, pal, option + egui::vec2(4.0, 4.0));
        for _ in 0..3 {
            draw(&ctx, &mut app, pal, vec![]);
        }
        assert_eq!(app.tab_close_mode, crate::TabCloseMode::MiddleClick);
        let output = draw(&ctx, &mut app, pal, vec![]);
        assert!(!ctx.memory(|m| m.is_popup_open(egui::Id::new("settings_tab_close_mode"))));
        option_text(&output, "中键关闭");
    }
}

#[test]
fn scratch_open_folder_button_opens_the_configured_directory() {
    let ctx = egui::Context::default();
    crate::setup_fonts(&ctx);
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("drafts");
    let mut app = LiteTextApp {
        lang: Lang::ZhCn,
        show_settings: true,
        terminal_installed: Some(vec![]),
        scratch_dir: Some(root.clone()),
        ..Default::default()
    };
    for _ in 0..4 {
        let _ = draw(&ctx, &mut app, &DARK, vec![]);
    }
    let view = ctx
        .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("settings_home_scroll_rect")))
        .expect("settings scroll area");
    let mut open_rect = None;
    // Settle each wheel step before inspecting the hit area. Sending another
    // wheel event every frame accumulates smooth scrolling, so a button that
    // first becomes visible can move offscreen before the click is delivered.
    for _ in 0..80 {
        for _ in 0..30 {
            let _ = draw(&ctx, &mut app, &DARK, vec![]);
        }
        let current =
            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::new("scratch_open_folder_rect")));
        if let Some(rect) = current
            && view.shrink(8.0).contains_rect(rect)
        {
            open_rect = Some(rect);
            break;
        }
        let delta = if current.is_some_and(|rect| rect.top() < view.top() + 8.0) {
            100.0
        } else {
            -100.0
        };
        let _ = draw(
            &ctx,
            &mut app,
            &DARK,
            vec![
                egui::Event::PointerMoved(view.center()),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, delta),
                    modifiers: Default::default(),
                },
            ],
        );
    }
    let open_rect = open_rect.expect("the scratch folder buttons must become reachable");
    assert!(
        open_rect.is_positive() && view.shrink(8.0).contains_rect(open_rect),
        "the button needs a visible hit area: {open_rect:?} inside {view:?}"
    );
    assert!(!root.exists(), "the configured folder is created on demand");
    click(&ctx, &mut app, &DARK, open_rect.center());
    assert!(
        root.exists(),
        "the open-folder button must create and reveal the configured folder"
    );
    assert!(app.io_error.is_none(), "{:?}", app.io_error);
}
