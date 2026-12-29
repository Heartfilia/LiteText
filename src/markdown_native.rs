//! Native layout adapter for the shared Markdown tree. Containers remain one
//! editable source island, but their children are laid out hierarchically.
use super::*;
use crate::markdown_parser::Node;
use pulldown_cmark::{Event, Tag};

pub(super) fn inline_job_for(
    block: &Block,
    raw: &str,
    font: FontId,
    color: Color32,
    pal: &Palette,
    width: f32,
    highlight: Option<Range<usize>>,
) -> egui::text::LayoutJob {
    let Some(node) = &block.node else {
        return inline_job(raw, font, color, pal, width, highlight);
    };
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = width.max(24.0);
    let events = local_events(node, block.range.start);
    let base = egui::TextFormat {
        font_id: font.clone(),
        color,
        ..Default::default()
    };
    push_inline_events(&mut job, raw, &base, pal, highlight.as_ref(), 0, &events);
    if !matches!(block.kind, Kind::Heading(_)) {
        apply_body_line_height(&mut job, &font);
    }
    job
}

fn local_events(node: &Node, start: usize) -> Vec<(Event<'static>, Range<usize>)> {
    node.events()
        .into_iter()
        .map(|(event, range)| {
            (
                event,
                range.start.saturating_sub(start)..range.end.saturating_sub(start),
            )
        })
        .collect()
}

pub(super) fn structured(block: &Block) -> bool {
    let Some(node) = &block.node else {
        return false;
    };
    if matches!(
        node.tag(),
        Some(Tag::CodeBlock(pulldown_cmark::CodeBlockKind::Indented))
    ) {
        return true;
    }
    if !matches!(block.kind, Kind::Quote | Kind::List { .. }) {
        return false;
    }
    let mut stack: Vec<_> = node.children.iter().collect();
    let mut paragraphs = 0;
    while let Some(child) = stack.pop() {
        if matches!(child.tag(), Some(Tag::Paragraph)) {
            paragraphs += 1;
            if paragraphs > 1 {
                return true;
            }
        }
        if matches!(child.event, Event::Rule) || matches!(child.tag(), Some(Tag::HtmlBlock)) {
            return true;
        }
        if matches!(
            child.tag(),
            Some(
                Tag::BlockQuote(_)
                    | Tag::List(_)
                    | Tag::Heading { .. }
                    | Tag::CodeBlock(_)
                    | Tag::Table(_)
            )
        ) {
            return true;
        }
        stack.extend(child.children.iter());
    }
    false
}

struct Row {
    job: egui::text::LayoutJob,
    indent: f32,
    quote: usize,
    gap: f32,
}

#[allow(clippy::too_many_arguments)]
fn rows(
    block: &Block,
    raw: &str,
    width: f32,
    pal: &Palette,
    body_font: FontId,
    highlight: Option<&Range<usize>>,
) -> Vec<Row> {
    let body = body_font.size;
    let mut out = Vec::new();
    let Some(root) = &block.node else {
        return out;
    };
    // The explicit stack also bounds native rendering work on deeply nested
    // input without recursive Rust calls. Indentation saturates, never widths.
    let marker = match &block.kind {
        Kind::List { ordered, marker } => Some(if *ordered {
            marker.clone()
        } else {
            "•".into()
        }),
        _ => None,
    };
    let mut stack = vec![(root.clone(), 0usize, 0usize, marker)];
    while let Some((node, depth, quote, marker)) = stack.pop() {
        let indent = (depth.min(16) as f32 * 18.0).min((width - 48.0).max(0.0));
        match node.tag() {
            Some(Tag::BlockQuote(_)) => {
                for child in node.children.iter().rev() {
                    stack.push((child.clone(), depth + 1, quote + 1, marker.clone()));
                }
                continue;
            }
            Some(Tag::List(start)) => {
                for (i, child) in node.children.iter().enumerate().rev() {
                    let marker =
                        start.map_or_else(|| "•".into(), |start| format!("{}.", start + i as u64));
                    stack.push((child.clone(), depth, quote, Some(marker)));
                }
                continue;
            }
            Some(Tag::Item) => {
                // Tight lists have inline events directly inside Item. Loose
                // lists contain Paragraph nodes; both retain the list marker.
                let mut groups: Vec<Node> = Vec::new();
                let mut inline = Vec::new();
                for child in &node.children {
                    if is_block(child) {
                        if !inline.is_empty() {
                            groups.push(Node {
                                event: Event::Start(Tag::Paragraph),
                                range: node.range.clone(),
                                children: std::mem::take(&mut inline),
                            });
                        }
                        groups.push(child.clone());
                    } else {
                        inline.push(child.clone());
                    }
                }
                if !inline.is_empty() {
                    groups.push(Node {
                        event: Event::Start(Tag::Paragraph),
                        range: node.range.clone(),
                        children: inline,
                    });
                }
                for (i, child) in groups.into_iter().enumerate().rev() {
                    stack.push((
                        child,
                        depth + 1,
                        quote,
                        if i == 0 {
                            marker.clone().or_else(|| Some("•".into()))
                        } else {
                            None
                        },
                    ));
                }
                continue;
            }
            _ => {}
        }
        let mut font = body_font.clone();
        let mut color = pal.text_main;
        let mut gap = 4.0;
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = (width - indent).max(24.0);
        if let Some(Tag::Heading { level, .. }) = node.tag() {
            font = heading_font(*level as u8, &body_font);
            gap = body * 0.4;
        }
        if matches!(node.tag(), Some(Tag::CodeBlock(_) | Tag::HtmlBlock)) {
            font = FontId::monospace(body - 1.0);
            color = pal.text_faint;
        }
        let base = egui::TextFormat {
            font_id: font.clone(),
            color,
            ..Default::default()
        };
        if let Some(marker) = marker {
            job.append(
                &format!("{marker} "),
                0.0,
                egui::TextFormat {
                    color: pal.accent,
                    ..base.clone()
                },
            );
        }
        if matches!(node.tag(), Some(Tag::Table(_))) {
            // Nested tables retain their source grid until the interactive
            // table editor can address cells inside container source islands.
            let range = node.range.start.saturating_sub(block.range.start)
                ..node
                    .range
                    .end
                    .saturating_sub(block.range.start)
                    .min(raw.len());
            job.append(raw.get(range).unwrap_or(""), 0.0, base.clone());
        } else if matches!(node.event, Event::Rule) {
            job.append("────────", 0.0, base.clone());
        } else {
            let events = local_events(&node, block.range.start);
            push_inline_events(&mut job, raw, &base, pal, highlight, 0, &events);
        }
        apply_body_line_height(&mut job, &font);
        out.push(Row {
            job,
            indent,
            quote,
            gap,
        });
    }
    out
}

fn is_block(node: &Node) -> bool {
    matches!(
        node.tag(),
        Some(
            Tag::Paragraph
                | Tag::Heading { .. }
                | Tag::BlockQuote(_)
                | Tag::CodeBlock(_)
                | Tag::List(_)
                | Tag::Table(_)
                | Tag::HtmlBlock
        )
    ) || matches!(node.event, Event::Rule)
}

pub(super) fn measure(
    ui: &egui::Ui,
    block: &Block,
    raw: &str,
    width: f32,
    pal: &Palette,
    body: f32,
) -> f32 {
    rows(block, raw, width, pal, prose(ui, body), None)
        .into_iter()
        .map(|row| galley_height(ui, row.job) + row.gap)
        .sum::<f32>()
        + 12.0
}

pub(super) fn paint(
    ui: &mut egui::Ui,
    block: &Block,
    raw: &str,
    width: f32,
    pal: &Palette,
    body: f32,
    highlight: Option<&Range<usize>>,
) {
    ui.add_space(6.0);
    for (index, row) in rows(block, raw, width, pal, prose(ui, body), highlight)
        .into_iter()
        .enumerate()
    {
        let galley = ui.fonts(|fonts| fonts.layout_job(row.job));
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(width, galley.size().y + row.gap),
            egui::Sense::hover(),
        );
        for i in 0..row.quote.min(16) {
            let x = rect.left() + (i as f32 * 18.0).min(row.indent) + 2.0;
            ui.painter().line_segment(
                [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                Stroke::new(2.0_f32, pal.accent),
            );
        }
        super::paint_selectable_galley(
            ui,
            ui.make_persistent_id(("native_text", block.range.start, index)),
            rect,
            rect.min + egui::vec2(row.indent, 0.0),
            galley,
            pal.text_main,
        );
    }
    ui.add_space(6.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit_frame(
        ctx: &egui::Context,
        app: &mut crate::LiteTextApp,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 720.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    crate::draft_editor(
                        ui,
                        app.active_mut().unwrap(),
                        &crate::DARK,
                        false,
                        Lang::En,
                    );
                });
            },
        )
    }

    fn click_source_island(ctx: &egui::Context, app: &mut crate::LiteTextApp, start: usize) {
        for _ in 0..3 {
            edit_frame(ctx, app, vec![]);
        }
        let id = app.active_id.unwrap();
        let rect = ctx
            .data(|data| data.get_temp::<egui::Rect>(egui::Id::new(("markdown_block", id, start))))
            .expect("source island should have a clickable native layout");
        for pressed in [true, false] {
            edit_frame(
                ctx,
                app,
                vec![
                    egui::Event::PointerMoved(rect.center()),
                    egui::Event::PointerButton {
                        pos: rect.center(),
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        for _ in 0..2 {
            edit_frame(ctx, app, vec![]);
        }
    }

    fn source_edit_app(source: &str) -> crate::LiteTextApp {
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        let file = app.active_mut().unwrap();
        file.path = std::path::PathBuf::from("native-test.md");
        file.name = "native-test.md".into();
        file.draft_text = Some(source.into());
        file.sync_draft();
        file.markdown_mode = Mode::Live;
        crate::workspace_theme::configure(
            file,
            &crate::workspace_theme::WorkspaceTheme::default(),
            true,
        );
        app
    }

    fn insert_at_source_cursor(
        ctx: &egui::Context,
        app: &mut crate::LiteTextApp,
        start: usize,
        byte: usize,
        text: &str,
    ) {
        let edit = app.active().unwrap().markdown.editing.as_ref().unwrap();
        let cursor = edit.text[..byte].chars().count();
        let id = egui::Id::new(("markdown_edit", app.active_id.unwrap(), start));
        let mut state = egui::TextEdit::load_state(ctx, id).expect("native TextEdit state");
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(cursor),
            )));
        state.store(ctx, id);
        ctx.memory_mut(|memory| memory.request_focus(id));
        edit_frame(ctx, app, vec![egui::Event::Text(text.into())]);
        edit_frame(ctx, app, vec![]);
    }

    #[test]
    fn native_indented_code_click_and_typing_preserve_first_line_and_source_indent() {
        for source in [
            "    alpha\n    二行🙂\n\nfollowing **unchanged**\n",
            "\talpha\n\t二行🙂\n\nfollowing **unchanged**\n",
        ] {
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let mut app = source_edit_app(source);
            let block = super::super::parse(source)
                .into_iter()
                .find(|block| matches!(block.kind, Kind::Code(_)))
                .unwrap();
            assert!(structured(&block));
            click_source_island(&ctx, &mut app, block.range.start);
            let edit = app.active().unwrap().markdown.editing.as_ref().unwrap();
            assert!(
                !edit.code,
                "indented code must not use a hidden fence envelope"
            );
            assert_eq!(edit.text, source[block.range.clone()]);
            let job = ctx
                .data(|data| {
                    data.get_temp::<String>(egui::Id::new((
                        "markdown_edit_job_text",
                        app.active_id.unwrap(),
                    )))
                })
                .expect("indented code editing layouter");
            assert_eq!(
                job, edit.text,
                "first line and indentation must remain editable"
            );
            let at = edit.text.find("alpha").unwrap() + "alpha".len();
            insert_at_source_cursor(&ctx, &mut app, block.range.start, at, "追加");
            let mut expected = source.to_owned();
            expected.insert_str(block.range.start + at, "追加");
            assert_eq!(
                app.active().unwrap().draft_text.as_deref(),
                Some(expected.as_str())
            );
        }
    }

    #[test]
    fn native_nested_quote_and_list_typing_changes_only_the_clicked_source_island() {
        for source in [
            "> outer\n>\n> > inner🙂\n> >\n> > - child\n\nfollowing **unchanged**\n",
            "- outer\n  - inner🙂\n    - child\n\nfollowing **unchanged**\n",
        ] {
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let mut app = source_edit_app(source);
            let block = super::super::parse(source)
                .into_iter()
                .find(structured)
                .unwrap();
            click_source_island(&ctx, &mut app, block.range.start);
            let edit = app.active().unwrap().markdown.editing.as_ref().unwrap();
            assert_eq!(edit.range, block.range);
            assert_eq!(edit.text, source[block.range.clone()]);
            let edit_id =
                egui::Id::new(("markdown_edit", app.active_id.unwrap(), block.range.start));
            let cursor = egui::TextEdit::load_state(&ctx, edit_id)
                .expect("structured island TextEdit state")
                .cursor
                .char_range()
                .expect("structured island source cursor");
            assert_eq!(
                cursor.primary.index, 0,
                "nested preview geometry must not be mapped using a flat source galley"
            );
            assert_eq!(
                cursor.secondary.index, 0,
                "structured island editing should start without a guessed selection"
            );
            assert!(!edit.text.contains("following"));
            let at = edit.text.find("inner🙂").unwrap() + "inner🙂".len();
            insert_at_source_cursor(&ctx, &mut app, block.range.start, at, "新增");
            let mut expected = source.to_owned();
            expected.insert_str(block.range.start + at, "新增");
            assert_eq!(
                app.active().unwrap().draft_text.as_deref(),
                Some(expected.as_str())
            );
            assert!(
                app.active()
                    .unwrap()
                    .draft_text
                    .as_ref()
                    .unwrap()
                    .ends_with("\n\nfollowing **unchanged**\n")
            );
        }
    }

    #[test]
    fn native_setext_heading_editing_job_retains_the_complete_raw_source() {
        for source in [
            "标题🙂\n======\n\nfollowing **unchanged**\n",
            "First **bold**\nsecond line\n-----------\n\nfollowing **unchanged**\n",
        ] {
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let mut app = source_edit_app(source);
            let block = super::super::parse(source)
                .into_iter()
                .find(|block| matches!(block.kind, Kind::Heading(_)))
                .unwrap();
            let raw = &source[block.range.clone()];
            let job = editing_job(
                raw,
                &FontId::proportional(16.0),
                crate::DARK.text_main,
                &crate::DARK,
                640.0,
            );
            assert_eq!(job.text, raw);
            click_source_island(&ctx, &mut app, block.range.start);
            let edit = app.active().unwrap().markdown.editing.as_ref().unwrap();
            assert_eq!(edit.text, raw);
            let rendered_job = ctx
                .data(|data| {
                    data.get_temp::<String>(egui::Id::new((
                        "markdown_edit_job_text",
                        app.active_id.unwrap(),
                    )))
                })
                .expect("Setext heading editing layouter");
            assert_eq!(rendered_job, raw);
            let at = edit.text.find('\n').unwrap();
            insert_at_source_cursor(&ctx, &mut app, block.range.start, at, "新增");
            let mut expected = source.to_owned();
            expected.insert_str(block.range.start + at, "新增");
            assert_eq!(
                app.active().unwrap().draft_text.as_deref(),
                Some(expected.as_str())
            );
        }
    }

    fn rendered_rows(source: &str) -> Vec<Row> {
        let blocks = super::super::parse(source);
        let block = blocks
            .iter()
            .find(|block| structured(block))
            .expect("a structured source island");
        rows(
            block,
            &source[block.range.clone()],
            640.0,
            &crate::DARK,
            FontId::proportional(16.0),
            None,
        )
    }

    #[test]
    fn nested_quotes_and_lists_keep_separate_rows_and_hierarchy() {
        let source = "> outer\n>\n> > inner\n> >\n> > - first\n> >   - second\n> >\n> > tail\n";
        let rendered = rendered_rows(source);
        let texts: Vec<_> = rendered.iter().map(|row| row.job.text.trim()).collect();
        assert_eq!(texts, ["outer", "inner", "• first", "• second", "tail"]);
        assert_eq!(
            rendered.iter().map(|row| row.quote).collect::<Vec<_>>(),
            [1, 2, 2, 2, 2]
        );
        assert!(rendered[0].indent < rendered[1].indent);
        assert!(rendered[1].indent < rendered[2].indent);
        assert!(rendered[2].indent < rendered[3].indent);
        assert_eq!(rendered[1].indent, rendered[4].indent);
        assert!(rendered.iter().all(|row| row.job.wrap.max_width >= 24.0));
    }

    #[test]
    fn top_level_ordered_item_keeps_its_marker_with_nested_children() {
        let rendered = rendered_rows("3. parent\n   - child\n     - grandchild\n");
        assert_eq!(
            rendered
                .iter()
                .map(|row| row.job.text.trim())
                .collect::<Vec<_>>(),
            ["3. parent", "• child", "• grandchild"]
        );
        assert!(rendered[0].indent < rendered[1].indent);
        assert!(rendered[1].indent < rendered[2].indent);
    }

    #[test]
    fn nested_table_fallback_retains_literal_grid_and_row_boundaries() {
        let source = "> before\n>\n> | A | B |\n> | --- | --- |\n> | x | y |\n>\n> after\n";
        let rendered = rendered_rows(source);
        assert_eq!(rendered.len(), 3);
        assert_eq!(rendered[0].job.text, "before");
        assert_eq!(rendered[2].job.text, "after");
        let grid = &rendered[1].job.text;
        for line in ["| A | B |", "| --- | --- |", "| x | y |"] {
            assert!(grid.contains(line), "missing {line:?} in {grid:?}");
        }
        assert!(grid.lines().count() >= 3, "table rows collapsed: {grid:?}");
        assert_eq!(rendered[1].quote, 1);
    }

    #[test]
    fn heading_simple_list_and_quote_keep_document_reference_context() {
        let source =
            "[id]: https://example.com/docs\n\n# [heading][id]\n\n- [item][id]\n\n> [quoted][id]\n";
        let blocks = super::super::parse(source);
        for (kind, expected) in [
            ("heading", "heading"),
            ("list", "item"),
            ("quote", "quoted"),
        ] {
            let block = blocks
                .iter()
                .find(|block| match kind {
                    "heading" => matches!(block.kind, Kind::Heading(_)),
                    "list" => matches!(block.kind, Kind::List { .. }),
                    _ => matches!(block.kind, Kind::Quote),
                })
                .expect("reference-containing block");
            assert!(!structured(block));
            let node = block.node.as_ref().expect("document-context node");
            assert!(node.events().iter().any(|(event, _)| matches!(event, Event::Start(Tag::Link { dest_url, .. }) if dest_url.as_ref() == "https://example.com/docs")));
            let job = inline_job_for(
                block,
                &source[block.range.clone()],
                FontId::proportional(16.0),
                crate::DARK.text_main,
                &crate::DARK,
                640.0,
                None,
            );
            assert_eq!(
                job.text, expected,
                "{kind} lost the document's reference definition"
            );
            assert!(
                job.sections
                    .iter()
                    .any(|section| section.format.underline.width > 0.0
                        && section.format.color == crate::DARK.accent),
                "{kind} reference is not link-styled"
            );
        }
    }

    #[test]
    fn indented_code_text_keeps_first_line_and_unicode() {
        for source in ["    alpha\n", "    alpha\n    二行\n", "\talpha\n\t二行\n"] {
            let rendered = rendered_rows(source);
            assert_eq!(rendered.len(), 1);
            let expected = if source.contains("二行") {
                "alpha\n二行\n"
            } else {
                "alpha\n"
            };
            assert_eq!(rendered[0].job.text, expected, "source: {source:?}");
            assert!(
                rendered[0]
                    .job
                    .sections
                    .iter()
                    .all(|section| section.format.font_id.family == egui::FontFamily::Monospace)
            );
        }
    }

    fn island_errors(source: &str) -> Vec<String> {
        let blocks = super::super::parse(source);
        let lines = line_ranges(source);
        let mut owners = vec![0usize; lines.len()];
        let mut bytes = vec![0usize; source.len()];
        let mut errors = Vec::new();
        let mut previous_end = 0;
        for block in &blocks {
            let range = &block.range;
            if range.start > range.end
                || range.end > source.len()
                || !source.is_char_boundary(range.start)
                || !source.is_char_boundary(range.end)
            {
                errors.push(format!("invalid UTF-8 source range {range:?}"));
                continue;
            }
            if range.start < previous_end {
                errors.push(format!(
                    "overlapping island {range:?}, previous end {previous_end}"
                ));
            }
            previous_end = range.end;
            if block.line_count == 0 || block.line_start + block.line_count > lines.len() {
                errors.push(format!(
                    "invalid line span {}+{}",
                    block.line_start, block.line_count
                ));
                continue;
            }
            let end_line = block.line_start + block.line_count;
            if range.start != lines[block.line_start].0 || range.end != lines[end_line - 1].1 {
                errors.push(format!(
                    "island does not align with claimed lines: {block:?}"
                ));
            }
            for count in &mut owners[block.line_start..end_line] {
                *count += 1;
            }
            for count in &mut bytes[range.clone()] {
                *count += 1;
            }
        }
        for (line, count) in owners.iter().enumerate() {
            if *count != 1 {
                errors.push(format!("line {line} has {count} owners"));
            }
        }
        for (byte, count) in bytes.iter().enumerate() {
            if !matches!(source.as_bytes()[byte], b'\n' | b'\r') && *count != 1 {
                errors.push(format!("source byte {byte} has {count} owners"));
            }
        }
        errors
    }

    #[test]
    fn all_652_commonmark_examples_have_complete_nonoverlapping_native_source_islands() {
        let examples: Vec<serde_json::Value> =
            serde_json::from_str(include_str!("../tests/fixtures/commonmark-0.31.2.json"))
                .expect("official CommonMark fixture");
        assert_eq!(examples.len(), 652);
        let mut failures = Vec::new();
        for example in examples {
            let source = example["markdown"].as_str().expect("Markdown source");
            for variant in [source.to_owned(), source.replace('\n', "\r\n")] {
                let errors = island_errors(&variant);
                if !errors.is_empty() {
                    failures.push(format!(
                        "example {} source {variant:?}: {}",
                        example["example"],
                        errors.join("; ")
                    ));
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{} native source-island failures:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    #[test]
    fn reference_definitions_before_between_after_nodes_remain_editable_islands() {
        let source = "[first]: https://one\n\n# 中题\n\n[middle]: https://two\n\n- item\n\n[last]: https://three\n";
        assert!(island_errors(source).is_empty());
        let blocks = super::super::parse(source);
        for definition in [
            "[first]: https://one",
            "[middle]: https://two",
            "[last]: https://three",
        ] {
            assert!(
                blocks
                    .iter()
                    .any(|block| &source[block.range.clone()] == definition),
                "definition lacks an editable source island: {definition}"
            );
        }
    }
}
