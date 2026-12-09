use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use dom_query::{Document, NodeId, NodeRef, Selection};
use rquickjs::{CaughtError, Context, Ctx, Function, Runtime, Value};
use serde::{Deserialize, Serialize};
use serde_json::{Value as JsonValue, json};
use url::Url;

use crate::net::NetClient;

const SHIM_JS: &str = include_str!("js_dom_shim.js");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JsConfig {
    pub memory_limit_bytes: usize,
    pub max_stack_bytes: usize,
    pub timeout_ms: u64,
    pub max_inline_scripts: usize,
    pub fetch_limit_bytes: usize,
}

impl Default for JsConfig {
    fn default() -> Self {
        Self {
            memory_limit_bytes: 4 * 1024 * 1024, // 4 MiB hard cap per ephemeral JS execution
            max_stack_bytes: 512 * 1024,         // 512 KiB stack cap
            timeout_ms: 1500,                    // 1.5s interrupt watchdog
            max_inline_scripts: 24,
            fetch_limit_bytes: 512 * 1024,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct JsExecutionOutcome {
    pub value: JsonValue,
    pub console: Vec<String>,
    pub pending_navigation: Option<String>,
    pub peak_js_mem_bytes: i64,
    pub elapsed_ms: u128,
    pub error: Option<String>,
}

struct BridgeState {
    doc: Document,
    page_url: String,
    net: NetClient,
    local_storage: HashMap<String, String>,
    session_storage: HashMap<String, String>,
    console: Vec<String>,
    pending_navigation: Option<String>,
    handle_to_node: Vec<NodeId>,
    node_to_handle: HashMap<NodeId, usize>,
    fetch_limit_bytes: usize,
}

impl BridgeState {
    fn new(
        doc: Document,
        page_url: String,
        net: NetClient,
        local_storage: HashMap<String, String>,
        session_storage: HashMap<String, String>,
        fetch_limit_bytes: usize,
    ) -> Self {
        Self {
            doc,
            page_url,
            net,
            local_storage,
            session_storage,
            console: Vec::new(),
            pending_navigation: None,
            handle_to_node: Vec::new(),
            node_to_handle: HashMap::new(),
            fetch_limit_bytes,
        }
    }

    fn intern(&mut self, id: NodeId) -> usize {
        if let Some(&h) = self.node_to_handle.get(&id) {
            return h;
        }
        self.handle_to_node.push(id);
        let handle = self.handle_to_node.len(); // 1-based handle
        self.node_to_handle.insert(id, handle);
        handle
    }

    fn resolve(&self, handle: usize) -> Result<NodeRef<'_>, String> {
        if handle == 0 {
            return Ok(self.doc.root());
        }
        let node_id = self
            .handle_to_node
            .get(handle - 1)
            .copied()
            .ok_or_else(|| format!("Unknown DOM node handle: {handle}"))?;
        Ok(NodeRef::new(node_id, &self.doc.tree))
    }

    fn storage_map(&mut self, scope: &str) -> &mut HashMap<String, String> {
        if scope == "session" {
            &mut self.session_storage
        } else {
            &mut self.local_storage
        }
    }

    fn resolve_url(&self, raw: &str) -> String {
        if let Ok(base) = Url::parse(&self.page_url) {
            if let Ok(joined) = base.join(raw.trim()) {
                return joined.to_string();
            }
        }
        raw.to_string()
    }

    fn handle_call(&mut self, op: &str, args: &JsonValue) -> Result<JsonValue, String> {
        match op {
            "get_url" => Ok(json!(self.page_url)),
            "navigate" => {
                let raw = args["url"].as_str().unwrap_or("").trim();
                if !raw.is_empty() {
                    self.pending_navigation = Some(self.resolve_url(raw));
                }
                Ok(JsonValue::Null)
            }
            "doc_title_get" => {
                let t = self
                    .doc
                    .try_select("title")
                    .map(|s| s.text().to_string())
                    .unwrap_or_default();
                Ok(json!(t))
            }
            "doc_title_set" => {
                let title = args["title"].as_str().unwrap_or("");
                if let Some(sel) = self.doc.try_select("title") {
                    sel.set_text(title);
                } else if let Some(head) = self.doc.try_select("head") {
                    let t = self.doc.tree.new_element("title");
                    t.set_text(title);
                    if let Some(h) = head.nodes().first() {
                        h.append_child(&t.id);
                    }
                }
                Ok(JsonValue::Null)
            }
            "query_one" => {
                let root_id = args["root_id"].as_u64().unwrap_or(0) as usize;
                let selector = args["selector"].as_str().unwrap_or("");
                if selector.trim().is_empty() {
                    return Ok(json!(0));
                }
                let node_id_opt = if root_id == 0 {
                    self.doc
                        .try_select(selector)
                        .and_then(|s| s.nodes().first().map(|n| n.id))
                } else {
                    let root = self.resolve(root_id)?;
                    Selection::from(root)
                        .try_select(selector)
                        .and_then(|s| s.nodes().first().map(|n| n.id))
                };
                Ok(json!(node_id_opt.map(|id| self.intern(id)).unwrap_or(0)))
            }
            "query_all" => {
                let root_id = args["root_id"].as_u64().unwrap_or(0) as usize;
                let selector = args["selector"].as_str().unwrap_or("");
                if selector.trim().is_empty() {
                    return Ok(json!([]));
                }
                let ids: Vec<NodeId> = if root_id == 0 {
                    self.doc
                        .try_select(selector)
                        .map(|s| s.nodes().iter().map(|n| n.id).collect())
                        .unwrap_or_default()
                } else {
                    let root = self.resolve(root_id)?;
                    Selection::from(root)
                        .try_select(selector)
                        .map(|s| s.nodes().iter().map(|n| n.id).collect())
                        .unwrap_or_default()
                };
                let handles: Vec<usize> = ids.into_iter().map(|id| self.intern(id)).collect();
                Ok(json!(handles))
            }
            "create_element" => {
                let tag = args["tag"].as_str().unwrap_or("div").trim();
                let el = self.doc.tree.new_element(tag);
                let h = self.intern(el.id);
                Ok(json!(h))
            }
            "create_text" => {
                let txt = args["text"].as_str().unwrap_or("");
                let node = self.doc.tree.new_text(txt);
                let h = self.intern(node.id);
                Ok(json!(h))
            }
            "node_info" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let node = self.resolve(id)?;
                let tag = node
                    .node_name()
                    .map(|n| n.to_string())
                    .unwrap_or_default();
                Ok(json!({ "tag": tag }))
            }
            "get_text" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let node = self.resolve(id)?;
                Ok(json!(node.text().to_string()))
            }
            "set_text" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let text = args["text"].as_str().unwrap_or("");
                let node = self.resolve(id)?;
                node.set_text(text);
                Ok(JsonValue::Null)
            }
            "get_html" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let node = self.resolve(id)?;
                Ok(json!(node.inner_html().to_string()))
            }
            "set_html" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let html = args["html"].as_str().unwrap_or("");
                let node = self.resolve(id)?;
                node.set_html(html);
                Ok(JsonValue::Null)
            }
            "get_outer_html" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let node = self.resolve(id)?;
                Ok(json!(node.html().to_string()))
            }
            "get_attr" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let name = args["name"].as_str().unwrap_or("");
                let node = self.resolve(id)?;
                Ok(match node.attr(name) {
                    Some(v) => json!(v.to_string()),
                    None => JsonValue::Null,
                })
            }
            "set_attr" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let name = args["name"].as_str().unwrap_or("");
                let value = args["value"].as_str().unwrap_or("");
                let node = self.resolve(id)?;
                node.set_attr(name, value);
                Ok(JsonValue::Null)
            }
            "remove_attr" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let name = args["name"].as_str().unwrap_or("");
                let node = self.resolve(id)?;
                node.remove_attr(name);
                Ok(JsonValue::Null)
            }
            "has_attr" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let name = args["name"].as_str().unwrap_or("");
                let node = self.resolve(id)?;
                Ok(json!(node.has_attr(name)))
            }
            "append_child" => {
                let parent_h = args["parent_id"].as_u64().unwrap_or(0) as usize;
                let child_h = args["child_id"].as_u64().unwrap_or(0) as usize;
                let parent = self.resolve(parent_h)?;
                let child = self.resolve(child_h)?;
                parent.append_child(&child.id);
                Ok(JsonValue::Null)
            }
            "remove_node" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let node = self.resolve(id)?;
                node.remove_from_parent();
                Ok(JsonValue::Null)
            }
            "parent_id" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let pid_opt = {
                    let node = self.resolve(id)?;
                    node.parent().filter(|p| p.is_element()).map(|p| p.id)
                };
                let handle = pid_opt.map(|pid| self.intern(pid)).unwrap_or(0);
                Ok(json!(handle))
            }
            "children_ids" => {
                let id = args["id"].as_u64().unwrap_or(0) as usize;
                let node = self.resolve(id)?;
                let child_ids: Vec<NodeId> = node
                    .element_children()
                    .into_iter()
                    .map(|c| c.id)
                    .collect();
                let handles: Vec<usize> = child_ids.into_iter().map(|cid| self.intern(cid)).collect();
                Ok(json!(handles))
            }
            "storage_get" => {
                let scope = args["scope"].as_str().unwrap_or("local");
                let key = args["key"].as_str().unwrap_or("");
                let val = self.storage_map(scope).get(key).cloned();
                Ok(match val {
                    Some(v) => json!(v),
                    None => JsonValue::Null,
                })
            }
            "storage_set" => {
                let scope = args["scope"].as_str().unwrap_or("local");
                let key = args["key"].as_str().unwrap_or("").to_string();
                let value = args["value"].as_str().unwrap_or("").to_string();
                self.storage_map(scope).insert(key, value);
                Ok(JsonValue::Null)
            }
            "storage_remove" => {
                let scope = args["scope"].as_str().unwrap_or("local");
                let key = args["key"].as_str().unwrap_or("");
                self.storage_map(scope).remove(key);
                Ok(JsonValue::Null)
            }
            "storage_clear" => {
                let scope = args["scope"].as_str().unwrap_or("local");
                self.storage_map(scope).clear();
                Ok(JsonValue::Null)
            }
            "storage_len" => {
                let scope = args["scope"].as_str().unwrap_or("local");
                Ok(json!(self.storage_map(scope).len()))
            }
            "console_push" => {
                let level = args["level"].as_str().unwrap_or("log");
                let text = args["text"].as_str().unwrap_or("");
                if self.console.len() < 200 {
                    self.console.push(format!("[{level}] {text}"));
                }
                Ok(JsonValue::Null)
            }
            "fetch" => {
                let raw_url = args["url"].as_str().unwrap_or("");
                let resolved = self.resolve_url(raw_url);
                let method = args["method"].as_str().unwrap_or("GET");
                let mut hdrs = Vec::new();
                if let Some(obj) = args["headers"].as_object() {
                    for (k, v) in obj {
                        if let Some(vs) = v.as_str() {
                            hdrs.push((k.clone(), vs.to_string()));
                        }
                    }
                }
                let body = args["body"].as_str();
                let resp = self
                    .net
                    .request_raw(method, &resolved, &hdrs, body, self.fetch_limit_bytes)?;
                Ok(json!({
                    "status": resp.status,
                    "url": resp.url,
                    "headers": resp.headers,
                    "body": resp.body,
                }))
            }
            other => Err(format!("Unknown host call '{other}'")),
        }
    }
}

fn format_qjs_error(ctx: &Ctx<'_>, err: rquickjs::Error) -> String {
    match CaughtError::from_error(ctx, err) {
        CaughtError::Exception(ex) => {
            let msg = ex.message().unwrap_or_else(|| "JS Exception".to_string());
            if let Some(stack) = ex.stack() {
                if !stack.is_empty() {
                    return format!("{msg}\n{stack}");
                }
            }
            msg
        }
        CaughtError::Value(v) => ctx
            .json_stringify(&v)
            .ok()
            .flatten()
            .and_then(|s| s.to_string().ok())
            .unwrap_or_else(|| "JS Error value".to_string()),
        CaughtError::Error(e) => format!("{e}"),
    }
}

fn value_to_json<'js>(ctx: &Ctx<'js>, val: Value<'js>) -> JsonValue {
    if val.is_undefined() || val.is_null() {
        return JsonValue::Null;
    }
    if let Ok(Some(js_str)) = ctx.json_stringify(&val) {
        if let Ok(raw) = js_str.to_string() {
            if let Ok(parsed) = serde_json::from_str::<JsonValue>(&raw) {
                return parsed;
            }
        }
    }
    JsonValue::String(format!("{:?}", val))
}

fn setup_runtime(cfg: &JsConfig, started: Instant) -> Result<(Runtime, Context), String> {
    let rt = Runtime::new().map_err(|e| format!("QuickJS runtime init failed: {e}"))?;
    rt.set_memory_limit(cfg.memory_limit_bytes);
    rt.set_max_stack_size(cfg.max_stack_bytes);
    let timeout = Duration::from_millis(cfg.timeout_ms);
    rt.set_interrupt_handler(Some(Box::new(move || started.elapsed() > timeout)));

    let ctx = Context::full(&rt).map_err(|e| format!("QuickJS context init failed: {e}"))?;
    Ok((rt, ctx))
}

fn run_with_bridge<F>(
    doc: &mut Document,
    page_url: &str,
    net: &mut NetClient,
    local_storage: &mut HashMap<String, String>,
    session_storage: &mut HashMap<String, String>,
    cfg: &JsConfig,
    runner: F,
) -> JsExecutionOutcome
where
    F: for<'js> FnOnce(&Ctx<'js>, &Rc<RefCell<BridgeState>>) -> Result<JsonValue, String>,
{
    let started = Instant::now();
    let (rt, ctx) = match setup_runtime(cfg, started) {
        Ok(pair) => pair,
        Err(e) => {
            return JsExecutionOutcome {
                value: JsonValue::Null,
                console: Vec::new(),
                pending_navigation: None,
                peak_js_mem_bytes: 0,
                elapsed_ms: started.elapsed().as_millis(),
                error: Some(e),
            };
        }
    };

    let owned_doc = std::mem::take(doc);
    let owned_net = std::mem::replace(net, NetClient::placeholder());
    let owned_ls = std::mem::take(local_storage);
    let owned_ss = std::mem::take(session_storage);

    let state = Rc::new(RefCell::new(BridgeState::new(
        owned_doc,
        page_url.to_string(),
        owned_net,
        owned_ls,
        owned_ss,
        cfg.fetch_limit_bytes,
    )));

    let outcome = ctx.with(|ctx| {
        let state_for_fn = Rc::clone(&state);
        let host_fn = Function::new(ctx.clone(), move |op: String, payload: String| -> String {
            let args: JsonValue = serde_json::from_str(&payload).unwrap_or(JsonValue::Null);
            let mut st = state_for_fn.borrow_mut();
            match st.handle_call(&op, &args) {
                Ok(v) => json!({ "ok": v }).to_string(),
                Err(e) => json!({ "__err": e }).to_string(),
            }
        });

        match host_fn {
            Ok(f) => {
                if let Err(e) = ctx.globals().set("__host_call", f) {
                    return Err(format!("Failed to install __host_call: {e}"));
                }
            }
            Err(e) => return Err(format!("Failed to create __host_call: {e}")),
        }

        if let Err(e) = ctx.eval::<(), _>(SHIM_JS) {
            return Err(format!("DOM shim init failed: {}", format_qjs_error(&ctx, e)));
        }

        let val = runner(&ctx, &state)?;
        let _ = ctx.eval::<(), _>("__drainTimers(64);");
        let _ = ctx.drain_jobs();
        Ok(val)
    });

    let mem = rt.memory_usage().memory_used_size;
    let elapsed_ms = started.elapsed().as_millis();
    let (console, pending_navigation) = {
        let mut st = state.borrow_mut();
        *doc = std::mem::take(&mut st.doc);
        *net = std::mem::replace(&mut st.net, NetClient::placeholder());
        *local_storage = std::mem::take(&mut st.local_storage);
        *session_storage = std::mem::take(&mut st.session_storage);
        (st.console.clone(), st.pending_navigation.clone())
    };

    match outcome {
        Ok(value) => JsExecutionOutcome {
            value,
            console,
            pending_navigation,
            peak_js_mem_bytes: mem,
            elapsed_ms,
            error: None,
        },
        Err(err) => JsExecutionOutcome {
            value: JsonValue::Null,
            console,
            pending_navigation,
            peak_js_mem_bytes: mem,
            elapsed_ms,
            error: Some(err),
        },
    }
}

/// Executes inline `<script>` blocks in document order inside an ephemeral sandboxed QuickJS VM,
/// then dispatches `DOMContentLoaded` and `load`, drains timers/microtasks, and drops the VM.
pub fn run_page_scripts(
    doc: &mut Document,
    page_url: &str,
    net: &mut NetClient,
    local_storage: &mut HashMap<String, String>,
    session_storage: &mut HashMap<String, String>,
    cfg: &JsConfig,
) -> JsExecutionOutcome {
    let scripts: Vec<String> = doc
        .try_select("script")
        .map(|sel| {
            sel.nodes()
                .iter()
                .filter(|n| {
                    if n.has_attr("src") {
                        return false;
                    }
                    match n.attr("type") {
                        None => true,
                        Some(t) => {
                            let tl = t.trim().to_ascii_lowercase();
                            tl.is_empty()
                                || tl == "text/javascript"
                                || tl == "application/javascript"
                                || tl == "module"
                        }
                    }
                })
                .map(|n| n.text().to_string())
                .filter(|code| !code.trim().is_empty())
                .take(cfg.max_inline_scripts)
                .collect()
        })
        .unwrap_or_default();

    if scripts.is_empty() {
        return JsExecutionOutcome {
            value: JsonValue::Null,
            console: Vec::new(),
            pending_navigation: None,
            peak_js_mem_bytes: 0,
            elapsed_ms: 0,
            error: None,
        };
    }

    run_with_bridge(
        doc,
        page_url,
        net,
        local_storage,
        session_storage,
        cfg,
        |ctx, _state| {
            for (idx, code) in scripts.iter().enumerate() {
                if let Err(e) = ctx.eval::<(), _>(code.as_bytes()) {
                    return Err(format!(
                        "Inline <script> #{idx} error: {}",
                        format_qjs_error(ctx, e)
                    ));
                }
            }
            let _ = ctx.eval::<(), _>(
                "document.dispatchEvent(new Event('DOMContentLoaded')); window.dispatchEvent(new Event('load'));",
            );
            Ok(json!({ "scripts_executed": scripts.len() }))
        },
    )
}

/// Evaluates arbitrary JS inside the live DOM context, returning JSON-serialized value, then drops the VM.
pub fn eval_in_page(
    script: &str,
    doc: &mut Document,
    page_url: &str,
    net: &mut NetClient,
    local_storage: &mut HashMap<String, String>,
    session_storage: &mut HashMap<String, String>,
    cfg: &JsConfig,
) -> JsExecutionOutcome {
    run_with_bridge(
        doc,
        page_url,
        net,
        local_storage,
        session_storage,
        cfg,
        |ctx, _state| match ctx.eval::<Value<'_>, _>(script.as_bytes()) {
            Ok(v) => Ok(value_to_json(ctx, v)),
            Err(e) => Err(format_qjs_error(ctx, e)),
        },
    )
}

/// Executes an element's inline `onclick` handler with `this` bound to the clicked element.
/// Returns `(should_continue_default_action, JsExecutionOutcome)`.
pub fn run_inline_handler(
    node_id: NodeId,
    handler_code: &str,
    event_type: &str,
    doc: &mut Document,
    page_url: &str,
    net: &mut NetClient,
    local_storage: &mut HashMap<String, String>,
    session_storage: &mut HashMap<String, String>,
    cfg: &JsConfig,
) -> (bool, JsExecutionOutcome) {
    let mut default_allowed = true;
    let outcome = run_with_bridge(
        doc,
        page_url,
        net,
        local_storage,
        session_storage,
        cfg,
        |ctx, state| {
            let handle = state.borrow_mut().intern(node_id);
            let runner_js = format!(
                r#"(function() {{
                    const el = __wrapNode({handle});
                    const evt = new Event({evt_json}, {{ bubbles: true, cancelable: true }});
                    evt.target = el;
                    evt.currentTarget = el;
                    const fn = new Function("event", {code_json});
                    const ret = fn.call(el, evt);
                    return !(ret === false || evt.defaultPrevented);
                }})()"#,
                handle = handle,
                evt_json = serde_json::to_string(event_type).unwrap_or_else(|_| "\"click\"".into()),
                code_json = serde_json::to_string(handler_code).unwrap_or_else(|_| "\"\"".into()),
            );
            match ctx.eval::<Value<'_>, _>(runner_js.as_bytes()) {
                Ok(v) => {
                    let j = value_to_json(ctx, v);
                    if let Some(b) = j.as_bool() {
                        default_allowed = b;
                    }
                    Ok(j)
                }
                Err(e) => Err(format_qjs_error(ctx, e)),
            }
        },
    );
    (default_allowed, outcome)
}
