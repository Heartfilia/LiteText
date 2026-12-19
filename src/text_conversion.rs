//! Selection-or-document UTF-8 conversions: active workspace only, one undo entry.
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::Digest;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Md5,
    Base64Encode,
    Base64Decode,
    UrlEncode,
    UrlDecode,
    UrlParse,
    CjkLatinSpacing,
    PunctuationFullwidth,
    PunctuationNarrow,
}
pub(crate) const ACTIONS: [Action; 9] = [
    Action::Md5,
    Action::Base64Encode,
    Action::Base64Decode,
    Action::UrlEncode,
    Action::UrlDecode,
    Action::UrlParse,
    Action::CjkLatinSpacing,
    Action::PunctuationFullwidth,
    Action::PunctuationNarrow,
];

impl Action {
    pub(crate) fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Md5, true) => "文本转MD5",
            (Self::Base64Encode, true) => "文本转Base64",
            (Self::Base64Decode, true) => "Base64转文本",
            (Self::Md5, false) => "Text to MD5",
            (Self::Base64Encode, false) => "Text to Base64",
            (Self::Base64Decode, false) => "Base64 to text",
            (Self::UrlEncode, _) => "urlencode",
            (Self::UrlDecode, _) => "urldecode",
            (Self::UrlParse, true) => "url解析",
            (Self::UrlParse, false) => "Parse URL",
            (Self::CjkLatinSpacing, true) => "中英文加空格",
            (Self::CjkLatinSpacing, false) => "Space CJK and Latin",
            (Self::PunctuationFullwidth, true) => "标点转全角",
            (Self::PunctuationFullwidth, false) => "Full-width punctuation",
            (Self::PunctuationNarrow, true) => "标点转半角",
            (Self::PunctuationNarrow, false) => "Half-width punctuation",
        }
    }
}

pub(crate) fn convert(text: &str, action: Action) -> Result<String, String> {
    match action {
        Action::UrlParse => crate::web_tools::parse_url(text),
        Action::Md5 => Ok(format!("{:x}", md5::Md5::digest(text.as_bytes()))),
        Action::Base64Encode => Ok(STANDARD.encode(text.as_bytes())),
        Action::Base64Decode => {
            let compact: Vec<_> = text.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
            let bytes = STANDARD
                .decode(compact)
                .map_err(|e| format!("Invalid Base64: {e}"))?;
            String::from_utf8(bytes).map_err(|e| format!("Decoded data is not UTF-8 text: {e}"))
        }
        Action::UrlEncode => {
            // RFC 3986 component encoding, like encodeURIComponent: spaces are
            // %20, literal '+' is %2B. No form-style '+' / space ambiguity.
            let mut result = String::new();
            use std::fmt::Write;
            for b in text.bytes() {
                if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
                    result.push(b as char);
                } else {
                    write!(&mut result, "%{b:02X}").expect("writing to String");
                }
            }
            Ok(result)
        }
        Action::UrlDecode => {
            let mut result = Vec::with_capacity(text.len());
            let mut input = text.bytes();
            while let Some(b) = input.next() {
                if b == b'%' {
                    let hex = |b: u8| (b as char).to_digit(16).map(|n| n as u8);
                    let a = input
                        .next()
                        .and_then(hex)
                        .ok_or("Invalid URL percent escape")?;
                    let b = input
                        .next()
                        .and_then(hex)
                        .ok_or("Invalid URL percent escape")?;
                    result.push(a * 16 + b);
                } else {
                    result.push(b);
                }
            }
            String::from_utf8(result).map_err(|e| format!("Decoded data is not UTF-8 text: {e}"))
        }
        Action::CjkLatinSpacing => Ok(cjk_latin_spacing(text)),
        Action::PunctuationFullwidth => Ok(punctuation_fullwidth(text)),
        Action::PunctuationNarrow => Ok(punctuation_narrow(text)),
    }
}

/// CJK script letters (Han, kana, Hangul) whose boundary with an ASCII
/// alphanumeric run gets a spacing space. Punctuation and symbols are excluded.
pub(crate) fn is_cjk(c: char) -> bool {
    matches!(c,
        '\u{1100}'..='\u{11FF}'   // Hangul Jamo
        | '\u{3040}'..='\u{309F}' // Hiragana
        | '\u{30A0}'..='\u{30FF}' // Katakana
        | '\u{3130}'..='\u{318F}' // Hangul compatibility Jamo
        | '\u{31F0}'..='\u{31FF}' // Katakana phonetic extensions
        | '\u{3400}'..='\u{4DBF}' // CJK unified ideographs extension A
        | '\u{4E00}'..='\u{9FFF}' // CJK unified ideographs
        | '\u{A960}'..='\u{A97F}' // Hangul Jamo extended-A
        | '\u{AC00}'..='\u{D7AF}' // Hangul syllables
        | '\u{F900}'..='\u{FAFF}' // CJK compatibility ideographs
        | '\u{FF66}'..='\u{FF9D}' // Halfwidth katakana
        | '\u{20000}'..='\u{2FA1F}' // CJK extensions B-F and compatibility supplement
    )
}

/// Inserts exactly one space at every CJK/alphanumeric boundary. Existing
/// whitespace is left alone, so the transformation is idempotent and never
/// touches newlines; CJK-punctuation and ASCII-punctuation boundaries are out
/// of scope and unchanged.
fn cjk_latin_spacing(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous: Option<char> = None;
    for c in text.chars() {
        if let Some(prev) = previous
            && ((is_cjk(prev) && c.is_ascii_alphanumeric())
                || (prev.is_ascii_alphanumeric() && is_cjk(c)))
        {
            out.push(' ');
        }
        out.push(c);
        previous = Some(c);
    }
    out
}

fn fullwidth_punctuation(c: char) -> Option<char> {
    Some(match c {
        ',' => '，',
        '.' => '。',
        ';' => '；',
        ':' => '：',
        '!' => '！',
        '?' => '？',
        '(' => '（',
        ')' => '）',
        _ => return None,
    })
}

/// Widens only punctuation that directly touches a CJK character. ASCII runs
/// such as code or URLs never touch CJK at the punctuation itself, so they are
/// preserved. Quotes are deliberately not handled.
fn punctuation_fullwidth(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    for (index, &c) in chars.iter().enumerate() {
        let adjacent_cjk = index
            .checked_sub(1)
            .and_then(|before| chars.get(before))
            .is_some_and(|&before| is_cjk(before))
            || chars.get(index + 1).is_some_and(|&after| is_cjk(after));
        match fullwidth_punctuation(c) {
            Some(wide) if adjacent_cjk => out.push(wide),
            _ => out.push(c),
        }
    }
    out
}

fn narrow_punctuation(c: char) -> Option<char> {
    Some(match c {
        '，' => ',',
        '。' => '.',
        '；' => ';',
        '：' => ':',
        '！' => '!',
        '？' => '?',
        '（' => '(',
        '）' => ')',
        _ => return None,
    })
}

fn punctuation_narrow(text: &str) -> String {
    text.chars()
        .map(|c| narrow_punctuation(c).unwrap_or(c))
        .collect()
}

impl crate::LiteTextApp {
    pub(crate) fn convert_active_text(&mut self, ctx: &eframe::egui::Context, action: Action) {
        if self.shortcuts_blocked() {
            return;
        }
        let Some(file) = self.active_mut() else {
            return;
        };
        if file.is_binary || file.view != crate::ViewMode::Text {
            return;
        }
        let Some(text) = file.draft_text.as_deref() else {
            return;
        };
        let range = match crate::web_tools::tool_input_range(file, text) {
            Ok(range) => range,
            Err(error) => {
                self.plugin_error = Some(error);
                return;
            }
        };
        let whole_document = range == (0..text.len());
        let input = &text[range.clone()];
        match convert(input, action) {
            Ok(result) if result != input => {
                crate::text_processing::replace_in_place(file, ctx, range, result);
                if action == Action::UrlParse && whole_document {
                    file.language_override = Some("JSON".into());
                    file.editor_state.folds.enabled = true;
                    file.editor_state.folds.invalidate();
                }
                ctx.request_repaint();
            }
            Ok(_) => {}
            Err(error) => {
                self.plugin_error = Some(format!(
                    "{}: {error}",
                    action.label(self.lang == crate::Lang::ZhCn)
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions_are_active_only_undoable_and_never_write_the_original() {
        for large in [false, true] {
            for action in ACTIONS {
                let ctx = eframe::egui::Context::default();
                let temp = tempfile::tempdir().unwrap();
                let path = temp.path().join("original.txt");
                let source = "中文abc,中， 🙂 + /?=中\r\n".repeat(if large { 20000 } else { 1 });
                let original = match action {
                    Action::Base64Decode => convert(&source, Action::Base64Encode).unwrap(),
                    Action::UrlDecode => convert(&source, Action::UrlEncode).unwrap(),
                    Action::UrlParse => "https://example.com/a?q=中文&q=two#part".into(),
                    _ => source,
                };
                std::fs::write(&path, &original).unwrap();
                let mut app = crate::LiteTextApp::default();
                app.new_document();
                let other = app.active_id;
                app.active_mut().unwrap().draft_text = Some("keep other workspace".into());
                app.open_paths(vec![path.clone()]);
                let draw = |app: &mut crate::LiteTextApp, events| {
                    let _ = ctx.run(
                        eframe::egui::RawInput {
                            screen_rect: Some(eframe::egui::Rect::from_min_size(
                                eframe::egui::Pos2::ZERO,
                                eframe::egui::vec2(800.0, 600.0),
                            )),
                            events,
                            ..Default::default()
                        },
                        |ctx| {
                            eframe::egui::CentralPanel::default().show(ctx, |ui| {
                                crate::draft_editor(
                                    ui,
                                    app.active_mut().unwrap(),
                                    &crate::DARK,
                                    true,
                                    crate::Lang::En,
                                );
                            });
                        },
                    );
                };
                draw(&mut app, vec![]);
                draw(&mut app, vec![]);
                app.convert_active_text(&ctx, action);
                assert_eq!(
                    app.active().unwrap().draft_text.as_deref(),
                    Some(convert(&original, action).unwrap().as_str())
                );
                draw(&mut app, vec![]);
                draw(
                    &mut app,
                    vec![eframe::egui::Event::Key {
                        key: eframe::egui::Key::Z,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: eframe::egui::Modifiers::COMMAND,
                    }],
                );
                assert_eq!(
                    app.active().unwrap().draft_text.as_deref(),
                    Some(original.as_str())
                );
                assert_eq!(std::fs::read_to_string(path).unwrap(), original);
                assert_eq!(
                    app.files
                        .iter()
                        .find(|f| Some(f.id) == other)
                        .unwrap()
                        .draft_text
                        .as_deref(),
                    Some("keep other workspace")
                );
            }
        }
    }

    #[test]
    fn decoding_errors_and_hex_leave_current_text_unchanged() {
        let ctx = eframe::egui::Context::default();
        let mut app = crate::LiteTextApp::default();
        app.new_document();
        app.active_mut().unwrap().draft_text = Some("%GG".into());
        app.convert_active_text(&ctx, Action::UrlDecode);
        assert!(app.plugin_error.is_some());
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("%GG"));
        app.plugin_error = None;
        app.active_mut().unwrap().view = crate::ViewMode::Hex;
        app.convert_active_text(&ctx, Action::Md5);
        assert_eq!(app.active().unwrap().draft_text.as_deref(), Some("%GG"));
    }

    #[test]
    fn plugin_conversion_is_below_curl_and_click_applies_to_active_text() {
        use eframe::egui;
        for lang in [crate::Lang::ZhCn, crate::Lang::En] {
            let ctx = egui::Context::default();
            crate::setup_fonts(&ctx);
            let mut app = crate::LiteTextApp {
                vertical_tabs: false,
                lang,
                show_menu: true,
                ..Default::default()
            };
            app.new_document();
            app.active_mut().unwrap().draft_text = Some("abc".into());
            let anchor =
                egui::Rect::from_min_size(egui::pos2(1000.0, 20.0), egui::vec2(28.0, 24.0));
            let draw = |app: &mut crate::LiteTextApp, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(1080.0, 720.0),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| app.app_menu(ctx, anchor, &crate::DARK),
                )
            };
            let find = |output: &egui::FullOutput, label: &str| {
                output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                        }
                        _ => None,
                    })
                    .unwrap()
            };
            draw(&mut app, vec![]);
            let output = draw(&mut app, vec![]);
            let plugins = find(&output, &format!("‹  {}", crate::tr(lang).plugins));
            for _ in 0..3 {
                draw(&mut app, vec![egui::Event::PointerMoved(plugins.center())]);
            }
            assert!(app.menu_plugins_open);
            let output = draw(&mut app, vec![]);
            let entry = find(
                &output,
                if lang == crate::Lang::ZhCn {
                    "‹  文本转换"
                } else {
                    "‹  Text conversion"
                },
            );
            let whitespace = find(
                &output,
                if lang == crate::Lang::ZhCn {
                    "‹  空白符处理"
                } else {
                    "‹  Whitespace"
                },
            );
            let curl = find(
                &output,
                if lang == crate::Lang::ZhCn {
                    "curl解析  ›"
                } else {
                    "Parse cURL  ›"
                },
            );
            assert!(entry.top() > curl.bottom());
            assert!(whitespace.top() > entry.bottom());
            for _ in 0..3 {
                draw(&mut app, vec![egui::Event::PointerMoved(entry.center())]);
            }
            assert!(app.menu_plugins_open && app.menu_conversion_open && !app.menu_whitespace_open);
            let output = draw(&mut app, vec![]);
            let plugin = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("app_plugins_submenu_rect")))
                .unwrap();
            let child = ctx
                .data(|d| d.get_temp::<egui::Rect>(egui::Id::new("app_conversion_submenu_rect")))
                .unwrap();
            assert!(child.right() <= plugin.left(), "{child:?} / {plugin:?}");
            for action in ACTIONS {
                find(&output, action.label(lang == crate::Lang::ZhCn));
            }
            let md5 = find(&output, Action::Md5.label(lang == crate::Lang::ZhCn));
            for pressed in [true, false] {
                draw(
                    &mut app,
                    vec![
                        egui::Event::PointerMoved(md5.center()),
                        egui::Event::PointerButton {
                            pos: md5.center(),
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: Default::default(),
                        },
                    ],
                );
            }
            assert!(!app.show_menu);
            assert_eq!(
                app.active().unwrap().draft_text.as_deref(),
                Some("900150983cd24fb0d6963f7d28e17f72")
            );
        }
    }
    #[test]
    fn cjk_latin_spacing_is_idempotent_and_preserves_layout() {
        for (input, expected) in [
            ("中文abc", "中文 abc"),
            ("abc中文", "abc 中文"),
            ("中文abc中文", "中文 abc 中文"),
            ("中1文2", "中 1 文 2"),
            ("日本語abc", "日本語 abc"),
            ("한글abc", "한글 abc"),
            ("中文 abc", "中文 abc"),
            ("中文  abc", "中文  abc"),
            ("中文\tabc", "中文\tabc"),
            ("中文\r\nabc", "中文\r\nabc"),
            ("中文\nabc", "中文\nabc"),
            ("中文🙂abc", "中文🙂abc"),
            ("🙂中文", "🙂中文"),
            ("abc🙂中文", "abc🙂中文"),
            // CJK punctuation and ASCII punctuation boundaries are out of scope.
            ("中文,abc", "中文,abc"),
            ("中文。abc", "中文。abc"),
            ("", ""),
        ] {
            assert_eq!(
                convert(input, Action::CjkLatinSpacing).unwrap(),
                expected,
                "input {input:?}"
            );
            assert_eq!(
                convert(expected, Action::CjkLatinSpacing).unwrap(),
                expected,
                "not idempotent for {input:?}"
            );
        }
    }

    #[test]
    fn fullwidth_punctuation_only_touches_cjk_adjacent_punctuation() {
        for (input, expected) in [
            ("你好,世界", "你好，世界"),
            ("你好.世界", "你好。世界"),
            ("你好;世界:你好!你好?", "你好；世界：你好！你好？"),
            ("中文(括号)", "中文（括号）"),
            ("(中文)", "（中文）"),
            (",中文", "，中文"),
            ("中文,", "中文，"),
            ("中文,\n", "中文，\n"),
            ("中文\n,", "中文\n,"),
            // URLs and code must keep their ASCII punctuation.
            (
                "访问https://example.com/a?b=1,c(2)",
                "访问https://example.com/a?b=1,c(2)",
            ),
            ("let x = (1, 2);", "let x = (1, 2);"),
            ("\"中文\"", "\"中文\""),
            ("中文🙂,abc", "中文🙂,abc"),
            ("", ""),
        ] {
            assert_eq!(
                convert(input, Action::PunctuationFullwidth).unwrap(),
                expected,
                "input {input:?}"
            );
            assert_eq!(
                convert(expected, Action::PunctuationFullwidth).unwrap(),
                expected,
                "not idempotent for {input:?}"
            );
        }
    }

    #[test]
    fn narrow_punctuation_converts_the_fullwidth_subset_everywhere() {
        for (input, expected) in [
            (
                "你好，世界。测试；完成：是的！对吗？（好）",
                "你好,世界.测试;完成:是的!对吗?(好)",
            ),
            ("，。；：！？（）", ",.;:!?()"),
            ("中文, mixed 中文。\r\n", "中文, mixed 中文.\r\n"),
            ("🙂，中文", "🙂,中文"),
            ("\"中文\"", "\"中文\""),
            ("", ""),
        ] {
            assert_eq!(
                convert(input, Action::PunctuationNarrow).unwrap(),
                expected,
                "input {input:?}"
            );
            assert_eq!(
                convert(expected, Action::PunctuationNarrow).unwrap(),
                expected,
                "not idempotent for {input:?}"
            );
        }
    }

    #[test]
    fn new_action_labels_are_bilingual() {
        for (action, zh, en) in [
            (
                Action::CjkLatinSpacing,
                "中英文加空格",
                "Space CJK and Latin",
            ),
            (
                Action::PunctuationFullwidth,
                "标点转全角",
                "Full-width punctuation",
            ),
            (
                Action::PunctuationNarrow,
                "标点转半角",
                "Half-width punctuation",
            ),
        ] {
            assert_eq!(action.label(true), zh);
            assert_eq!(action.label(false), en);
        }
        assert_eq!(ACTIONS.len(), 9);
    }

    #[test]
    fn vectors_unicode_roundtrips_and_invalid_input() {
        assert_eq!(
            convert("", Action::Md5).unwrap(),
            "d41d8cd98f00b204e9800998ecf8427e"
        );
        assert_eq!(
            convert("abc", Action::Md5).unwrap(),
            "900150983cd24fb0d6963f7d28e17f72"
        );
        assert_eq!(convert("abc", Action::Base64Encode).unwrap(), "YWJj");
        let original = "中文🙂 + /?=%\r\n";
        for (encode, decode) in [
            (Action::Base64Encode, Action::Base64Decode),
            (Action::UrlEncode, Action::UrlDecode),
        ] {
            assert_eq!(
                convert(&convert(original, encode).unwrap(), decode).unwrap(),
                original
            );
        }
        assert_eq!(convert("a+b%20c", Action::UrlDecode).unwrap(), "a+b c");
        for bad in ["%", "%A", "%GG", "%FF"] {
            assert!(convert(bad, Action::UrlDecode).is_err());
        }
        for bad in ["*", "YWJ", "/w=="] {
            assert!(convert(bad, Action::Base64Decode).is_err());
        }
    }
}
