use std::collections::HashMap;

use dom_query::{Document, NodeId, NodeRef, Selection};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapshotMode {
    Compact,
    Interactive,
    Full,
}

impl Default for SnapshotMode {
    fn default() -> Self {
        Self::Compact
    }
}

impl SnapshotMode {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "interactive" | "i" => Self::Interactive,
            "full" | "f" => Self::Full,
            _ => Self::Compact,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ElementRefInfo {
    pub ref_id: String,
    pub role: String,
    pub tag: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub href: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
    pub selector_hint: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SnapshotResult {
    pub url: String,
    pub title: String,
    pub status: u16,
    pub mode: SnapshotMode,
    pub interactive_count: usize,
    pub elements: Vec<ElementRefInfo>,
    pub text: String,
}

pub fn normalize_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len().min(256));
    let mut prev_space = true;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn is_hidden_element(node: &NodeRef<'_>) -> bool {
    if node.has_attr("hidden") {
        return true;
    }
    if let Some(aria_hidden) = node.attr("aria-hidden") {
        if aria_hidden.eq_ignore_ascii_case("true") {
            return true;
        }
    }
    if let Some(style) = node.attr("style") {
        let compact: String = style
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .to_ascii_lowercase();
        if compact.contains("display:none") || compact.contains("visibility:hidden") {
            return true;
        }
    }
    false
}

fn is_skipped_tag(tag: &str) -> bool {
    matches!(
        tag,
        "head" | "script" | "style" | "noscript" | "template" | "svg" | "meta" | "link" | "title"
    )
}

fn interactive_role(node: &NodeRef<'_>, tag: &str) -> Option<&'static str> {
    if let Some(role) = node.attr("role") {
        let r = role.trim().to_ascii_lowercase();
        match r.as_str() {
            "button" => return Some("button"),
            "link" => return Some("link"),
            "textbox" => return Some("textbox"),
            "searchbox" => return Some("searchbox"),
            "checkbox" => return Some("checkbox"),
            "radio" => return Some("radio"),
            "combobox" | "listbox" => return Some("combobox"),
            "menuitem" | "tab" | "switch" => return Some("button"),
            _ => {}
        }
    }

    match tag {
        "a" if node.has_attr("href") => Some("link"),
        "button" => Some("button"),
        "textarea" => Some("textbox"),
        "select" => Some("combobox"),
        "summary" => Some("button"),
        "input" => {
            let t = node
                .attr("type")
                .map(|v| v.trim().to_ascii_lowercase())
                .unwrap_or_else(|| "text".to_string());
            match t.as_str() {
                "hidden" => None,
                "submit" | "button" | "reset" | "image" => Some("button"),
                "checkbox" => Some("checkbox"),
                "radio" => Some("radio"),
                "search" => Some("searchbox"),
                _ => Some("textbox"),
            }
        }
        _ => {
            if node.has_attr("onclick") {
                Some("button")
            } else {
                None
            }
        }
    }
}

fn build_selector_hint(node: &NodeRef<'_>, tag: &str) -> String {
    if let Some(id) = node.id_attr() {
        let id_s = id.trim();
        if !id_s.is_empty() {
            return format!("#{id_s}");
        }
    }
    if let Some(name) = node.attr("name") {
        let n = name.trim();
        if !n.is_empty() {
            return format!("{tag}[name=\"{n}\"]");
        }
    }
    if let Some(cls) = node.class() {
        let first_cls = cls.split_whitespace().next().unwrap_or("");
        if !first_cls.is_empty() {
            return format!("{tag}.{first_cls}");
        }
    }
    tag.to_string()
}

fn resolve_href(base_url: &str, href: &str) -> String {
    let trimmed = href.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("javascript:")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with('#')
    {
        return trimmed.to_string();
    }
    if let Ok(base) = Url::parse(base_url) {
        if let Ok(joined) = base.join(trimmed) {
            return joined.to_string();
        }
    }
    trimmed.to_string()
}

fn extract_element_label(node: &NodeRef<'_>, tag: &str) -> String {
    for attr in ["aria-label", "title", "alt", "placeholder"] {
        if let Some(v) = node.attr(attr) {
            let clean = normalize_ws(&v);
            if !clean.is_empty() {
                return truncate_chars(&clean, 120);
            }
        }
    }
    if tag == "input" {
        if let Some(val) = node.attr("value") {
            let clean = normalize_ws(&val);
            if !clean.is_empty() {
                return truncate_chars(&clean, 120);
            }
        }
        if let Some(name) = node.attr("name") {
            let clean = normalize_ws(&name);
            if !clean.is_empty() {
                return truncate_chars(&clean, 120);
            }
        }
    }
    let text = normalize_ws(&node.text());
    truncate_chars(&text, 120)
}

struct WalkCtx<'a> {
    base_url: &'a str,
    mode: SnapshotMode,
    max_elements: usize,
    elements: Vec<ElementRefInfo>,
    ref_map: HashMap<String, NodeId>,
    lines: Vec<String>,
    seen_text_blocks: usize,
}

impl<'a> WalkCtx<'a> {
    fn next_ref(&mut self, node: &NodeRef<'_>, tag: &str, role: &str) -> Option<ElementRefInfo> {
        if self.elements.len() >= self.max_elements {
            return None;
        }
        let idx = self.elements.len() + 1;
        let ref_id = format!("@e{idx}");
        let label = extract_element_label(node, tag);
        let href = if tag == "a" {
            node.attr("href").map(|h| resolve_href(self.base_url, &h))
        } else {
            None
        };
        let input_type = if tag == "input" {
            Some(
                node.attr("type")
                    .map(|v| v.trim().to_ascii_lowercase())
                    .unwrap_or_else(|| "text".to_string()),
            )
        } else {
            None
        };
        let name = node.attr("name").map(|s| s.to_string());
        let value = if tag == "textarea" {
            let t = node.text().to_string();
            if t.is_empty() { None } else { Some(t) }
        } else if tag == "select" {
            let selected = Selection::from(*node)
                .try_select("option[selected]")
                .and_then(|sel| {
                    sel.nodes().first().map(|opt| {
                        opt.attr("value")
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| normalize_ws(&opt.text()))
                    })
                });
            selected.or_else(|| node.attr("value").map(|s| s.to_string()))
        } else {
            node.attr("value").map(|s| s.to_string())
        };
        let placeholder = node.attr("placeholder").map(|s| s.to_string());
        let checked = if matches!(input_type.as_deref(), Some("checkbox") | Some("radio")) {
            Some(node.has_attr("checked"))
        } else {
            None
        };
        let disabled = if node.has_attr("disabled") {
            Some(true)
        } else {
            None
        };
        let selector_hint = build_selector_hint(node, tag);

        let info = ElementRefInfo {
            ref_id: ref_id.clone(),
            role: role.to_string(),
            tag: tag.to_string(),
            label,
            href,
            input_type,
            name,
            value,
            placeholder,
            checked,
            disabled,
            selector_hint,
        };
        self.ref_map.insert(ref_id, node.id);
        self.elements.push(info.clone());
        Some(info)
    }

    fn format_interactive_line(info: &ElementRefInfo) -> String {
        let mut line = format!("{} [{}]", info.ref_id, info.role);
        if !info.label.is_empty() {
            line.push_str(&format!(" \"{}\"", info.label));
        }
        if let Some(ref name) = info.name {
            line.push_str(&format!(" name={name}"));
        }
        if let Some(ref ph) = info.placeholder {
            if info.label != *ph {
                line.push_str(&format!(" placeholder=\"{}\"", truncate_chars(ph, 40)));
            }
        }
        if let Some(ref val) = info.value {
            if !val.is_empty() && info.role != "button" {
                line.push_str(&format!(" value=\"{}\"", truncate_chars(val, 40)));
            }
        }
        if let Some(checked) = info.checked {
            line.push_str(if checked { " [checked]" } else { " [unchecked]" });
        }
        if info.disabled == Some(true) {
            line.push_str(" [disabled]");
        }
        if let Some(ref href) = info.href {
            line.push_str(&format!(" -> {}", truncate_chars(href, 80)));
        }
        line
    }

    fn walk(&mut self, node: &NodeRef<'_>) {
        if node.is_element() {
            let tag = node
                .node_name()
                .map(|n| n.to_ascii_lowercase())
                .unwrap_or_default();

            if is_skipped_tag(&tag) || is_hidden_element(node) {
                return;
            }

            if let Some(role) = interactive_role(node, &tag) {
                if let Some(info) = self.next_ref(node, &tag, role) {
                    self.lines.push(Self::format_interactive_line(&info));
                }
                // Still inspect children of container-like anchors/buttons only if they contain nested controls
                if tag != "select" {
                    for child in node.children() {
                        if child.is_element() {
                            self.walk(&child);
                        }
                    }
                }
                return;
            }

            if self.mode != SnapshotMode::Interactive {
                match tag.as_str() {
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        let txt = normalize_ws(&node.text());
                        if !txt.is_empty() {
                            let level = tag[1..].parse::<usize>().unwrap_or(2);
                            let prefix = "#".repeat(level.clamp(1, 6));
                            self.lines.push(format!("{prefix} {}", truncate_chars(&txt, 160)));
                            return;
                        }
                    }
                    "img" => {
                        if let Some(alt) = node.attr("alt") {
                            let clean = normalize_ws(&alt);
                            if !clean.is_empty() {
                                self.lines.push(format!("[img] {}", truncate_chars(&clean, 100)));
                            }
                        }
                        return;
                    }
                    _ => {}
                }
            }
        }

        if node.is_text() && self.mode != SnapshotMode::Interactive {
            let txt = normalize_ws(&node.text());
            if !txt.is_empty() {
                let cap = if self.mode == SnapshotMode::Full {
                    500
                } else {
                    220
                };
                if self.mode == SnapshotMode::Full || self.seen_text_blocks < 250 {
                    self.seen_text_blocks += 1;
                    self.lines.push(truncate_chars(&txt, cap));
                }
            }
            return;
        }

        for child in node.children() {
            self.walk(&child);
        }
    }
}

/// Builds a compact semantic snapshot for LLM agents and assigns `@e1..@eN` element handles.
pub fn build_snapshot(
    doc: &Document,
    page_url: &str,
    status: u16,
    mode: SnapshotMode,
    max_elements: usize,
) -> (SnapshotResult, HashMap<String, NodeId>) {
    let title = doc
        .try_select("title")
        .map(|s| normalize_ws(&s.text()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "(untitled)".to_string());

    let mut ctx = WalkCtx {
        base_url: page_url,
        mode,
        max_elements,
        elements: Vec::new(),
        ref_map: HashMap::new(),
        lines: Vec::new(),
        seen_text_blocks: 0,
    };

    let root = doc.root();
    ctx.walk(&root);

    let mut header = format!(
        "URL: {page_url}\nTitle: {title}\nStatus: {status} | Interactive refs: {}\n---",
        ctx.elements.len()
    );
    if !ctx.lines.is_empty() {
        header.push('\n');
        header.push_str(&ctx.lines.join("\n"));
    }

    let result = SnapshotResult {
        url: page_url.to_string(),
        title,
        status,
        mode,
        interactive_count: ctx.elements.len(),
        elements: ctx.elements,
        text: header,
    };
    (result, ctx.ref_map)
}

/// Extracts clean Markdown suitable for LLM RAG/reading, removing script/style/svg noise.
pub fn extract_markdown(doc: &Document, main_only: bool, max_chars: usize) -> String {
    let (working, isolated_main) = if main_only {
        let mut chosen: Option<Document> = None;
        for sel in ["main", "[role=\"main\"]"] {
            if let Some(found) = doc.try_select(sel) {
                if let Some(first) = found.nodes().first() {
                    if !normalize_ws(&first.text()).is_empty() {
                        chosen = Some(Document::fragment(first.html()));
                        break;
                    }
                }
            }
        }
        if chosen.is_none() {
            if let Some(found) = doc.try_select("article") {
                if found.nodes().len() == 1 && !normalize_ws(&found.nodes()[0].text()).is_empty() {
                    chosen = Some(Document::fragment(found.nodes()[0].html()));
                }
            }
        }
        match chosen {
            Some(frag) => (frag, true),
            None => (doc.clone(), false),
        }
    } else {
        (doc.clone(), false)
    };

    if let Some(noise) = working.try_select("script, style, noscript, svg, template, iframe") {
        noise.remove();
    }
    if main_only {
        if let Some(chrome) = working.try_select("nav, footer, aside") {
            chrome.remove();
        }
        if !isolated_main {
            if let Some(headers) = working.try_select("header") {
                headers.remove();
            }
        }
    }

    let raw_md = working.md(None);
    let mut cleaned = String::with_capacity(raw_md.len());
    let mut blank_run = 0usize;
    for line in raw_md.lines() {
        let trimmed_end = line.trim_end();
        if trimmed_end.is_empty() {
            blank_run += 1;
            if blank_run <= 1 {
                cleaned.push('\n');
            }
        } else {
            blank_run = 0;
            cleaned.push_str(trimmed_end);
            cleaned.push('\n');
        }
    }
    let trimmed = cleaned.trim();
    if max_chars > 0 {
        truncate_chars(trimmed, max_chars)
    } else {
        trimmed.to_string()
    }
}

/// Extracts structured JSON records using an item CSS selector and field specs:
/// `"subselector"` (text), `"subselector@attr"` (attribute), `"@attr"` / `"@text"` / `"@html"`.
pub fn extract_structured(
    doc: &Document,
    item_selector: &str,
    fields: &[(String, String)],
    limit: usize,
) -> Result<Vec<Value>, String> {
    let items = doc
        .try_select(item_selector)
        .ok_or_else(|| format!("Invalid item CSS selector: '{item_selector}'"))?;

    let mut rows = Vec::new();
    for item_node in items.nodes().iter().take(limit.max(1)) {
        let item_sel = Selection::from(*item_node);
        if fields.is_empty() {
            let mut obj = Map::new();
            obj.insert("text".to_string(), Value::String(normalize_ws(&item_node.text())));
            if let Some(href) = item_node.attr("href") {
                obj.insert("href".to_string(), Value::String(href.to_string()));
            }
            rows.push(Value::Object(obj));
            continue;
        }

        let mut obj = Map::new();
        for (key, spec) in fields {
            let val = eval_field_spec(item_node, &item_sel, spec)?;
            obj.insert(key.clone(), val);
        }
        rows.push(Value::Object(obj));
    }
    Ok(rows)
}

fn eval_field_spec(
    item_node: &NodeRef<'_>,
    item_sel: &Selection<'_>,
    spec: &str,
) -> Result<Value, String> {
    let trimmed = spec.trim();
    if let Some(attr) = trimmed.strip_prefix('@') {
        return Ok(match attr {
            "text" => Value::String(normalize_ws(&item_node.text())),
            "html" => Value::String(item_node.inner_html().to_string()),
            _ => item_node
                .attr(attr)
                .map(|v| Value::String(v.to_string()))
                .unwrap_or(Value::Null),
        });
    }

    if let Some((sub_sel, attr)) = trimmed.rsplit_once('@') {
        let sub = item_sel
            .try_select(sub_sel.trim())
            .ok_or_else(|| format!("Invalid field CSS selector: '{}'", sub_sel.trim()))?;
        let Some(first) = sub.nodes().first() else {
            return Ok(Value::Null);
        };
        return Ok(match attr.trim() {
            "text" => Value::String(normalize_ws(&first.text())),
            "html" => Value::String(first.inner_html().to_string()),
            a => first
                .attr(a)
                .map(|v| Value::String(v.to_string()))
                .unwrap_or(Value::Null),
        });
    }

    let sub = item_sel
        .try_select(trimmed)
        .ok_or_else(|| format!("Invalid field CSS selector: '{trimmed}'"))?;
    let Some(first) = sub.nodes().first() else {
        return Ok(Value::Null);
    };
    Ok(Value::String(normalize_ws(&first.text())))
}
