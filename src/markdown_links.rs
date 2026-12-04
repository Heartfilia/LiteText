//! Live Markdown link interaction. Source ranges are UTF-8 byte offsets, not
//! rendered character offsets. The owner applies returned replacements through
//! its ordinary pending-edit/undo path; this module never mutates the document.
use eframe::egui;
use std::ops::Range;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Link {
    /// Visible label source (excluding brackets, including inline formatting).
    pub(super) label: Range<usize>,
    /// Only the destination URL, excluding angle brackets and optional title.
    pub(super) destination: Range<usize>,
}

#[derive(Clone, Default)]
pub(super) struct State {
    popup: Option<Popup>,
}

#[derive(Clone)]
struct Popup {
    destination: Range<usize>,
    original: String,
    value: String,
    anchor: egui::Pos2,
    fresh: bool,
}

impl State {
    pub(super) fn close(&mut self) {
        self.popup = None;
    }

    pub(super) fn is_open(&self) -> bool {
        self.popup.is_some()
    }
}

/// Parse links with the same deliberately small inline grammar as the renderer.
/// Images, escaped brackets, code spans and fenced code are not clickable.
/// The returned ranges are relative to `raw`, so parsing the full document makes
/// them directly suitable for the document's pending replacement queue.
pub(super) fn parse(raw: &str) -> Vec<Link> {
    let mut links = Vec::new();
    let mut offset = 0;
    let mut fence: Option<(u8, usize)> = None;
    for line in raw.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let marker = trimmed.as_bytes().first().copied();
        let run = marker.map_or(0, |marker| {
            trimmed.bytes().take_while(|byte| *byte == marker).count()
        });
        if let Some((open, count)) = fence {
            if marker == Some(open) && run >= count && trimmed[run..].trim().is_empty() {
                fence = None;
            }
        } else if matches!(marker, Some(b'`' | b'~')) && run >= 3 {
            fence = Some((marker.unwrap(), run));
        } else {
            parse_inline(line, offset, &mut links);
        }
        offset += line.len();
    }
    links
}

fn parse_inline(raw: &str, origin: usize, links: &mut Vec<Link>) {
    let mut at = 0;
    while at < raw.len() {
        let rest = &raw[at..];
        if rest.starts_with('\\') && rest.len() > 1 {
            at += 1 + rest[1..].chars().next().unwrap().len_utf8();
            continue;
        }
        if rest.starts_with('`')
            && let Some((consumed, _, _)) = super::backtick_span(rest)
        {
            at += consumed;
            continue;
        }
        if rest.starts_with("![")
            && let Some((consumed, _)) = super::link_parts(rest, "![")
        {
            at += consumed;
            continue;
        }
        if rest.starts_with('[')
            && let Some((consumed, label)) = super::link_parts(rest, "[")
        {
            let close = 1 + label.len();
            if rest[close + 1..].starts_with('(') && consumed > close + 2 {
                let body_start = close + 2;
                let body_end = consumed - 1;
                if let Some(destination) = destination_range(&rest[body_start..body_end]) {
                    links.push(Link {
                        label: origin + at + 1..origin + at + close,
                        destination: origin + at + body_start + destination.start
                            ..origin + at + body_start + destination.end,
                    });
                }
            }
            at += consumed;
            continue;
        }
        at += rest.chars().next().unwrap().len_utf8();
    }
}

fn destination_range(body: &str) -> Option<Range<usize>> {
    let start = body.len() - body.trim_start().len();
    let text = &body[start..];
    if let Some(text) = text.strip_prefix('<') {
        let end = text.find('>')?;
        return (end > 0).then_some(start + 1..start + 1 + end);
    }
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    (end > 0).then_some(start..start + end)
}

/// Validate before *every* browser opening, including modifier-clicks. Reject
/// whitespace/control tricks and backslashes rather than letting the browser
/// reinterpret a different URL from the one displayed in the field.
pub(super) fn safe_url(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty()
        || value
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '\\')
    {
        return None;
    }
    let parsed = url::Url::parse(value).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    Some(value.to_owned())
}

/// Keep URL edits inside the existing Markdown destination delimiters. URL
/// parsers accept some characters that have structural meaning in Markdown.
fn markdown_destination(url: &str) -> String {
    url.replace('(', "%28")
        .replace(')', "%29")
        .replace('<', "%3C")
        .replace('>', "%3E")
        .replace('"', "%22")
}

/// Use per-glyph boxes instead of nearest-caret hits: clicks before/after a
/// link must remain normal editing positions, including the first/last glyph.
pub(super) fn hit_label(galley:&egui::Galley,raw:&str,position:egui::Vec2)->Option<usize>{
    let labels=parse(raw);
    let mut cursor=0;
    for row in &galley.rows {
        for glyph in &row.glyphs {
            let byte=super::char_to_byte(raw,cursor);
            cursor+=1;
            let rect=glyph.logical_rect();
            let visible=galley.job.sections.get(glyph.section_index as usize).is_some_and(|s|s.format.color!=egui::Color32::TRANSPARENT);
            if visible && rect.contains(position.to_pos2()) && labels.iter().any(|link|link.label.contains(&byte)) {return Some(byte);}
        }
        if row.ends_with_newline {cursor+=1;}
    }
    None
}

/// Called only after the caller maps a rendered click into a document byte.
/// Returns true for a link hit, including unsafe links (which must not fall
/// through into accidental editing/opening). Command/Ctrl-click bypasses the
/// popup and opens only validated HTTP(S) URLs.
pub(super) fn handle_click(
    ui: &egui::Ui,
    state: &mut State,
    document: &str,
    absolute_byte: usize,
    anchor: egui::Pos2,
) -> bool {
    let Some(link) = parse(document)
        .into_iter()
        .find(|link| link.label.contains(&absolute_byte))
    else {
        return false;
    };
    let original = document[link.destination.clone()].to_owned();
    if ui.input(|input| input.modifiers.command) {
        state.close();
        if let Some(url) = safe_url(&original) {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    } else {
        state.popup = Some(Popup {
            destination: link.destination,
            value: original.clone(),
            original,
            anchor,
            fresh: true,
        });
    }
    true
}

/// Show once per frame after the block loop, before applying `pending`.
/// Enter or clicking outside commits one replacement; Escape cancels. An
/// invalid URL keeps the editor open and cannot be opened with the front icon.
/// Source snapshots prevent stale ranges from editing another link after an
/// unrelated edit/undo. The caller should additionally `close()` on file switch.
pub(super) fn show_popup(
    ui: &mut egui::Ui,
    state: &mut State,
    document: &str,
) -> Option<(Range<usize>, String)> {
    let popup = state.popup.as_mut()?;
    if document.get(popup.destination.clone()) != Some(popup.original.as_str()) {
        state.close();
        return None;
    }
    let fresh = popup.fresh;
    let mut enter = false;
    let mut escape = false;
    let shown = egui::Area::new(ui.id().with("markdown_link_url"))
        .fade_in(false)
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::LEFT_BOTTOM)
        .fixed_pos(popup.anchor - egui::vec2(0.0, 5.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let safe = safe_url(&popup.value);
                    let open = ui
                        .add_enabled_ui(safe.is_some(), |ui| {
                            let (rect,response)=ui.allocate_exact_size(egui::vec2(28.0,28.0),egui::Sense::click());
                            let color=ui.visuals().text_color();
                            if response.hovered(){ui.painter().rect_filled(rect,5.0,ui.visuals().widgets.hovered.bg_fill);}
                            let center=rect.center();let stroke=egui::Stroke::new(1.2_f32,color);
                            ui.painter().circle_stroke(center,8.0,stroke);
                            let ellipse:Vec<_>=(0..=32).map(|i|{let a=i as f32*std::f32::consts::TAU/32.0;center+egui::vec2(a.cos()*3.5,a.sin()*8.0)}).collect();
                            ui.painter().add(egui::Shape::line(ellipse,stroke));
                            ui.painter().line_segment([center-egui::vec2(8.0,0.0),center+egui::vec2(8.0,0.0)],stroke);
                            response.on_hover_cursor(egui::CursorIcon::PointingHand)
                        }).inner
                        .on_hover_text("Open URL in browser / 在浏览器中打开");
                    if open.clicked()
                        && let Some(url) = safe
                    {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(url));
                    }
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut popup.value)
                            .id_source("destination")
                            .desired_width(300.0)
                            .hint_text("https://…"),
                    );
                    if fresh {
                        field.request_focus();
                    }
                    enter = ui.input(|input| input.key_pressed(egui::Key::Enter))
                        && (field.has_focus() || field.lost_focus());
                    escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
                });
            });
        });
    popup.fresh = false;
    if escape {
        state.close();
        return None;
    }
    let outside = !fresh
        && ui.input(|input| {
            input.pointer.any_click()
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|pos| !shown.response.rect.contains(pos))
        });
    if enter || outside {
        // Parentheses otherwise terminate this editor's simple Markdown parser.
        let replacement = safe_url(&popup.value).map(|url|markdown_destination(&url));
        let range = popup.destination.clone();
        let original=popup.original.clone();
        if replacement.is_none() && !outside { return None; }
        // An outside click always dismisses, even for an unfinished URL such
        // as the https:// template. Invalid edits are discarded, not persisted.
        state.close();
        return replacement.filter(|value|value!=&original).map(|value|(range,value));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_source_ranges_exclude_label_markup_and_preserve_title() {
        let raw = "中文 **[标 *签*](<https://example.com/a> \"title\")**";
        let links = parse(raw);
        assert_eq!(links.len(), 1);
        assert_eq!(&raw[links[0].label.clone()], "标 *签*");
        assert_eq!(&raw[links[0].destination.clone()], "https://example.com/a");
        let mut updated = raw.to_owned();
        updated.replace_range(links[0].destination.clone(), "https://new.example");
        assert_eq!(
            updated,
            "中文 **[标 *签*](<https://new.example> \"title\")**"
        );
    }

    #[test]
    fn ignores_images_escapes_code_and_fences() {
        let raw = "![image](https://image) \\[escaped](https://escaped) `[code](https://code)`\n```md\n[fenced](https://fenced)\n```\n[real](https://real)";
        let links = parse(raw);
        assert_eq!(links.len(), 1);
        assert_eq!(&raw[links[0].label.clone()], "real");
    }

    #[test]
    fn malformed_and_reference_labels_have_no_editable_destination() {
        assert!(parse("[bare] [reference][id] [empty]() [unfinished](https://x").is_empty());
    }

    #[test]
    fn unsafe_schemes_and_browser_ambiguities_cannot_open() {
        for value in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:text/html,x",
            "//example.com",
            "https://",
            "https://a\n.example",
            "https://a\\b",
            "https://a b",
        ] {
            assert_eq!(safe_url(value), None, "{value:?}");
        }
        for value in [
            "https://example.com/a?q=1#中",
            "HTTP://example.com",
            "http://localhost:8080",
        ] {
            assert!(safe_url(value).is_some(), "{value}");
        }
    }

    #[test]
    fn popup_opens_for_plain_click_and_rejects_stale_source() {
        let context = egui::Context::default();
        let mut state = State::default();
        let raw = "[label](https://example.com)";
        let _ = context.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(handle_click(ui, &mut state, raw, 2, egui::pos2(30.0, 60.0)));
                assert!(state.is_open());
                assert!(show_popup(ui, &mut state, raw).is_none());
                assert!(show_popup(ui, &mut state, "changed").is_none());
                assert!(!state.is_open());
            });
        });
    }

    #[test]
    fn enter_commits_one_replacement_without_mutating_the_document() {
        let context = egui::Context::default();
        let raw = "prefix [label](https://example.com \"title\") suffix";
        let mut state = State::default();
        let _ = context.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                assert!(handle_click(
                    ui,
                    &mut state,
                    raw,
                    10,
                    egui::pos2(30.0, 60.0)
                ));
                assert!(show_popup(ui, &mut state, raw).is_none());
            });
        });
        state.popup.as_mut().unwrap().value = "https://new.example/(path)".into();
        let input = egui::RawInput {
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
            ..Default::default()
        };
        let mut pending = None;
        let _ = context.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                pending = show_popup(ui, &mut state, raw);
                assert!(show_popup(ui, &mut state, raw).is_none());
            });
        });
        let (range, replacement) = pending.expect("one pending edit on Enter");
        assert_eq!(&raw[range.clone()], "https://example.com");
        let mut edited = raw.to_owned();
        edited.replace_range(range, &replacement);
        assert_eq!(
            edited,
            "prefix [label](https://new.example/%28path%29 \"title\") suffix"
        );
        assert!(!state.is_open());
    }

    #[test]
    fn command_click_bypasses_popup_and_never_opens_unsafe_url() {
        for (raw, allowed) in [
            ("[label](https://example.com)", true),
            ("[label](javascript:alert)", false),
            ("[label](file:///etc/passwd)", false),
        ] {
            let context = egui::Context::default();
            let mut state = State::default();
            let input = egui::RawInput {
                modifiers: egui::Modifiers {
                    command: true,
                    ..Default::default()
                },
                ..Default::default()
            };
            let output = context.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert!(handle_click(ui, &mut state, raw, 2, egui::Pos2::ZERO));
                    assert!(!state.is_open());
                });
            });
            assert_eq!(
                output
                    .platform_output
                    .commands
                    .iter()
                    .any(|command| matches!(command, egui::OutputCommand::OpenUrl(_))),
                allowed
            );
        }
    }

    #[test]
    fn outside_click_dismisses_incomplete_url_without_changing_document(){
        let ctx=egui::Context::default();let mut state=State {popup:Some(Popup {
            destination:4..12, original:"https://".into(),value:"https://".into(),anchor:egui::pos2(50.0,200.0),fresh:false,
        })};
        let _=ctx.run(egui::RawInput {screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(800.0,600.0))),events:vec![egui::Event::PointerMoved(egui::pos2(700.0,500.0)),egui::Event::PointerButton {
            pos:egui::pos2(700.0,500.0),button:egui::PointerButton::Primary,pressed:true,modifiers:Default::default(),
        }],..Default::default()},|ctx|{egui::CentralPanel::default().show(ctx,|ui| {
            assert!(show_popup(ui,&mut state,"[x](https://)").is_none());
        });});
        // any_click is release based; simulate the release as well.
        let _=ctx.run(egui::RawInput {events:vec![egui::Event::PointerButton {pos:egui::pos2(700.0,500.0),button:egui::PointerButton::Primary,pressed:false,modifiers:Default::default()}],..Default::default()},|ctx|{egui::CentralPanel::default().show(ctx,|ui|{let _=show_popup(ui,&mut state,"[x](https://)");});});
        assert!(!state.is_open());
    }

    #[test]
    fn label_hit_excludes_side_whitespace_and_includes_last_character(){
        let ctx=egui::Context::default();crate::setup_fonts(&ctx);
        let raw="[Example](https://example.com)";
        let _=ctx.run(egui::RawInput::default(),|ctx|{egui::CentralPanel::default().show(ctx,|ui|{
            let galley=ui.fonts(|f|f.layout_job(super::super::editing_job(raw,&egui::FontId::proportional(14.0),crate::DARK.text_main,&crate::DARK,500.0)));
            let chars:Vec<_>=galley.rows.iter().flat_map(|r|r.glyphs.iter()).filter(|g|galley.job.sections[g.section_index as usize].format.color!=egui::Color32::TRANSPARENT).collect();
            let first=chars.first().unwrap().logical_rect();let last=chars.last().unwrap().logical_rect();
            assert!(hit_label(&galley,raw,first.center().to_vec2()).is_some());
            assert!(hit_label(&galley,raw,last.center().to_vec2()).is_some());
            assert!(hit_label(&galley,raw,egui::vec2(first.left()-2.0,first.center().y)).is_none());
            assert!(hit_label(&galley,raw,egui::vec2(last.right()+2.0,last.center().y)).is_none());
        });});
    }

    #[test]
    fn destination_encoding_cannot_break_markdown_delimiters() {
        assert_eq!(
            markdown_destination("https://example.com/(a)<b>\""),
            "https://example.com/%28a%29%3Cb%3E%22"
        );
    }

    #[test]
    fn newline_and_repeated_labels_keep_distinct_byte_offsets() {
        let raw = "[同](https://one)\r\n[同](https://two)";
        let links = parse(raw);
        assert_eq!(links.len(), 2);
        assert_eq!(&raw[links[1].destination.clone()], "https://two");
        assert!(links[1].label.start > links[0].destination.end);
    }
}
