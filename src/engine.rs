use std::collections::{BTreeMap, HashMap};

use dom_query::{Document, NodeId, NodeRef, Selection};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use url::Url;

use crate::js::{self, JsConfig};
use crate::memory::{self, ProcessMemoryStats};
use crate::net::{NetClient, NetConfig};
use crate::snapshot::{self, SnapshotMode, SnapshotResult};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineConfig {
    pub net: NetConfig,
    pub js: JsConfig,
    pub enable_js_on_load: bool,
    pub strip_visual_bloat: bool,
    pub max_history_per_tab: usize,
    pub default_max_elements: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            net: NetConfig::default(),
            js: JsConfig::default(),
            enable_js_on_load: true,
            strip_visual_bloat: true,
            max_history_per_tab: 8,
            default_max_elements: 250,
        }
    }
}

#[derive(Clone)]
struct HistoryEntry {
    url: String,
    status: u16,
    html: String,
}

pub struct Tab {
    pub id: String,
    pub url: String,
    pub title: String,
    pub status: u16,
    pub doc: Document,
    pub ref_map: HashMap<String, NodeId>,
    pub console: Vec<String>,
    pub last_js_error: Option<String>,
    pub last_js_mem_bytes: i64,
    pub last_fetch_ms: u128,
    pub last_bytes_read: usize,
    history: Vec<HistoryEntry>,
    session_storage: HashMap<String, String>,
}

impl Tab {
    fn blank(id: String) -> Self {
        Self {
            id,
            url: "about:blank".to_string(),
            title: "(blank)".to_string(),
            status: 200,
            doc: Document::from("<!doctype html><html><head><title>(blank)</title></head><body></body></html>"),
            ref_map: HashMap::new(),
            console: Vec::new(),
            last_js_error: None,
            last_js_mem_bytes: 0,
            last_fetch_ms: 0,
            last_bytes_read: 0,
            history: Vec::new(),
            session_storage: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TabSummary {
    pub id: String,
    pub active: bool,
    pub url: String,
    pub title: String,
    pub status: u16,
    pub refs_count: usize,
    pub history_depth: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct PageReport {
    pub tab_id: String,
    pub snapshot: SnapshotResult,
    pub console: Vec<String>,
    pub js_error: Option<String>,
    pub js_mem_bytes: i64,
    pub fetch_ms: u128,
    pub bytes_read: usize,
    pub memory: ProcessMemoryStats,
}

#[derive(Debug, Clone, Serialize)]
pub struct ActionReport {
    pub tab_id: String,
    pub action: String,
    pub target: String,
    pub navigated: bool,
    pub snapshot: SnapshotResult,
    pub console: Vec<String>,
    pub js_error: Option<String>,
    pub memory: ProcessMemoryStats,
}

#[derive(Debug, Clone, Serialize)]
pub struct EvalReport {
    pub tab_id: String,
    pub value: JsonValue,
    pub console: Vec<String>,
    pub navigated_to: Option<String>,
    pub js_mem_bytes: i64,
    pub elapsed_ms: u128,
    pub error: Option<String>,
    pub memory: ProcessMemoryStats,
}

#[derive(Debug, Clone, Serialize)]
pub struct MemoryReport {
    pub process: ProcessMemoryStats,
    pub tabs_open: usize,
    pub total_dom_nodes: usize,
    pub total_history_entries: usize,
    pub total_requests: u64,
    pub blocked_requests: u64,
    pub total_bytes_downloaded: u64,
    pub cookies_count: usize,
    pub local_storage_origins: usize,
}

pub struct BrowserEngine {
    pub config: EngineConfig,
    pub net: NetClient,
    tabs: BTreeMap<String, Tab>,
    active_tab_id: String,
    next_tab_seq: usize,
    local_storage: HashMap<String, HashMap<String, String>>,
}

impl BrowserEngine {
    pub fn new(config: EngineConfig) -> Self {
        let net = NetClient::new(config.net.clone());
        let mut tabs = BTreeMap::new();
        tabs.insert("t1".to_string(), Tab::blank("t1".to_string()));
        Self {
            config,
            net,
            tabs,
            active_tab_id: "t1".to_string(),
            next_tab_seq: 2,
            local_storage: HashMap::new(),
        }
    }

    pub fn active_tab_id(&self) -> &str {
        &self.active_tab_id
    }

    fn resolve_tab_id(&self, tab_id: Option<&str>) -> Result<String, String> {
        let id = tab_id.unwrap_or(&self.active_tab_id);
        if self.tabs.contains_key(id) {
            Ok(id.to_string())
        } else {
            Err(format!("Unknown tab '{id}'"))
        }
    }

    fn tab(&self, tab_id: &str) -> Result<&Tab, String> {
        self.tabs
            .get(tab_id)
            .ok_or_else(|| format!("Unknown tab '{tab_id}'"))
    }

    fn tab_mut(&mut self, tab_id: &str) -> Result<&mut Tab, String> {
        self.tabs
            .get_mut(tab_id)
            .ok_or_else(|| format!("Unknown tab '{tab_id}'"))
    }

    pub fn new_tab(&mut self, activate: bool) -> String {
        let id = format!("t{}", self.next_tab_seq);
        self.next_tab_seq += 1;
        self.tabs.insert(id.clone(), Tab::blank(id.clone()));
        if activate {
            self.active_tab_id = id.clone();
        }
        id
    }

    pub fn switch_tab(&mut self, tab_id: &str) -> Result<String, String> {
        if !self.tabs.contains_key(tab_id) {
            return Err(format!("Unknown tab '{tab_id}'"));
        }
        self.active_tab_id = tab_id.to_string();
        Ok(self.active_tab_id.clone())
    }

    pub fn close_tab(&mut self, tab_id: &str) -> Result<String, String> {
        if self.tabs.len() <= 1 {
            // Reset single remaining tab to blank instead of leaving zero tabs.
            let t = self.tab_mut(tab_id)?;
            *t = Tab::blank(tab_id.to_string());
            return Ok(tab_id.to_string());
        }
        if self.tabs.remove(tab_id).is_none() {
            return Err(format!("Unknown tab '{tab_id}'"));
        }
        if self.active_tab_id == tab_id {
            if let Some(first_id) = self.tabs.keys().next().cloned() {
                self.active_tab_id = first_id;
            }
        }
        Ok(self.active_tab_id.clone())
    }

    pub fn list_tabs(&self) -> Vec<TabSummary> {
        self.tabs
            .values()
            .map(|t| TabSummary {
                id: t.id.clone(),
                active: t.id == self.active_tab_id,
                url: t.url.clone(),
                title: t.title.clone(),
                status: t.status,
                refs_count: t.ref_map.len(),
                history_depth: t.history.len(),
            })
            .collect()
    }

    pub fn open_url(
        &mut self,
        tab_id: Option<&str>,
        raw_url: &str,
        run_js: Option<bool>,
    ) -> Result<PageReport, String> {
        let tid = self.resolve_tab_id(tab_id)?;
        let normalized = normalize_input_url(raw_url);
        let resp = self.net.get(&normalized)?;
        let html = normalize_response_to_html(&resp.url, &resp.content_type, &resp.body);
        self.apply_loaded_page(
            &tid,
            &resp.url,
            resp.status,
            &html,
            resp.elapsed_ms,
            resp.bytes_read,
            run_js.unwrap_or(self.config.enable_js_on_load),
            true,
            0,
        )
    }

    pub fn load_html(
        &mut self,
        tab_id: Option<&str>,
        base_url: &str,
        html: &str,
        run_js: bool,
    ) -> Result<PageReport, String> {
        let tid = self.resolve_tab_id(tab_id)?;
        self.apply_loaded_page(&tid, base_url, 200, html, 0, html.len(), run_js, true, 0)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_loaded_page(
        &mut self,
        tid: &str,
        url: &str,
        status: u16,
        html: &str,
        fetch_ms: u128,
        bytes_read: usize,
        run_js: bool,
        push_history: bool,
        hop: usize,
    ) -> Result<PageReport, String> {
        let mut doc = Document::from(html);
        if self.config.strip_visual_bloat {
            if let Some(bloat) = doc.try_select("style, svg") {
                bloat.remove();
            }
        }

        let origin = origin_key(url);
        let max_history = self.config.max_history_per_tab;

        let mut session_storage = {
            let t = self.tab_mut(tid)?;
            if push_history && t.url != "about:blank" {
                let prev_html = t.doc.html().to_string();
                t.history.push(HistoryEntry {
                    url: t.url.clone(),
                    status: t.status,
                    html: prev_html,
                });
                if t.history.len() > max_history {
                    let excess = t.history.len() - max_history;
                    t.history.drain(0..excess);
                }
            }
            std::mem::take(&mut t.session_storage)
        };

        let mut local_storage = self.local_storage.remove(&origin).unwrap_or_default();
        let js_outcome = if run_js {
            Some(js::run_page_scripts(
                &mut doc,
                url,
                &mut self.net,
                &mut local_storage,
                &mut session_storage,
                &self.config.js,
            ))
        } else {
            None
        };
        self.local_storage.insert(origin, local_storage);

        let pending_nav = js_outcome
            .as_ref()
            .and_then(|o| o.pending_navigation.clone());

        let max_elements = self.config.default_max_elements;
        let (snap, ref_map) = snapshot::build_snapshot(&doc, url, status, SnapshotMode::Compact, max_elements);

        {
            let t = self.tab_mut(tid)?;
            t.url = url.to_string();
            t.title = snap.title.clone();
            t.status = status;
            t.doc = doc;
            t.ref_map = ref_map;
            t.session_storage = session_storage;
            t.last_fetch_ms = fetch_ms;
            t.last_bytes_read = bytes_read;
            if let Some(ref o) = js_outcome {
                t.console = o.console.clone();
                t.last_js_error = o.error.clone();
                t.last_js_mem_bytes = o.peak_js_mem_bytes;
            } else {
                t.console.clear();
                t.last_js_error = None;
                t.last_js_mem_bytes = 0;
            }
        }

        if let Some(next_url) = pending_nav {
            if hop < 3 && next_url != url {
                let resp = self.net.get(&next_url)?;
                let next_html = normalize_response_to_html(&resp.url, &resp.content_type, &resp.body);
                return self.apply_loaded_page(
                    tid,
                    &resp.url,
                    resp.status,
                    &next_html,
                    resp.elapsed_ms,
                    resp.bytes_read,
                    run_js,
                    true,
                    hop + 1,
                );
            }
        }

        let t = self.tab(tid)?;
        Ok(PageReport {
            tab_id: tid.to_string(),
            snapshot: snap,
            console: t.console.clone(),
            js_error: t.last_js_error.clone(),
            js_mem_bytes: t.last_js_mem_bytes,
            fetch_ms: t.last_fetch_ms,
            bytes_read: t.last_bytes_read,
            memory: memory::read_process_memory(),
        })
    }

    pub fn snapshot(
        &mut self,
        tab_id: Option<&str>,
        mode: SnapshotMode,
        max_elements: Option<usize>,
    ) -> Result<SnapshotResult, String> {
        let tid = self.resolve_tab_id(tab_id)?;
        let limit = max_elements.unwrap_or(self.config.default_max_elements);
        let t = self.tab_mut(&tid)?;
        let (snap, ref_map) = snapshot::build_snapshot(&t.doc, &t.url, t.status, mode, limit);
        t.ref_map = ref_map;
        t.title = snap.title.clone();
        Ok(snap)
    }

    fn resolve_target_node_id(&self, tab: &Tab, target: &str) -> Result<NodeId, String> {
        let trimmed = target.trim();
        if trimmed.starts_with("@e") {
            return tab
                .ref_map
                .get(trimmed)
                .copied()
                .ok_or_else(|| format!("Unknown element ref '{trimmed}'. Run snapshot first."));
        }
        let sel = tab
            .doc
            .try_select(trimmed)
            .ok_or_else(|| format!("Invalid CSS selector '{trimmed}'"))?;
        sel.nodes()
            .first()
            .map(|n| n.id)
            .ok_or_else(|| format!("No element matched selector '{trimmed}'"))
    }

    pub fn click(&mut self, tab_id: Option<&str>, target: &str) -> Result<ActionReport, String> {
        let tid = self.resolve_tab_id(tab_id)?;
        #[derive(Clone)]
        enum ClickPlan {
            Navigate(String),
            SubmitForm {
                form_id: NodeId,
                submitter: Option<(String, String)>,
            },
            None,
        }

        let (node_id, onclick_code, page_url) = {
            let t = self.tab(&tid)?;
            let nid = self.resolve_target_node_id(t, target)?;
            let node = NodeRef::new(nid, &t.doc.tree);
            let onclick = node.attr("onclick").map(|s| s.to_string());
            (nid, onclick, t.url.clone())
        };

        let mut console_out = Vec::new();
        let mut js_error = None;
        let mut pending_nav = None;
        let mut default_allowed = true;

        if let Some(code) = onclick_code {
            let origin = origin_key(&page_url);
            let mut local_storage = self.local_storage.remove(&origin).unwrap_or_default();
            let (mut doc_clone, mut session_storage) = {
                let t = self.tab_mut(&tid)?;
                (t.doc.clone(), std::mem::take(&mut t.session_storage))
            };

            let (allowed, outcome) = js::run_inline_handler(
                node_id,
                &code,
                "click",
                &mut doc_clone,
                &page_url,
                &mut self.net,
                &mut local_storage,
                &mut session_storage,
                &self.config.js,
            );

            self.local_storage.insert(origin, local_storage);
            {
                let t = self.tab_mut(&tid)?;
                t.doc = doc_clone;
                t.session_storage = session_storage;
                t.console.extend(outcome.console.clone());
                t.last_js_error = outcome.error.clone();
                t.last_js_mem_bytes = outcome.peak_js_mem_bytes;
            }
            default_allowed = allowed;
            console_out = outcome.console;
            js_error = outcome.error;
            pending_nav = outcome.pending_navigation;
        }

        if let Some(nav_url) = pending_nav {
            let report = self.open_url(Some(&tid), &nav_url, None)?;
            return Ok(ActionReport {
                tab_id: tid,
                action: "click".to_string(),
                target: target.to_string(),
                navigated: true,
                snapshot: report.snapshot,
                console: report.console,
                js_error: report.js_error,
                memory: report.memory,
            });
        }

        let plan = if !default_allowed {
            ClickPlan::None
        } else {
            let t = self.tab(&tid)?;
            let node = NodeRef::new(node_id, &t.doc.tree);
            let tag = node
                .node_name()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();

            if tag == "input" {
                let itype = node
                    .attr("type")
                    .map(|v| v.trim().to_ascii_lowercase())
                    .unwrap_or_else(|| "text".to_string());
                match itype.as_str() {
                    "checkbox" => {
                        if node.has_attr("checked") {
                            node.remove_attr("checked");
                        } else {
                            node.set_attr("checked", "");
                        }
                        ClickPlan::None
                    }
                    "radio" => {
                        if let Some(rname) = node.attr("name") {
                            let radios: Vec<NodeId> = t
                                .doc
                                .try_select(&format!("input[type=\"radio\"][name=\"{}\"]", rname))
                                .map(|s| s.nodes().iter().map(|n| n.id).collect())
                                .unwrap_or_default();
                            for rid in radios {
                                NodeRef::new(rid, &t.doc.tree).remove_attr("checked");
                            }
                        }
                        node.set_attr("checked", "");
                        ClickPlan::None
                    }
                    "submit" | "image" => {
                        if let Some(form) = find_ancestor_form(&node) {
                            let sub = node
                                .attr("name")
                                .map(|n| (n.to_string(), node.attr("value").map(|v| v.to_string()).unwrap_or_default()));
                            ClickPlan::SubmitForm {
                                form_id: form.id,
                                submitter: sub,
                            }
                        } else {
                            ClickPlan::None
                        }
                    }
                    _ => ClickPlan::None,
                }
            } else if tag == "button" {
                let btype = node
                    .attr("type")
                    .map(|v| v.trim().to_ascii_lowercase())
                    .unwrap_or_else(|| "submit".to_string());
                if btype == "submit" || btype.is_empty() {
                    if let Some(form) = find_ancestor_form(&node) {
                        let sub = node
                            .attr("name")
                            .map(|n| (n.to_string(), node.attr("value").map(|v| v.to_string()).unwrap_or_default()));
                        ClickPlan::SubmitForm {
                            form_id: form.id,
                            submitter: sub,
                        }
                    } else {
                        ClickPlan::None
                    }
                } else {
                    ClickPlan::None
                }
            } else if let Some(anchor) = find_self_or_ancestor_link(&node) {
                let href = anchor.attr("href").map(|h| h.to_string()).unwrap_or_default();
                let resolved = resolve_against(&t.url, &href);
                if resolved.starts_with("http://") || resolved.starts_with("https://") {
                    ClickPlan::Navigate(resolved)
                } else {
                    ClickPlan::None
                }
            } else {
                ClickPlan::None
            }
        };

        match plan {
            ClickPlan::Navigate(next_url) => {
                let report = self.open_url(Some(&tid), &next_url, None)?;
                Ok(ActionReport {
                    tab_id: tid,
                    action: "click".to_string(),
                    target: target.to_string(),
                    navigated: true,
                    snapshot: report.snapshot,
                    console: report.console,
                    js_error: report.js_error,
                    memory: report.memory,
                })
            }
            ClickPlan::SubmitForm { form_id, submitter } => {
                self.submit_form_node(&tid, form_id, submitter, "click", target)
            }
            ClickPlan::None => {
                let snap = self.snapshot(Some(&tid), SnapshotMode::Compact, None)?;
                Ok(ActionReport {
                    tab_id: tid,
                    action: "click".to_string(),
                    target: target.to_string(),
                    navigated: false,
                    snapshot: snap,
                    console: console_out,
                    js_error,
                    memory: memory::read_process_memory(),
                })
            }
        }
    }

    pub fn fill(
        &mut self,
        tab_id: Option<&str>,
        target: &str,
        value: &str,
    ) -> Result<ActionReport, String> {
        let tid = self.resolve_tab_id(tab_id)?;
        let (node_id, onchange_code, page_url) = {
            let t = self.tab(&tid)?;
            let nid = self.resolve_target_node_id(t, target)?;
            let node = NodeRef::new(nid, &t.doc.tree);
            let tag = node
                .node_name()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();

            match tag.as_str() {
                "textarea" => {
                    node.set_text(value);
                }
                "select" => {
                    let options: Vec<NodeId> = Selection::from(node)
                        .try_select("option")
                        .map(|s| s.nodes().iter().map(|n| n.id).collect())
                        .unwrap_or_default();
                    let mut matched = false;
                    for oid in &options {
                        let opt = NodeRef::new(*oid, &t.doc.tree);
                        let opt_val = opt
                            .attr("value")
                            .map(|v| v.to_string())
                            .unwrap_or_else(|| snapshot::normalize_ws(&opt.text()));
                        let opt_txt = snapshot::normalize_ws(&opt.text());
                        if !matched && (opt_val == value || opt_txt.eq_ignore_ascii_case(value)) {
                            opt.set_attr("selected", "");
                            matched = true;
                        } else {
                            opt.remove_attr("selected");
                        }
                    }
                    node.set_attr("value", value);
                }
                _ => {
                    node.set_attr("value", value);
                }
            }
            let onchange = node
                .attr("onchange")
                .or_else(|| node.attr("oninput"))
                .map(|s| s.to_string());
            (nid, onchange, t.url.clone())
        };

        let mut console_out = Vec::new();
        let mut js_error = None;
        if let Some(code) = onchange_code {
            let origin = origin_key(&page_url);
            let mut local_storage = self.local_storage.remove(&origin).unwrap_or_default();
            let (mut doc_clone, mut session_storage) = {
                let t = self.tab_mut(&tid)?;
                (t.doc.clone(), std::mem::take(&mut t.session_storage))
            };
            let (_allowed, outcome) = js::run_inline_handler(
                node_id,
                &code,
                "change",
                &mut doc_clone,
                &page_url,
                &mut self.net,
                &mut local_storage,
                &mut session_storage,
                &self.config.js,
            );
            self.local_storage.insert(origin, local_storage);
            let t = self.tab_mut(&tid)?;
            t.doc = doc_clone;
            t.session_storage = session_storage;
            console_out = outcome.console;
            js_error = outcome.error;
        }

        let snap = self.snapshot(Some(&tid), SnapshotMode::Compact, None)?;
        Ok(ActionReport {
            tab_id: tid,
            action: "fill".to_string(),
            target: target.to_string(),
            navigated: false,
            snapshot: snap,
            console: console_out,
            js_error,
            memory: memory::read_process_memory(),
        })
    }

    pub fn submit(&mut self, tab_id: Option<&str>, target: Option<&str>) -> Result<ActionReport, String> {
        let tid = self.resolve_tab_id(tab_id)?;
        let (form_id, submitter) = {
            let t = self.tab(&tid)?;
            let target_str = target.unwrap_or("form");
            let nid = self.resolve_target_node_id(t, target_str)?;
            let node = NodeRef::new(nid, &t.doc.tree);
            let tag = node
                .node_name()
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if tag == "form" {
                (nid, None)
            } else if let Some(form) = find_ancestor_form(&node) {
                let sub = if tag == "button"
                    || (tag == "input"
                        && matches!(
                            node.attr("type").as_deref().map(str::to_ascii_lowercase).as_deref(),
                            Some("submit") | Some("image")
                        )) {
                    node.attr("name").map(|n| {
                        (
                            n.to_string(),
                            node.attr("value").map(|v| v.to_string()).unwrap_or_default(),
                        )
                    })
                } else {
                    None
                };
                (form.id, sub)
            } else {
                return Err(format!("Target '{target_str}' is not a <form> or inside one"));
            }
        };

        self.submit_form_node(&tid, form_id, submitter, "submit", target.unwrap_or("form"))
    }

    fn submit_form_node(
        &mut self,
        tid: &str,
        form_id: NodeId,
        submitter: Option<(String, String)>,
        action_name: &str,
        target_label: &str,
    ) -> Result<ActionReport, String> {
        let (target_url, method, fields) = {
            let t = self.tab(tid)?;
            let form = NodeRef::new(form_id, &t.doc.tree);
            let raw_action = form.attr("action").map(|s| s.to_string()).unwrap_or_default();
            let action_url = if raw_action.trim().is_empty() {
                t.url.split('#').next().unwrap_or(&t.url).to_string()
            } else {
                resolve_against(&t.url, &raw_action)
            };
            let method = form
                .attr("method")
                .map(|s| s.trim().to_ascii_uppercase())
                .unwrap_or_else(|| "GET".to_string());

            let mut fields: Vec<(String, String)> = Vec::new();
            let form_sel = Selection::from(form);

            if let Some(inputs) = form_sel.try_select("input") {
                for inp in inputs.nodes() {
                    if inp.has_attr("disabled") {
                        continue;
                    }
                    let Some(name) = inp.attr("name") else {
                        continue;
                    };
                    let itype = inp
                        .attr("type")
                        .map(|v| v.trim().to_ascii_lowercase())
                        .unwrap_or_else(|| "text".to_string());
                    match itype.as_str() {
                        "submit" | "button" | "reset" | "image" | "file" => {}
                        "checkbox" | "radio" => {
                            if inp.has_attr("checked") {
                                let v = inp
                                    .attr("value")
                                    .map(|s| s.to_string())
                                    .unwrap_or_else(|| "on".to_string());
                                fields.push((name.to_string(), v));
                            }
                        }
                        _ => {
                            let v = inp.attr("value").map(|s| s.to_string()).unwrap_or_default();
                            fields.push((name.to_string(), v));
                        }
                    }
                }
            }

            if let Some(textareas) = form_sel.try_select("textarea") {
                for ta in textareas.nodes() {
                    if ta.has_attr("disabled") {
                        continue;
                    }
                    if let Some(name) = ta.attr("name") {
                        fields.push((name.to_string(), ta.text().to_string()));
                    }
                }
            }

            if let Some(selects) = form_sel.try_select("select") {
                for sel in selects.nodes() {
                    if sel.has_attr("disabled") {
                        continue;
                    }
                    let Some(name) = sel.attr("name") else {
                        continue;
                    };
                    let mut chosen: Option<String> = None;
                    if let Some(opts) = Selection::from(*sel).try_select("option") {
                        for opt in opts.nodes() {
                            if opt.has_attr("selected") {
                                chosen = Some(
                                    opt.attr("value")
                                        .map(|v| v.to_string())
                                        .unwrap_or_else(|| snapshot::normalize_ws(&opt.text())),
                                );
                                break;
                            }
                        }
                        if chosen.is_none() {
                            if let Some(first_opt) = opts.nodes().first() {
                                chosen = Some(
                                    first_opt
                                        .attr("value")
                                        .map(|v| v.to_string())
                                        .unwrap_or_else(|| snapshot::normalize_ws(&first_opt.text())),
                                );
                            }
                        }
                    }
                    if let Some(val) = chosen.or_else(|| sel.attr("value").map(|v| v.to_string())) {
                        fields.push((name.to_string(), val));
                    }
                }
            }

            if let Some((k, v)) = submitter {
                if !k.is_empty() {
                    fields.push((k, v));
                }
            }

            (action_url, method, fields)
        };

        let report = if method == "POST" {
            let resp = self.net.post_form(&target_url, &fields)?;
            let html = normalize_response_to_html(&resp.url, &resp.content_type, &resp.body);
            self.apply_loaded_page(
                tid,
                &resp.url,
                resp.status,
                &html,
                resp.elapsed_ms,
                resp.bytes_read,
                self.config.enable_js_on_load,
                true,
                0,
            )?
        } else {
            let mut parsed = Url::parse(&target_url)
                .map_err(|e| format!("Invalid form action URL '{target_url}': {e}"))?;
            {
                let mut pairs = parsed.query_pairs_mut();
                pairs.clear();
                for (k, v) in &fields {
                    pairs.append_pair(k, v);
                }
            }
            self.open_url(Some(tid), parsed.as_str(), None)?
        };

        Ok(ActionReport {
            tab_id: tid.to_string(),
            action: action_name.to_string(),
            target: target_label.to_string(),
            navigated: true,
            snapshot: report.snapshot,
            console: report.console,
            js_error: report.js_error,
            memory: report.memory,
        })
    }

    pub fn eval_js(&mut self, tab_id: Option<&str>, script: &str) -> Result<EvalReport, String> {
        let tid = self.resolve_tab_id(tab_id)?;
        let (mut doc_clone, page_url, mut session_storage) = {
            let t = self.tab_mut(&tid)?;
            (
                t.doc.clone(),
                t.url.clone(),
                std::mem::take(&mut t.session_storage),
            )
        };

        let origin = origin_key(&page_url);
        let mut local_storage = self.local_storage.remove(&origin).unwrap_or_default();

        let outcome = js::eval_in_page(
            script,
            &mut doc_clone,
            &page_url,
            &mut self.net,
            &mut local_storage,
            &mut session_storage,
            &self.config.js,
        );

        self.local_storage.insert(origin, local_storage);

        let max_elements = self.config.default_max_elements;
        {
            let t = self.tab_mut(&tid)?;
            t.doc = doc_clone;
            t.session_storage = session_storage;
            t.console.extend(outcome.console.clone());
            t.last_js_error = outcome.error.clone();
            t.last_js_mem_bytes = outcome.peak_js_mem_bytes;
            let (_snap, ref_map) = snapshot::build_snapshot(
                &t.doc,
                &t.url,
                t.status,
                SnapshotMode::Compact,
                max_elements,
            );
            t.ref_map = ref_map;
        }

        if let Some(ref next_url) = outcome.pending_navigation {
            let _ = self.open_url(Some(&tid), next_url, None)?;
        }

        Ok(EvalReport {
            tab_id: tid,
            value: outcome.value,
            console: outcome.console,
            navigated_to: outcome.pending_navigation,
            js_mem_bytes: outcome.peak_js_mem_bytes,
            elapsed_ms: outcome.elapsed_ms,
            error: outcome.error,
            memory: memory::read_process_memory(),
        })
    }

    pub fn markdown(
        &self,
        tab_id: Option<&str>,
        main_only: bool,
        max_chars: usize,
    ) -> Result<String, String> {
        let tid = self.resolve_tab_id(tab_id)?;
        let t = self.tab(&tid)?;
        Ok(snapshot::extract_markdown(&t.doc, main_only, max_chars))
    }

    pub fn extract(
        &self,
        tab_id: Option<&str>,
        item_selector: &str,
        fields: &[(String, String)],
        limit: usize,
    ) -> Result<Vec<JsonValue>, String> {
        let tid = self.resolve_tab_id(tab_id)?;
        let t = self.tab(&tid)?;
        snapshot::extract_structured(&t.doc, item_selector, fields, limit)
    }

    pub fn back(&mut self, tab_id: Option<&str>) -> Result<PageReport, String> {
        let tid = self.resolve_tab_id(tab_id)?;
        let entry = {
            let t = self.tab_mut(&tid)?;
            t.history
                .pop()
                .ok_or_else(|| format!("Tab '{tid}' has no back history"))?
        };
        self.apply_loaded_page(
            &tid,
            &entry.url,
            entry.status,
            &entry.html,
            0,
            entry.html.len(),
            false,
            false,
            0,
        )
    }

    pub fn compact(&mut self, trim_os: bool) -> MemoryReport {
        for t in self.tabs.values_mut() {
            t.history.clear();
            t.console.clear();
            t.last_js_error = None;
        }
        if trim_os {
            memory::trim_working_set();
        }
        self.memory_report()
    }

    pub fn memory_report(&self) -> MemoryReport {
        let total_dom_nodes: usize = self.tabs.values().map(|t| t.doc.tree.len()).sum();
        let total_history_entries: usize = self.tabs.values().map(|t| t.history.len()).sum();
        MemoryReport {
            process: memory::read_process_memory(),
            tabs_open: self.tabs.len(),
            total_dom_nodes,
            total_history_entries,
            total_requests: self.net.total_requests,
            blocked_requests: self.net.blocked_requests,
            total_bytes_downloaded: self.net.total_bytes_downloaded,
            cookies_count: self.net.cookies_summary().len(),
            local_storage_origins: self.local_storage.len(),
        }
    }
}

pub fn normalize_input_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return trimmed.to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("localhost")
        || lower.starts_with("127.0.0.1")
        || lower.starts_with("[::1]")
    {
        format!("http://{trimmed}")
    } else {
        format!("https://{trimmed}")
    }
}

fn origin_key(url: &str) -> String {
    if let Ok(u) = Url::parse(url) {
        if let Some(host) = u.host_str() {
            return match u.port() {
                Some(p) => format!("{}://{}:{}", u.scheme(), host, p),
                None => format!("{}://{}", u.scheme(), host),
            };
        }
    }
    "default".to_string()
}

fn resolve_against(base_url: &str, rel: &str) -> String {
    let trimmed = rel.trim();
    if let Ok(base) = Url::parse(base_url) {
        if let Ok(joined) = base.join(trimmed) {
            return joined.to_string();
        }
    }
    trimmed.to_string()
}

fn find_ancestor_form<'a>(node: &NodeRef<'a>) -> Option<NodeRef<'a>> {
    let mut cur = node.parent();
    while let Some(p) = cur {
        if p.node_name()
            .map(|n| n.eq_ignore_ascii_case("form"))
            .unwrap_or(false)
        {
            return Some(p);
        }
        cur = p.parent();
    }
    None
}

fn find_self_or_ancestor_link<'a>(node: &NodeRef<'a>) -> Option<NodeRef<'a>> {
    let mut cur = Some(*node);
    while let Some(n) = cur {
        if n.node_name()
            .map(|name| name.eq_ignore_ascii_case("a"))
            .unwrap_or(false)
            && n.has_attr("href")
        {
            return Some(n);
        }
        cur = n.parent();
    }
    None
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn normalize_response_to_html(url: &str, content_type: &str, body: &str) -> String {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if mime.is_empty() || mime.contains("html") || mime == "application/xhtml+xml" {
        return body.to_string();
    }
    let escaped = escape_html(body);
    let safe_title = escape_html(url);
    format!(
        "<!doctype html><html><head><title>{safe_title}</title></head><body><pre>{escaped}</pre></body></html>"
    )
}
