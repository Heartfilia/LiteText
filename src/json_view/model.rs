//! A bounded preorder index over the original JSON. Keep source spans rather
//! than parsing into Value: duplicate fields and exact numbers are significant.
use std::{collections::HashMap, ops::Range};

pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_NODES: usize = 200_000;
const MAX_DEPTH: usize = 128;

pub(super) struct Node {
    pub span: Range<usize>,
    parent: Option<usize>,
    key: Option<String>,
    // Index within an array, or occurrence among equal object keys.
    ordinal: usize,
    children: Vec<usize>,
    pub depth: usize,
    end: usize,
    pub expanded: bool,
}

pub(super) struct Tree {
    pub source: String,
    pub nodes: Vec<Node>,
}

pub(super) fn short(s: &str, limit: usize) -> String {
    let mut chars = s.chars();
    let mut text: String = chars.by_ref().take(limit).collect();
    if chars.next().is_some() {
        text.push('…');
    }
    text.replace('\n', "↵")
        .replace('\r', "␍")
        .replace('\t', "⇥")
}

impl Tree {
    pub fn parse(source: String) -> Result<Self, String> {
        if source.len() > MAX_BYTES {
            return Err("JSON 超过 8 MiB / JSON exceeds 8 MiB".into());
        }
        crate::json_plugin::validate_json(&source).map_err(|e| e.to_string())?;
        let mut nodes: Vec<Node> = Vec::new();
        let mut stack: Vec<usize> = Vec::new();
        let mut occurrences = HashMap::new();
        let mut key = None;
        let mut tokens = crate::json_tools::tokens(&source).peekable();
        while let Some(span) = tokens.next() {
            let token = &source[span.clone()];
            match token {
                "," | ":" => continue,
                "}" | "]" => {
                    let id = stack.pop().ok_or("Invalid JSON container")?;
                    nodes[id].span.end = span.end;
                    nodes[id].end = nodes.len();
                    continue;
                }
                _ if tokens
                    .peek()
                    .is_some_and(|next| &source[next.clone()] == ":") =>
                {
                    key = Some(serde_json::from_str::<String>(token).map_err(|e| e.to_string())?);
                    continue;
                }
                _ => {}
            }
            let id = nodes.len();
            let depth = stack.len();
            if id >= MAX_NODES || depth > MAX_DEPTH {
                return Err(
                    "JSON 上限：20 万节点、128 层 / Limit: 200,000 nodes, depth 128".into(),
                );
            }
            let parent = stack.last().copied();
            let mut ordinal = 0;
            if let Some(p) = parent {
                if let Some(k) = &key {
                    let next = occurrences.entry((p, k.clone())).or_insert(0);
                    ordinal = *next;
                    *next += 1;
                } else {
                    ordinal = nodes[p].children.len();
                }
                nodes[p].children.push(id);
            }
            nodes.push(Node {
                span,
                parent,
                key: key.take(),
                ordinal,
                children: Vec::new(),
                depth,
                end: id + 1,
                expanded: id == 0,
            });
            if matches!(token, "{" | "[") {
                stack.push(id);
            }
        }
        drop(tokens);
        if nodes.is_empty() || !stack.is_empty() {
            return Err("Invalid JSON".into());
        }
        Ok(Self { source, nodes })
    }

    pub fn visible(&self) -> Vec<usize> {
        let mut ids = Vec::new();
        let mut i = 0;
        while let Some(node) = self.nodes.get(i) {
            ids.push(i);
            i = if node.expanded { i + 1 } else { node.end };
        }
        ids
    }

    pub fn raw(&self, id: usize) -> &str {
        &self.source[self.nodes[id].span.clone()]
    }
    pub fn branch(&self, id: usize) -> bool {
        !self.nodes[id].children.is_empty()
    }

    pub fn value(&self, id: usize) -> String {
        let raw = self.raw(id);
        let n = self.nodes[id].children.len();
        match raw.as_bytes()[0] {
            b'{' => format!("{{ {n} }}"),
            b'[' => format!("[ {n} ]"),
            _ => short(raw, 120),
        }
    }

    pub fn name(&self, id: usize) -> String {
        let node = &self.nodes[id];
        match &node.key {
            Some(k) => {
                let mut label = short(k, 80);
                if label.is_empty() {
                    label = "\"\"".into();
                }
                if node.ordinal > 0 {
                    label.push_str(&format!(" #{}", node.ordinal + 1));
                }
                label
            }
            None if node.parent.is_none() => "$".into(),
            None => format!("[{}]", node.ordinal),
        }
    }

    pub fn path(&self, mut id: usize, display: bool) -> String {
        use std::fmt::Write;
        let mut ancestors = Vec::new();
        while let Some(p) = self.nodes[id].parent {
            ancestors.push(id);
            id = p;
        }
        let mut path = String::from("$");
        for id in ancestors.into_iter().rev() {
            let node = &self.nodes[id];
            if let Some(k) = &node.key {
                let key = if display { short(k, 80) } else { k.clone() };
                if key.starts_with(|c: char| c == '_' || c.is_ascii_alphabetic())
                    && key.chars().all(|c| c == '_' || c.is_ascii_alphanumeric())
                {
                    path.push('.');
                    path.push_str(&key);
                } else {
                    let _ = write!(path, "[{}]", serde_json::to_string(&key).unwrap());
                }
                if display && node.ordinal > 0 {
                    let _ = write!(path, " #{}", node.ordinal + 1);
                }
            } else {
                let _ = write!(path, "[{}]", node.ordinal);
            }
        }
        path
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Difference(pub Option<usize>, pub Option<usize>);

impl Difference {
    pub fn kind(self) -> usize {
        match self {
            Self(None, _) => 0,
            Self(_, None) => 1,
            _ => 2,
        }
    }
}

pub(super) fn compare(left: &Tree, right: &Tree) -> Vec<Difference> {
    fn visit(a: &Tree, i: usize, b: &Tree, j: usize, out: &mut Vec<Difference>) {
        let (av, bv) = (a.raw(i), b.raw(j));
        let (ac, bc) = (&a.nodes[i].children, &b.nodes[j].children);
        match (av.as_bytes()[0], bv.as_bytes()[0]) {
            (b'{', b'{') => {
                // Each occurrence is independent. Field reordering never hides
                // differences in earlier duplicate values.
                fn field(node: &Node) -> (&str, usize) {
                    (node.key.as_deref().unwrap_or_default(), node.ordinal)
                }
                let mut index: HashMap<_, _> =
                    bc.iter().map(|&k| (field(&b.nodes[k]), k)).collect();
                for &child in ac {
                    if let Some(other) = index.remove(&field(&a.nodes[child])) {
                        visit(a, child, b, other, out);
                    } else {
                        out.push(Difference(Some(child), None));
                    }
                }
                for &child in bc {
                    if index.contains_key(&field(&b.nodes[child])) {
                        out.push(Difference(None, Some(child)));
                    }
                }
            }
            (b'[', b'[') => {
                for (&x, &y) in ac.iter().zip(bc) {
                    visit(a, x, b, y, out);
                }
                out.extend(ac.iter().skip(bc.len()).map(|&x| Difference(Some(x), None)));
                out.extend(bc.iter().skip(ac.len()).map(|&y| Difference(None, Some(y))));
            }
            _ if av == bv => {}
            (b'"', b'"')
                if serde_json::from_str::<String>(av)
                    .is_ok_and(|s| serde_json::from_str::<String>(bv).is_ok_and(|t| t == s)) => {}
            _ => out.push(Difference(Some(i), Some(j))),
        }
    }
    let mut out = Vec::new();
    visit(left, 0, right, 0, &mut out);
    out
}
