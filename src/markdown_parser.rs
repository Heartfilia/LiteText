//! One Markdown grammar for the native workspace and HTML export.
//!
//! Byte offsets always address the original UTF-8 source. Presentation policy
//! (raw HTML escaping, URL filtering, editable islands) lives in consumers, not
//! in a second Markdown grammar. Footnotes and math are intentionally disabled.
use pulldown_cmark::{Event, Options, Parser, Tag};
use std::ops::Range;

pub(crate) fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS
}

#[cfg(test)]
pub(crate) fn core_events(source: &str) -> Vec<(Event<'_>, Range<usize>)> {
    Parser::new(source).into_offset_iter().collect()
}

pub(crate) fn events(source: &str) -> Vec<(Event<'_>, Range<usize>)> {
    Parser::new_ext(source, options())
        .into_offset_iter()
        .collect()
}

#[derive(Clone, Debug)]
pub(crate) struct Node {
    pub(crate) event: Event<'static>,
    pub(crate) range: Range<usize>,
    pub(crate) children: Vec<Node>,
}

impl Node {
    pub(crate) fn tag(&self) -> Option<&Tag<'static>> {
        match &self.event {
            Event::Start(tag) => Some(tag),
            _ => None,
        }
    }

    /// Recover the original balanced event stream without reparsing an island
    /// in isolation (which would lose reference definitions elsewhere).
    pub(crate) fn events(&self) -> Vec<(Event<'static>, Range<usize>)> {
        let mut out = Vec::new();
        let mut stack = vec![(self, false)];
        while let Some((node, closing)) = stack.pop() {
            if closing {
                if let Event::Start(tag) = &node.event {
                    out.push((Event::End(tag.to_end()), node.range.clone()));
                }
            } else {
                out.push((node.event.clone(), node.range.clone()));
                if matches!(node.event, Event::Start(_)) {
                    stack.push((node, true));
                    stack.extend(node.children.iter().rev().map(|child| (child, false)));
                }
            }
        }
        out
    }
}

pub(crate) fn parse(source: &str) -> Vec<Node> {
    let mut roots = Vec::new();
    let mut stack: Vec<Node> = Vec::new();
    // Bound the recursive *presentation tree* (Clone/Drop included), not the
    // shared grammar or HTML export. Pathological deeper native containers are
    // shown as literal source, never silently discarded.
    let mut skipped = 0usize;
    for (event, range) in events(source) {
        if skipped > 0 {
            match event {
                Event::Start(_) => skipped += 1,
                Event::End(_) => skipped -= 1,
                _ => {}
            }
            continue;
        }
        if matches!(event, Event::Start(_)) && stack.len() >= 64 {
            let node = Node {
                event: Event::Text(source[range.clone()].to_owned().into()),
                range,
                children: Vec::new(),
            };
            stack
                .last_mut()
                .expect("depth-limited parent")
                .children
                .push(node);
            skipped = 1;
            continue;
        }
        match event {
            Event::End(_) => {
                let node = stack.pop().expect("balanced CommonMark events");
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else {
                    roots.push(node);
                }
            }
            Event::Start(_) => stack.push(Node {
                event: event.into_static(),
                range,
                children: Vec::new(),
            }),
            _ => {
                let node = Node {
                    event: event.into_static(),
                    range,
                    children: Vec::new(),
                };
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else {
                    roots.push(node);
                }
            }
        }
    }
    debug_assert!(stack.is_empty());
    roots
}
