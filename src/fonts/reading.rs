//! Independent prose, interface and code fonts with shared system fallbacks.
use super::{Choice, install, installed_face, system_stack};
use eframe::egui::{self, FontFamily, FontId};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum Role {
    #[default]
    Prose,
    Interface,
    Code,
}

impl Role {
    pub(super) const ALL: [Self; 3] = [Self::Prose, Self::Interface, Self::Code];

    pub(super) fn default_face(self) -> Face {
        match self {
            Self::Prose => Face::Serif,
            Self::Interface => Face::Sans,
            Self::Code => Face::Mono,
        }
    }

    fn family(self) -> FontFamily {
        match self {
            Self::Prose => {
                static FAMILY: std::sync::OnceLock<FontFamily> = std::sync::OnceLock::new();
                FAMILY
                    .get_or_init(|| FontFamily::Name("reading-prose".into()))
                    .clone()
            }
            Self::Interface => FontFamily::Proportional,
            Self::Code => FontFamily::Monospace,
        }
    }

    pub(super) fn sample(self, ui: &egui::Ui, size: f32) -> FontId {
        match self {
            Self::Prose => prose(ui, size),
            _ => FontId::new(size, self.family()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Face {
    Serif,
    Sans,
    Mono,
    System,
    Installed(Choice),
}

impl Face {
    pub(super) fn name(&self, zh: bool) -> &str {
        match self {
            Self::Serif => "Noto Serif",
            Self::Sans => "Inter",
            Self::Mono => "JetBrains Mono",
            Self::System if zh => "系统字体",
            Self::System => "System font",
            Self::Installed(choice) => &choice.family,
        }
    }
}

/// Each override is independent so separate windows can change different roles.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Profile {
    prose: Option<Face>,
    interface: Option<Face>,
    code: Option<Face>,
}

impl Profile {
    #[cfg(test)]
    pub(crate) fn with_prose(choice: Choice) -> Self {
        Self {
            prose: Some(Face::Installed(choice)),
            ..Self::default()
        }
    }

    pub(super) fn face(&self, role: Role) -> Face {
        match role {
            Role::Prose => &self.prose,
            Role::Interface => &self.interface,
            Role::Code => &self.code,
        }
        .clone()
        .unwrap_or_else(|| role.default_face())
    }

    pub(super) fn choose(&mut self, role: Role, face: Face) {
        let target = match role {
            Role::Prose => &mut self.prose,
            Role::Interface => &mut self.interface,
            Role::Code => &mut self.code,
        };
        *target = (face != role.default_face()).then_some(face);
    }

    pub(crate) fn apply(&self, ctx: &egui::Context) {
        let mut definitions = crate::base_fonts(super::workspace_cjk());
        system_stack(&mut definitions);
        for (face, bytes) in [
            (
                Face::Serif,
                include_bytes!("../../assets/fonts/reading/NotoSerif-Regular.ttf").as_slice(),
            ),
            (
                Face::Sans,
                include_bytes!("../../assets/fonts/reading/Inter-Regular.ttf").as_slice(),
            ),
            (
                Face::Mono,
                include_bytes!("../../assets/fonts/reading/JetBrainsMono-Regular.ttf").as_slice(),
            ),
        ] {
            definitions.font_data.insert(
                face.name(false).into(),
                Arc::new(egui::FontData::from_static(bytes)),
            );
        }
        // Snapshot the base stack before applying any overrides. Changing the
        // interface must never change a document's glyphs or wrap points.
        let ui_stack = definitions.families[&FontFamily::Proportional].clone();
        definitions.families.insert(Role::Prose.family(), ui_stack);
        let mut missing = [false; 3];
        let mut loaded = Vec::<(Choice, String)>::new();
        // Load code first: reusing a face from a less restrictive role must
        // never bypass its fixed-pitch check.
        for role in [Role::Code, Role::Prose, Role::Interface] {
            let fixed = role == Role::Code;
            let face = self.face(role);
            let primary = match &face {
                Face::Installed(choice) => {
                    if let Some((_, key)) = loaded.iter().find(|(f, _)| f == choice) {
                        Some(key.clone())
                    } else {
                        installed_face(choice, fixed).map(|data| {
                            let key = format!("reading-{role:?}");
                            definitions.font_data.insert(key.clone(), Arc::new(data));
                            loaded.push((choice.clone(), key.clone()));
                            key
                        })
                    }
                }
                Face::System => Some(if fixed { "system-mono" } else { "system-ui" }.to_owned())
                    .filter(|key| definitions.font_data.contains_key(key)),
                Face::Sans | Face::Serif if fixed => None,
                _ => Some(face.name(false).to_owned()),
            };
            missing[role as usize] = primary.is_none();
            let stack = definitions.families.get_mut(&role.family()).unwrap();
            let default = role.default_face().name(false).to_owned();
            stack.insert(0, default.clone());
            if let Some(key) = primary.filter(|key| *key != default) {
                stack.retain(|name| name != &key);
                stack.insert(0, key);
            }
        }
        install(ctx, definitions, missing);
    }
}

/// set_fonts takes effect on the next pass. Consult the live definitions so
/// the preview can also be drawn safely in the current pass.
pub(crate) fn prose(ui: &egui::Ui, size: f32) -> FontId {
    let family = Role::Prose.family();
    if ui.fonts(|f| f.lock().fonts.definitions().families.contains_key(&family)) {
        FontId::new(size, family)
    } else {
        FontId::proportional(size)
    }
}
