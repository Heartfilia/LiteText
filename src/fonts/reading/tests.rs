use super::*;
use crate::{LiteTextApp, caret_motion::Feel, fonts};
use std::path::Path;

fn installed(file: &str) -> Choice {
    Choice {
        family: "Test family".into(),
        path: Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets/fonts/reading")
            .join(file),
        index: 0,
    }
}

fn primary(ctx: &egui::Context) -> [String; 3] {
    let mut names = Default::default();
    let _ = ctx.run(Default::default(), |ctx| {
        names = ctx.fonts(|f| {
            let lock = f.lock();
            let defs = lock.fonts.definitions();
            Role::ALL.map(|role| defs.families[&role.family()][0].clone())
        });
    });
    names
}

#[test]
fn default_roles_use_three_real_faces_with_independent_layouts() {
    let ctx = egui::Context::default();
    let mut profile = Profile::default();
    profile.apply(&ctx);
    assert_eq!(primary(&ctx), ["Noto Serif", "Inter", "JetBrains Mono"]);
    let measure = || {
        ctx.fonts(|f| {
            let layout = |role: Role| {
                f.layout(
                    "Wide Wi 文字 123\n".repeat(3),
                    FontId::new(16., role.family()),
                    egui::Color32::WHITE,
                    100.,
                )
            };
            let mono = FontId::monospace(14.);
            for c in "abcdefABCDEF0123456789 Wi".chars() {
                assert_eq!(f.glyph_width(&mono, c), f.glyph_width(&mono, '0'));
            }
            if f.lock().fonts.definitions().font_data.contains_key("cjk") {
                for role in Role::ALL {
                    assert!(f.has_glyphs(&FontId::new(16., role.family()), "Aa中0"));
                }
            }
            let body = layout(Role::Prose);
            assert!(
                f.glyph_width(&FontId::new(16., Role::Prose.family()), 'W')
                    > f.glyph_width(&FontId::new(16., Role::Prose.family()), 'i')
            );
            body.rows.iter().map(|r| r.rect).collect::<Vec<_>>()
        })
    };
    let rows = measure();
    profile.choose(Role::Interface, Face::Mono);
    profile.apply(&ctx);
    assert_eq!(
        primary(&ctx),
        ["Noto Serif", "JetBrains Mono", "JetBrains Mono"]
    );
    assert_eq!(rows, measure());
    profile.choose(Role::Interface, Role::Interface.default_face());
    assert_eq!(profile, Profile::default());
}

#[test]
fn default_font_bytes_are_borrowed_and_replacing_an_installed_face_releases_it() {
    let ctx = egui::Context::default();
    let default = Profile::default();
    default.apply(&ctx);
    primary(&ctx);
    let system = ctx.fonts(|f| {
        let guard = f.lock();
        let fonts = &guard.fonts.definitions().font_data;
        assert!(
            fonts
                .values()
                .all(|data| matches!(data.font, std::borrow::Cow::Borrowed(_)))
        );
        fonts
            .iter()
            .map(|(name, data)| (name.clone(), data.font.as_ptr()))
            .collect::<Vec<_>>()
    });
    let custom = Profile::with_prose(installed("Inter-Regular.ttf"));
    custom.apply(&ctx);
    assert_eq!(primary(&ctx)[0], "reading-Prose");
    let old = ctx.fonts(|f| {
        let guard = f.lock();
        let fonts = &guard.fonts.definitions().font_data;
        for (name, ptr) in &system {
            assert_eq!(fonts[name].font.as_ptr(), *ptr);
        }
        let custom = &fonts["reading-Prose"];
        assert!(matches!(custom.font, std::borrow::Cow::Owned(_)));
        Arc::downgrade(custom)
    });
    default.apply(&ctx);
    assert_eq!(primary(&ctx)[0], "Noto Serif");
    assert!(old.upgrade().is_none());
}

#[test]
fn roles_reject_missing_or_proportional_code_fonts_independently() {
    let ctx = egui::Context::default();
    let mut profile = Profile::default();
    let face = Face::Installed(installed("Inter-Regular.ttf"));
    profile.choose(Role::Prose, face.clone());
    profile.choose(Role::Code, face);
    profile.choose(Role::Interface, Face::Installed(installed("missing.ttf")));
    profile.apply(&ctx);
    assert_eq!(primary(&ctx), ["reading-Prose", "Inter", "JetBrains Mono"]);
    assert_eq!(
        ctx.data(|d| d.get_temp::<[bool; 3]>(egui::Id::new("reading_missing"))),
        Some([false, true, true])
    );
    let choice = installed("JetBrainsMono-Regular.ttf");
    let scanned = fonts::scan(&[choice.path.parent().unwrap().to_owned()]);
    assert!(scanned.iter().any(|f| f.path == choice.path && f.fixed));
    profile.choose(Role::Code, Face::Installed(choice));
    profile.apply(&ctx);
    assert_eq!(primary(&ctx)[2], "reading-Code");
}

#[test]
fn role_choices_persist_and_merge_without_replacing_another_windows_face() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("preferences.json");
    std::fs::write(
        &path,
        br#"{"typing_feel":"Smooth","workspace_font_builtin":true}"#,
    )
    .unwrap();
    let open = || {
        let mut app = LiteTextApp::default();
        app.preferences.path_override = Some(path.clone());
        app.load_preferences().unwrap();
        app
    };
    let mut a = open();
    let mut b = open();
    assert_eq!(a.font_roles, Profile::default());
    a.font_roles.choose(Role::Prose, Face::Sans);
    a.save_preferences(true).unwrap();
    let custom = Face::Installed(installed("Inter-Regular.ttf"));
    b.font_roles.choose(Role::Interface, custom.clone());
    b.save_preferences(true).unwrap();
    let app = open();
    assert_eq!(app.typing_feel, Feel::Smooth);
    assert_eq!(app.font_roles.face(Role::Prose), Face::Sans);
    assert_eq!(app.font_roles.face(Role::Interface), custom);
    a.font_roles.choose(Role::Prose, Face::Serif);
    a.save_preferences(true).unwrap();
    let app = open();
    assert_eq!(app.font_roles.face(Role::Prose), Face::Serif);
    assert_eq!(app.font_roles.face(Role::Interface), custom);
    assert_eq!(app.font_roles.face(Role::Code), Face::Mono);
}
