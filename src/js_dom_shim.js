(function (global) {
  function host(op, args) {
    const raw = __host_call(op, JSON.stringify(args || {}));
    const parsed = JSON.parse(raw);
    if (parsed && parsed.__err) {
      throw new Error(parsed.__err);
    }
    return parsed ? parsed.ok : null;
  }

  const __nodes = new Map();
  const __docListeners = new Map();
  const __winListeners = new Map();

  function wrapNode(id) {
    if (!id || id <= 0) return null;
    let el = __nodes.get(id);
    if (!el) {
      el = new Element(id);
      __nodes.set(id, el);
    }
    return el;
  }

  class Event {
    constructor(type, opts) {
      this.type = String(type);
      this.bubbles = !!(opts && opts.bubbles);
      this.cancelable = opts && opts.cancelable !== undefined ? !!opts.cancelable : true;
      this.defaultPrevented = false;
      this.cancelBubble = false;
      this.target = null;
      this.currentTarget = null;
      this.detail = opts && opts.detail !== undefined ? opts.detail : null;
    }
    preventDefault() {
      if (this.cancelable) this.defaultPrevented = true;
    }
    stopPropagation() {
      this.cancelBubble = true;
    }
  }
  class CustomEvent extends Event {}

  function createClassList(el) {
    function getClasses() {
      const cls = el.getAttribute("class") || "";
      return cls.split(/\s+/).filter(Boolean);
    }
    return {
      contains(c) { return getClasses().includes(c); },
      add(...cs) {
        const list = getClasses();
        for (const c of cs) { if (c && !list.includes(c)) list.push(c); }
        el.setAttribute("class", list.join(" "));
      },
      remove(...cs) {
        const list = getClasses().filter(x => !cs.includes(x));
        el.setAttribute("class", list.join(" "));
      },
      toggle(c, force) {
        const has = this.contains(c);
        if (force === true || (!has && force === undefined)) { this.add(c); return true; }
        this.remove(c);
        return false;
      },
      toString() { return el.getAttribute("class") || ""; }
    };
  }

  function createDataset(el) {
    return new Proxy({}, {
      get(_, prop) {
        if (typeof prop !== "string") return undefined;
        const attr = "data-" + prop.replace(/[A-Z]/g, m => "-" + m.toLowerCase());
        const v = el.getAttribute(attr);
        return v === null ? undefined : v;
      },
      set(_, prop, value) {
        if (typeof prop !== "string") return false;
        const attr = "data-" + prop.replace(/[A-Z]/g, m => "-" + m.toLowerCase());
        el.setAttribute(attr, String(value));
        return true;
      }
    });
  }

  function createStyleProxy(el) {
    return new Proxy({}, {
      get(_, prop) {
        if (prop === "cssText") return el.getAttribute("style") || "";
        const raw = el.getAttribute("style") || "";
        const key = String(prop).replace(/[A-Z]/g, m => "-" + m.toLowerCase());
        for (const part of raw.split(";")) {
          const idx = part.indexOf(":");
          if (idx > 0 && part.slice(0, idx).trim().toLowerCase() === key) {
            return part.slice(idx + 1).trim();
          }
        }
        return "";
      },
      set(_, prop, val) {
        if (prop === "cssText") { el.setAttribute("style", String(val)); return true; }
        const key = String(prop).replace(/[A-Z]/g, m => "-" + m.toLowerCase());
        const map = new Map();
        const raw = el.getAttribute("style") || "";
        for (const part of raw.split(";")) {
          const idx = part.indexOf(":");
          if (idx > 0) {
            map.set(part.slice(0, idx).trim().toLowerCase(), part.slice(idx + 1).trim());
          }
        }
        if (val === "" || val === null || val === undefined) map.delete(key);
        else map.set(key, String(val));
        const out = Array.from(map.entries()).map(([k, v]) => `${k}: ${v}`).join("; ");
        el.setAttribute("style", out);
        return true;
      }
    });
  }

  class Element {
    constructor(id) {
      this.__id = id;
      this.__listeners = new Map();
      this._style = null;
      this._dataset = null;
      this._classList = null;
    }
    get tagName() { return (host("node_info", { id: this.__id }).tag || "").toUpperCase(); }
    get nodeName() { return this.tagName; }
    get id() { return this.getAttribute("id") || ""; }
    set id(v) { this.setAttribute("id", String(v)); }
    get className() { return this.getAttribute("class") || ""; }
    set className(v) { this.setAttribute("class", String(v)); }
    get classList() { return this._classList || (this._classList = createClassList(this)); }
    get dataset() { return this._dataset || (this._dataset = createDataset(this)); }
    get style() { return this._style || (this._style = createStyleProxy(this)); }
    get textContent() { return host("get_text", { id: this.__id }); }
    set textContent(v) { host("set_text", { id: this.__id, text: v == null ? "" : String(v) }); }
    get innerText() { return this.textContent; }
    set innerText(v) { this.textContent = v; }
    get innerHTML() { return host("get_html", { id: this.__id }); }
    set innerHTML(v) { host("set_html", { id: this.__id, html: v == null ? "" : String(v) }); }
    get outerHTML() { return host("get_outer_html", { id: this.__id }); }
    get value() {
      if (this.tagName === "TEXTAREA") return this.textContent;
      const v = this.getAttribute("value");
      return v === null ? "" : v;
    }
    set value(v) {
      const s = v == null ? "" : String(v);
      if (this.tagName === "TEXTAREA") this.textContent = s;
      else this.setAttribute("value", s);
    }
    get checked() { return this.hasAttribute("checked"); }
    set checked(v) {
      if (v) this.setAttribute("checked", "");
      else this.removeAttribute("checked");
    }
    get disabled() { return this.hasAttribute("disabled"); }
    set disabled(v) {
      if (v) this.setAttribute("disabled", "");
      else this.removeAttribute("disabled");
    }
    get href() { return this.getAttribute("href") || ""; }
    set href(v) { this.setAttribute("href", String(v)); }
    get src() { return this.getAttribute("src") || ""; }
    set src(v) { this.setAttribute("src", String(v)); }
    get name() { return this.getAttribute("name") || ""; }
    set name(v) { this.setAttribute("name", String(v)); }
    get type() { return this.getAttribute("type") || ""; }
    set type(v) { this.setAttribute("type", String(v)); }
    get parentElement() { return wrapNode(host("parent_id", { id: this.__id })); }
    get parentNode() { return this.parentElement; }
    get children() { return host("children_ids", { id: this.__id }).map(wrapNode).filter(Boolean); }
    getAttribute(name) { return host("get_attr", { id: this.__id, name: String(name) }); }
    setAttribute(name, val) { host("set_attr", { id: this.__id, name: String(name), value: String(val) }); }
    removeAttribute(name) { host("remove_attr", { id: this.__id, name: String(name) }); }
    hasAttribute(name) { return !!host("has_attr", { id: this.__id, name: String(name) }); }
    querySelector(sel) { return wrapNode(host("query_one", { root_id: this.__id, selector: String(sel) })); }
    querySelectorAll(sel) { return host("query_all", { root_id: this.__id, selector: String(sel) }).map(wrapNode).filter(Boolean); }
    appendChild(child) {
      if (child && child.__id) host("append_child", { parent_id: this.__id, child_id: child.__id });
      return child;
    }
    remove() { host("remove_node", { id: this.__id }); }
    addEventListener(type, fn) {
      if (typeof fn !== "function") return;
      const list = this.__listeners.get(type) || [];
      if (!list.includes(fn)) list.push(fn);
      this.__listeners.set(type, list);
    }
    removeEventListener(type, fn) {
      const list = this.__listeners.get(type);
      if (list) this.__listeners.set(type, list.filter(f => f !== fn));
    }
    dispatchEvent(evt) {
      if (!(evt instanceof Event)) evt = new Event(String(evt));
      evt.target = evt.target || this;
      let cur = this;
      while (cur) {
        evt.currentTarget = cur;
        const list = cur.__listeners.get(evt.type) || [];
        for (const fn of list.slice()) {
          fn.call(cur, evt);
        }
        if (evt.type === "click") {
          const inline = cur.getAttribute && cur.getAttribute("onclick");
          if (inline) {
            const ret = new Function("event", inline).call(cur, evt);
            if (ret === false) evt.preventDefault();
          }
        }
        if (!evt.bubbles || evt.cancelBubble) break;
        cur = cur.parentElement;
      }
      return !evt.defaultPrevented;
    }
    click() {
      const evt = new Event("click", { bubbles: true, cancelable: true });
      const ok = this.dispatchEvent(evt);
      if (ok && this.tagName === "A" && this.href) {
        host("navigate", { url: this.href });
      }
    }
    focus() {}
    blur() {}
  }

  const __initialUrl = host("get_url", {});
  function parseLocation(urlStr) {
    const m = String(urlStr).match(/^([a-zA-Z][a-zA-Z0-9+.-]*:)\/\/([^\/?#]*)([^?#]*)(\?[^#]*)?(#.*)?$/);
    if (!m) {
      return { protocol: "http:", host: "", hostname: "", port: "", pathname: "/", search: "", hash: "", origin: "" };
    }
    const protocol = m[1];
    const hostPart = m[2];
    const colon = hostPart.indexOf(":");
    const hostname = colon >= 0 ? hostPart.slice(0, colon) : hostPart;
    const port = colon >= 0 ? hostPart.slice(colon + 1) : "";
    return {
      protocol,
      host: hostPart,
      hostname,
      port,
      pathname: m[3] || "/",
      search: m[4] || "",
      hash: m[5] || "",
      origin: `${protocol}//${hostPart}`,
    };
  }
  let __loc = parseLocation(__initialUrl);

  const locationObj = {
    get href() { return host("get_url", {}); },
    set href(u) { host("navigate", { url: String(u) }); },
    get origin() { return __loc.origin; },
    get protocol() { return __loc.protocol; },
    get host() { return __loc.host; },
    get hostname() { return __loc.hostname; },
    get port() { return __loc.port; },
    get pathname() { return __loc.pathname; },
    get search() { return __loc.search; },
    get hash() { return __loc.hash; },
    assign(u) { host("navigate", { url: String(u) }); },
    replace(u) { host("navigate", { url: String(u) }); },
    toString() { return this.href; }
  };

  function makeStorage(scope) {
    return {
      getItem(k) { return host("storage_get", { scope, key: String(k) }); },
      setItem(k, v) { host("storage_set", { scope, key: String(k), value: String(v) }); },
      removeItem(k) { host("storage_remove", { scope, key: String(k) }); },
      clear() { host("storage_clear", { scope }); },
      get length() { return host("storage_len", { scope }); },
    };
  }

  const documentObj = {
    readyState: "complete",
    get title() { return host("doc_title_get", {}); },
    set title(v) { host("doc_title_set", { title: String(v) }); },
    get URL() { return locationObj.href; },
    get documentURI() { return locationObj.href; },
    get location() { return locationObj; },
    set location(u) { locationObj.href = u; },
    get documentElement() { return wrapNode(host("query_one", { root_id: 0, selector: "html" })); },
    get head() { return wrapNode(host("query_one", { root_id: 0, selector: "head" })); },
    get body() { return wrapNode(host("query_one", { root_id: 0, selector: "body" })); },
    querySelector(sel) { return wrapNode(host("query_one", { root_id: 0, selector: String(sel) })); },
    querySelectorAll(sel) { return host("query_all", { root_id: 0, selector: String(sel) }).map(wrapNode).filter(Boolean); },
    getElementById(id) { return this.querySelector("#" + String(id).replace(/([^\w-])/g, "\\$1")); },
    getElementsByTagName(tag) { return this.querySelectorAll(String(tag)); },
    getElementsByClassName(cls) {
      const parts = String(cls).trim().split(/\s+/).filter(Boolean).map(c => "." + c).join("");
      return parts ? this.querySelectorAll(parts) : [];
    },
    createElement(tag) { return wrapNode(host("create_element", { tag: String(tag) })); },
    createTextNode(txt) { return wrapNode(host("create_text", { text: String(txt) })); },
    addEventListener(type, fn) {
      if (typeof fn !== "function") return;
      const list = __docListeners.get(type) || [];
      list.push(fn);
      __docListeners.set(type, list);
    },
    removeEventListener(type, fn) {
      const list = __docListeners.get(type) || [];
      __docListeners.set(type, list.filter(f => f !== fn));
    },
    dispatchEvent(evt) {
      if (!(evt instanceof Event)) evt = new Event(String(evt));
      evt.target = evt.target || documentObj;
      evt.currentTarget = documentObj;
      const list = __docListeners.get(evt.type) || [];
      for (const fn of list.slice()) fn.call(documentObj, evt);
      return !evt.defaultPrevented;
    }
  };

  function fmtConsole(args) {
    return Array.from(args).map(a => {
      if (a === null) return "null";
      if (a === undefined) return "undefined";
      if (typeof a === "object") {
        try { return JSON.stringify(a); } catch (_) { return String(a); }
      }
      return String(a);
    }).join(" ");
  }

  const consoleObj = {
    log(...a) { host("console_push", { level: "log", text: fmtConsole(a) }); },
    info(...a) { host("console_push", { level: "info", text: fmtConsole(a) }); },
    warn(...a) { host("console_push", { level: "warn", text: fmtConsole(a) }); },
    error(...a) { host("console_push", { level: "error", text: fmtConsole(a) }); },
    debug(...a) { host("console_push", { level: "debug", text: fmtConsole(a) }); },
  };

  let __timerSeq = 1;
  const __timers = [];
  function setTimeout(fn, _delay, ...args) {
    const id = __timerSeq++;
    __timers.push({ id, fn, args, cancelled: false });
    return id;
  }
  function clearTimeout(id) {
    for (const t of __timers) { if (t.id === id) t.cancelled = true; }
  }
  function queueMicrotask(fn) {
    Promise.resolve().then(fn);
  }
  function __drainTimers(maxRuns) {
    let runs = 0;
    while (__timers.length > 0 && runs < (maxRuns || 64)) {
      const t = __timers.shift();
      if (!t.cancelled && typeof t.fn === "function") {
        runs++;
        t.fn(...t.args);
      }
    }
  }

  function fetch(url, opts) {
    return new Promise((resolve, reject) => {
      try {
        const res = host("fetch", {
          url: String(url),
          method: (opts && opts.method) || "GET",
          headers: (opts && opts.headers) || {},
          body: opts && opts.body !== undefined ? String(opts.body) : null,
        });
        resolve({
          status: res.status,
          ok: res.status >= 200 && res.status < 300,
          url: res.url,
          headers: res.headers || {},
          text() { return Promise.resolve(res.body); },
          json() { return Promise.resolve(JSON.parse(res.body)); },
        });
      } catch (e) {
        reject(e);
      }
    });
  }

  global.window = global;
  global.self = global;
  global.globalThis = global;
  global.Element = Element;
  global.HTMLElement = Element;
  global.Event = Event;
  global.CustomEvent = CustomEvent;
  global.document = documentObj;
  global.location = locationObj;
  global.console = consoleObj;
  global.localStorage = makeStorage("local");
  global.sessionStorage = makeStorage("session");
  global.navigator = { userAgent: "NanoBrowse/0.1 (AI-Agent)", language: "en-US" };
  global.setTimeout = setTimeout;
  global.clearTimeout = clearTimeout;
  global.setInterval = setTimeout;
  global.clearInterval = clearTimeout;
  global.queueMicrotask = queueMicrotask;
  global.fetch = fetch;
  global.alert = (msg) => consoleObj.info("[alert]", msg);
  global.confirm = () => true;
  global.prompt = (_msg, def) => def || "";
  global.addEventListener = (type, fn) => {
    if (typeof fn !== "function") return;
    const list = __winListeners.get(type) || [];
    list.push(fn);
    __winListeners.set(type, list);
  };
  global.removeEventListener = (type, fn) => {
    const list = __winListeners.get(type) || [];
    __winListeners.set(type, list.filter(f => f !== fn));
  };
  global.dispatchEvent = (evt) => {
    if (!(evt instanceof Event)) evt = new Event(String(evt));
    evt.target = global;
    evt.currentTarget = global;
    const list = __winListeners.get(evt.type) || [];
    for (const fn of list.slice()) fn.call(global, evt);
    return !evt.defaultPrevented;
  };
  global.__wrapNode = wrapNode;
  global.__drainTimers = __drainTimers;
})(globalThis);
