use super::*;
use egui::{Event, Key, Modifiers, PointerButton};

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        modifiers,
        physical_key: None,
        pressed: true,
        repeat: false,
    }
}

fn offset(h: &Harness) -> (egui::Id, egui::Vec2) {
    let (id, pos, _) = h
        .ctx
        .data(|d| {
            d.get_temp::<(egui::Id, egui::Vec2, egui::Rect)>(egui::Id::new((
                "editor_scroll_geometry",
                1u64,
            )))
        })
        .unwrap();
    (id, pos)
}

fn scrolled(source: &str) -> Harness {
    let mut h = Harness::new(source);
    let id = offset(&h).0;
    let mut scroll = egui::scroll_area::State::load(&h.ctx, id).unwrap();
    scroll.offset = egui::vec2(800., 950.);
    scroll.store(&h.ctx, id);
    for _ in 0..4 {
        h.run(vec![]);
    }
    let (_, pos) = offset(&h);
    assert!(pos.x > 500. && pos.y > 500., "{pos:?}");
    h
}

fn copied(output: &egui::FullOutput, expected: &str) {
    assert!(
        output
            .platform_output
            .commands
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::CopyText(value) if value == expected)),
        "expected {} bytes",
        expected.len()
    );
}

fn click(h: &mut Harness, pos: egui::Pos2) {
    for down in [true, false] {
        h.button(pos, PointerButton::Primary, down);
    }
}

// Check the actual stroke, its clip and the IME anchor independently of the
// document selection. A correct global cursor can still paint at a chunk edge.
fn assert_painted_caret(output: &egui::FullOutput, expected: egui::Pos2) {
    let ime = output.platform_output.ime.expect("focused text editor");
    let center = ime.cursor_rect.center();
    assert!(
        center.distance(expected) < 1.,
        "IME at {center:?}, expected {expected:?}"
    );
    let (painted, anchor) = crate::caret_motion::tests::positions(output);
    assert_eq!(painted, anchor);
    assert!(
        output.shapes.iter().any(|shape| {
            matches!(shape.shape, egui::Shape::LineSegment { points, .. }
            if points[0].distance(ime.cursor_rect.center_top()) < 0.01
            && points[1].distance(ime.cursor_rect.center_bottom()) < 0.01
            && shape.clip_rect.contains(center))
        }),
        "caret is outside its clip at {center:?}"
    );
}

#[test]
fn triple_click_paints_the_next_line_caret_on_release_and_idle() {
    for (word, ending, next) in [
        ("x".repeat(400_000), "\n", "AFTER\n"),
        ("中".repeat(100_000), "\r\n", "🙂下一行"),
        ("x".repeat(80_000), "\n", ""),
        ("连续中文".into(), "\r\n", "AFTER"),
    ] {
        let source = format!("BEFORE\n{word}{ending}{next}");
        let mut h = Harness::new(&source);
        crate::ime::install(&h.ctx);
        let pos = egui::pos2(55., h.row_pos(1).y);
        let next_y = h.row_pos(2).y;
        let output = h.run(vec![]);
        let body = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text().starts_with("BEFORE\n") => Some(t),
                _ => None,
            })
            .unwrap();
        let left = body.pos.x;
        assert!(body.galley.text().ends_with(&format!("\n{next}")));
        let before = offset(&h);
        let builds = h.state.large.window_builds;
        click(&mut h, pos);
        h.button(pos, PointerButton::Primary, true);
        let double = h.button(pos, PointerButton::Primary, false);
        let word_end = double.platform_output.ime.unwrap().cursor_rect.center();
        assert!((word_end.y - pos.y).abs() < 1. && word_end.x > pos.x);
        if word.len() < 100 {
            let expected = body
                .galley
                .pos_from_ccursor(egui::text::CCursor::new(7 + word.chars().count()));
            assert_painted_caret(&double, body.pos + expected.center().to_vec2());
        }
        assert_eq!(h.state.cursor_line, 1);
        assert_eq!(h.state.selected_characters, word.chars().count());
        copied(&h.run(vec![Event::Copy]), &word);
        h.button(pos, PointerButton::Primary, true);
        let release = h.button(pos, PointerButton::Primary, false);
        assert_eq!(h.state.cursor_line, 2);
        assert_eq!(
            h.state.cursor.unwrap().primary.index,
            "BEFORE\n".len() + word.chars().count() + ending.len()
        );
        for output in [release, h.run(vec![]), h.run(vec![])] {
            assert_painted_caret(&output, egui::pos2(left, next_y));
        }
        copied(&h.run(vec![Event::Copy]), &format!("{word}{ending}"));
        assert_eq!(offset(&h), before);
        assert_eq!(h.state.large.window_builds, builds);
        assert!(h.state.large.laid_out_bytes <= 64 * 1024);
        assert_eq!(h.text, source);
        h.run(vec![key(Key::ArrowRight, Modifiers::NONE)]);
        h.run(vec![Event::Text("!".into())]);
        assert_eq!(h.text, format!("BEFORE\n{word}{ending}!{next}"));
    }
}

#[test]
fn projected_rows_after_long_lines_stay_clickable_and_edit_the_source() {
    let first = "中".repeat(100_000);
    let second = "y".repeat(100_000);
    let source = format!("{first}\r\n{second}\nAFTER");
    let mut h = Harness::new(&source);
    let pos = egui::pos2(55., h.row_pos(1).y);
    let next_y = h.row_pos(2).y;
    let output = h.run(vec![]);
    let body = output
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().ends_with("\nAFTER") => Some(t),
            _ => None,
        })
        .unwrap();
    let next = egui::pos2(body.pos.x, next_y);
    for _ in 0..3 {
        click(&mut h, pos);
    }
    assert_painted_caret(&h.run(vec![]), next);
    copied(&h.run(vec![Event::Copy]), &format!("{second}\n"));
    assert!(h.state.large.laid_out_bytes <= 64 * 1024);
    h.frame += 60;
    click(
        &mut h,
        next + egui::vec2(body.galley.rows[2].x_offset(2), 0.),
    );
    assert_eq!(
        h.state.cursor.unwrap().primary.index,
        source.chars().count() - 3
    );
    h.run(vec![Event::Text("!".into())]);
    assert_eq!(h.text, format!("{first}\r\n{second}\nAF!TER"));
    h.run(vec![key(Key::Z, Modifiers::COMMAND)]);
    assert_eq!(h.text, source);
}

#[test]
fn gutter_and_triple_click_distinguish_empty_next_line_from_eof() {
    let word = "x".repeat(90_000);
    for ending in ["\r\n", ""] {
        let source = format!("{word}{ending}");
        let mut h = Harness::new(&source);
        crate::caret_motion::Feel::Classic.publish(&h.ctx);
        let number = h.row_pos(0);
        let body = egui::pos2(110., number.y);
        let before = offset(&h);
        let has_next = !ending.is_empty();
        let next_y = has_next.then(|| h.row_pos(1).y);
        for gutter in [true, false] {
            h.frame += 60;
            if gutter {
                click(&mut h, number);
            } else {
                for _ in 0..3 {
                    click(&mut h, body);
                }
            }
            let out = h.run(vec![]);
            assert_eq!(h.state.cursor_line, usize::from(has_next));
            assert_eq!(h.state.cursor.unwrap().primary.index, source.len());
            let anchor = out.platform_output.ime.unwrap().cursor_rect.center();
            if let Some(y) = next_y {
                let left = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text().starts_with("xxxx") => {
                            Some(t.pos.x)
                        }
                        _ => None,
                    })
                    .unwrap();
                assert_painted_caret(&out, egui::pos2(left, y));
            } else {
                assert!((anchor.y - number.y).abs() < 1. && anchor.x > 800.);
            }
            copied(&h.run(vec![Event::Copy]), &source);
            assert_eq!(offset(&h), before);
        }
    }
}

#[test]
fn wide_word_and_line_do_not_scroll_to_their_end() {
    for width in [12_000, 400_000] {
        let prefix = "前🙂\n".repeat(62);
        let word = "x".repeat(width);
        let line = format!("{word} 中文🙂\r\n");
        let original = format!("{prefix}{line}{}", "after\n".repeat(60));
        let mut h = scrolled(&original);
        let pos = egui::pos2(220., h.row_pos(62).y);
        let before = offset(&h);
        let builds = h.state.large.window_builds;
        click(&mut h, pos);
        click(&mut h, pos);
        h.run(vec![]);
        assert_eq!(offset(&h), before, "double-click, width={width}");
        assert_eq!(h.state.selected_characters, width);
        click(&mut h, pos);
        let cursor = h.state.cursor.unwrap();
        assert_eq!(cursor.secondary.index, prefix.chars().count());
        assert_eq!(
            cursor.primary.index,
            prefix.chars().count() + line.chars().count()
        );
        assert_eq!(h.state.cursor_line, 63);
        assert_eq!(h.state.selected_characters, line.chars().count());
        copied(&h.run(vec![Event::Copy]), &line);
        for _ in 0..18 {
            h.run(vec![]);
            assert_eq!(offset(&h), before, "triple-click, width={width}");
        }
        assert_eq!(h.state.large.window_builds, builds);
        assert!(h.state.large.laid_out_bytes <= 64 * 1024);
        assert_eq!(h.text, original);
    }
}

#[test]
fn gutter_selects_original_breaks_in_both_directions_then_select_all() {
    for width in [12_000, 400_000] {
        let prefix = "before\n".repeat(62);
        let line = format!("{}中文🙂\r\n", "x".repeat(width));
        let original = format!("{prefix}{line}{}", "after\n".repeat(60));
        let mut h = scrolled(&original);
        let pos = h.row_pos(62);
        let before = offset(&h);
        click(&mut h, pos);
        assert_eq!(h.state.selected_characters, line.chars().count());
        assert_eq!(h.state.cursor_line, 63);
        copied(&h.run(vec![Event::Copy]), &line);
        h.select_rows(62, 60);
        let backwards = h.state.cursor.unwrap();
        assert_eq!(backwards.primary.index, 60 * 7);
        assert_eq!(
            backwards.secondary.index,
            prefix.len() + line.chars().count()
        );
        copied(
            &h.run(vec![Event::Copy]),
            &format!("before\nbefore\n{line}"),
        );
        h.run(vec![key(Key::A, Modifiers::COMMAND)]);
        assert_eq!(h.state.selection, None);
        assert_eq!(h.state.selected_characters, original.chars().count());
        copied(&h.run(vec![Event::Copy]), &original);
        for _ in 0..10 {
            h.run(vec![]);
            assert_eq!(offset(&h), before, "width={width}");
        }
    }
}

#[test]
fn triple_click_handles_empty_short_and_unterminated_lines() {
    for large in [false, true] {
        for (line, expected) in [
            (0, "中\r\n"),
            (1, "\n"),
            (2, "\r\n"),
            (3, "🙂\n"),
            (4, "last"),
        ] {
            let original = "中\r\n\n\r\n🙂\nlast";
            let mut h = Harness::new(original);
            h.state.large.active = large;
            h.run(vec![]);
            let pos = egui::pos2(70., h.row_pos(line).y);
            for _ in 0..3 {
                click(&mut h, pos);
            }
            assert_eq!(
                h.state.selected_characters,
                expected.chars().count(),
                "large={large} line={line}"
            );
            copied(&h.run(vec![Event::Copy]), expected);
            h.run(vec![Event::Text("X".into())]);
            let start: usize = original
                .split_inclusive('\n')
                .take(line)
                .map(str::len)
                .sum();
            let mut replaced = original.to_owned();
            replaced.replace_range(start..start + expected.len(), "X");
            assert_eq!(h.text, replaced);
            h.run(vec![key(Key::Z, Modifiers::COMMAND)]);
            assert_eq!(h.text, original);
        }
    }
}

#[test]
fn keyboard_extension_copy_and_all_preserve_view_then_navigation_reveals() {
    for width in [12_000, 400_000] {
        let prefix = "before\n".repeat(62);
        let original = format!("{prefix}{}\n{}", "x".repeat(width), "after\n".repeat(60));
        let mut h = scrolled(&original);
        let pos = egui::pos2(220., h.row_pos(62).y);
        click(&mut h, pos);
        let before = offset(&h);
        let at = h.state.cursor.unwrap().primary.index;
        assert!(at > prefix.len());
        h.run(vec![key(Key::End, Modifiers::SHIFT)]);
        assert_eq!(h.state.cursor.unwrap().primary.index, prefix.len() + width);
        copied(
            &h.run(vec![Event::Copy]),
            &original[at..prefix.len() + width],
        );
        for _ in 0..15 {
            h.run(vec![]);
            assert_eq!(offset(&h), before);
        }
        h.run(vec![key(Key::End, Modifiers::SHIFT | Modifiers::CTRL)]);
        copied(&h.run(vec![Event::Copy]), &original[at..]);
        h.run(vec![key(Key::A, Modifiers::COMMAND)]);
        copied(&h.run(vec![Event::Copy]), &original);
        assert_eq!(offset(&h), before);
        h.run(vec![key(Key::ArrowLeft, Modifiers::NONE)]);
        for _ in 0..30 {
            h.run(vec![]);
        }
        assert!(offset(&h).1.length() < 24., "{:?}", offset(&h));
        assert_eq!(h.state.cursor.unwrap().primary.index, 0);
    }
}

#[test]
fn select_all_stops_an_in_flight_caret_scroll_and_allows_wheel_input() {
    let source = format!("{}\n", "word ".repeat(240)).repeat(120);
    for large in [false, true] {
        let mut h = scrolled(&source);
        h.state.large.active = large;
        for _ in 0..3 {
            h.run(vec![]);
        }
        click(&mut h, egui::pos2(150., 120.));
        h.run(vec![key(Key::End, Modifiers::NONE)]);
        h.run(vec![]);
        let before = offset(&h);
        assert!(before.1.x > 800.);
        h.run(vec![key(Key::A, Modifiers::COMMAND)]);
        for _ in 0..20 {
            h.run(vec![]);
            assert_eq!(offset(&h), before);
        }
        h.run(vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(-45., -20.),
            modifiers: Modifiers::NONE,
        }]);
        h.run(vec![]);
        assert!(offset(&h).1.x > before.1.x && offset(&h).1.y > before.1.y);
        copied(&h.run(vec![Event::Copy]), &source);
    }
}

#[test]
fn wrapped_line_and_terminal_empty_row_keep_the_view_in_read_only_mode() {
    for large in [false, true] {
        let line = format!("{}\r\n", "word 中文🙂 ".repeat(750));
        let mut h = Harness::new(&format!("{line}tail\n"));
        h.state.large.active = large;
        h.state.tools.wrap = true;
        h.state.read_only = true;
        for _ in 0..4 {
            h.run(vec![]);
        }
        let id = offset(&h).0;
        let mut scroll = egui::scroll_area::State::load(&h.ctx, id).unwrap();
        scroll.offset.y = 400.;
        scroll.store(&h.ctx, id);
        h.run(vec![]);
        let before = offset(&h);
        assert_eq!(before.1.y, 400.);
        for _ in 0..3 {
            click(&mut h, egui::pos2(220., 120.));
        }
        copied(&h.run(vec![Event::Copy]), &line);
        h.run(vec![Event::Cut, Event::Text("X".into())]);
        assert_eq!(h.text, format!("{line}tail\n"));
        assert_eq!(offset(&h), before);

        let mut h = Harness::new("first\r\n");
        h.state.large.active = large;
        h.run(vec![]);
        let pos = h.row_pos(1);
        click(&mut h, pos);
        assert_eq!(h.state.selected_characters, 0);
        assert_eq!(h.state.cursor.unwrap().primary.index, h.text.len());
    }
}

#[test]
fn menu_copy_and_select_all_keep_the_same_mid_line_chunk() {
    let line = format!("中{}🙂\r\n", "sample ".repeat(60_000));
    let source = format!("{line}second");
    let mut h = Harness::new(&source);
    h.state.pending_selection = Some(150_000..150_000);
    for _ in 0..5 {
        h.run(vec![]);
    }
    let before = offset(&h);
    assert!(before.1.x > 10_000.);
    let builds = h.state.large.window_builds;
    let pos = egui::pos2(220., h.row_pos(0).y);
    for _ in 0..3 {
        click(&mut h, pos);
    }
    let menu = h.open_body(pos);
    copied(&h.click_menu(menu, crate::tr(h.lang).copy_lines), &line);
    let menu = h.open_menu(0);
    h.click_menu(menu, crate::tr(h.lang).select_all);
    copied(&h.run(vec![Event::Copy]), &source);
    for _ in 0..6 {
        h.run(vec![]);
    }
    assert_eq!(offset(&h), before);
    assert_eq!(h.state.large.window_builds, builds);
}

#[test]
fn folded_header_copy_and_all_preserve_folds_and_full_source() {
    for large in [false, true] {
        let source = format!(
            "[\r\n  [\r\n{}0\r\n  ],\r\n  null\r\n]",
            "    1,\r\n".repeat(200)
        );
        let mut h = Harness::new(&source);
        h.state.large.active = large;
        h.state.folds.set_enabled(true);
        h.state.folds.sync(&source, (1, 1));
        h.state.folds.toggle(1);
        for _ in 0..4 {
            h.run(vec![]);
        }
        let pos = egui::pos2(80., h.row_pos(1).y);
        for _ in 0..3 {
            click(&mut h, pos);
        }
        copied(&h.run(vec![Event::Copy]), "  [\r\n");
        h.run(vec![key(Key::A, Modifiers::COMMAND)]);
        copied(&h.run(vec![Event::Copy]), &source);
        assert!(h.state.folds.collapsed(1));
        if large {
            assert!(h.state.large.laid_out_bytes < 100);
        }
    }
}

#[test]
fn typing_before_select_all_cannot_replace_the_whole_document() {
    let original = "abc\n".repeat(70_000);
    let mut h = Harness::new(&original);
    let pos = egui::pos2(90., h.row_pos(1).y);
    click(&mut h, pos);
    let at = h.state.cursor.unwrap().primary.index;
    let mut expected = original.clone();
    expected.insert(at, 'X');
    let output = h.run(vec![
        Event::Text("X".into()),
        key(Key::A, Modifiers::COMMAND),
        Event::Copy,
    ]);
    assert!(h.text == expected, "unexpected length {}", h.text.len());
    copied(&output, &expected);
    assert_eq!(h.state.selected_characters, expected.len());
    h.run(vec![Event::Text("Y".into())]);
    assert!(h.text == "Y");
    h.run(vec![key(Key::Z, Modifiers::COMMAND)]);
    assert!(h.text == expected);
}

#[test]
fn gutter_replacement_and_cut_use_document_range_with_one_undo() {
    for width in [20, 400_000] {
        for event in [Event::Paste("new".into()), Event::Cut] {
            let line = format!("{}🙂\r\n", "x".repeat(width));
            let source = format!("first\n{line}last");
            let mut h = Harness::new(&source);
            let pos = h.row_pos(1);
            click(&mut h, pos);
            let output = h.run(vec![event.clone()]);
            if matches!(event, Event::Cut) {
                copied(&output, &line);
                assert_eq!(h.text, "first\nlast");
            } else {
                assert_eq!(h.text, "first\nnewlast");
            }
            assert_eq!(h.state.selection, None);
            h.run(vec![key(Key::Z, Modifiers::COMMAND)]);
            assert_eq!(h.text, source);
        }
    }
}
