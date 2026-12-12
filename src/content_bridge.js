(function () {
  if (window.__nb_installed) return;
  window.__nb_installed = true;

  let _bfRestored = false;
  const _bfIpcQueue = [];
  window.__nbDrainIpc = () => _bfIpcQueue.splice(0);
  window.addEventListener('pageshow', (e) => {
    if (e.persisted) _bfRestored = true;
  }, true);

  function post(obj) {
    const raw = JSON.stringify(obj);
    if (!_bfRestored) {
      try {
        if (window.ipc && typeof window.ipc.postMessage === 'function') {
          window.ipc.postMessage(raw);
          return;
        }
      } catch (_) {}
    }
    _bfIpcQueue.push(raw);
    if (document.title !== '__nb_ipc_wake__') {
      window.__nbRealTitle = document.title;
      document.title = '__nb_ipc_wake__';
    }
  }

  const _consoleLogs = [];
  const _networkLog = [];
  const MAX_BUF_LOG = 80;
  function _pushBuf(arr, item) {
    arr.push(item);
    if (arr.length > MAX_BUF_LOG) arr.shift();
  }
  const _cwsMeta = Object.create(null);
  const _cwsWaiters = Object.create(null);
  const _cwsInstalled = new Set();

  function _cwsCleanTitleName() {
    return String(document.title || '')
      .replace(/\s*[-–|]\s*Chrome Web Store.*$/i, '')
      .replace(/\s*[-–|]\s*Cửa hàng Chrome trực tuyến.*$/i, '')
      .trim();
  }

  function _cwsReply(cb, ok, val, errMsg) {
    if (typeof cb === 'function') {
      setTimeout(() => {
        if (!ok && window.chrome && window.chrome.runtime) {
          try {
            Object.defineProperty(window.chrome.runtime, 'lastError', {
              value: { message: errMsg || 'Install error' },
              configurable: true,
            });
            cb();
            delete window.chrome.runtime.lastError;
            return;
          } catch (_) {}
        }
        cb(val);
      }, 0);
      return undefined;
    }
    return ok ? Promise.resolve(val) : Promise.reject(new Error(errMsg || 'Install error'));
  }

  function _cwsAssign(obj, key, fn) {
    try {
      obj[key] = fn;
      if (obj[key] === fn) return;
    } catch (_) {}
    try {
      Object.defineProperty(obj, key, {
        value: fn,
        writable: true,
        configurable: true,
      });
    } catch (_) {}
  }

  function _installCwsWebstoreShim() {
    try {
      const host = String(location.hostname || '').toLowerCase();
      const isCws =
        host === 'chromewebstore.google.com' ||
        (host === 'chrome.google.com' && String(location.pathname || '').startsWith('/webstore'));
      if (!isCws) return;
      const wsp = window.chrome && window.chrome.webstorePrivate;
      if (!wsp || wsp.__nbShimmed) return;
      try {
        Object.defineProperty(wsp, '__nbShimmed', { value: true, configurable: true });
      } catch (_) {
        wsp.__nbShimmed = true;
      }

      const origGetStatus =
        typeof wsp.getExtensionStatus === 'function' ? wsp.getExtensionStatus.bind(wsp) : null;

      _cwsAssign(wsp, 'beginInstallWithManifest3', function (details, maybeCb) {
        const id = String((details && details.id) || '').trim().toLowerCase();
        if (!/^[a-p]{32}$/.test(id)) {
          return _cwsReply(maybeCb, true, 'invalid_id', '');
        }
        let name = String((details && details.localizedName) || '').trim();
        if (!name && details && typeof details.manifest === 'string') {
          try {
            const parsed = JSON.parse(details.manifest);
            if (parsed && typeof parsed.name === 'string' && !parsed.name.startsWith('__MSG_')) {
              name = parsed.name.trim();
            }
          } catch (_) {}
        }
        if (!name) name = _cwsCleanTitleName();
        _cwsMeta[id] = { id, name };
        return _cwsReply(maybeCb, true, '', '');
      });

      const startCwsInstall = function (expectedId, ...rest) {
        const id = String(expectedId || '').trim().toLowerCase();
        const cb = typeof rest[rest.length - 1] === 'function' ? rest[rest.length - 1] : null;
        if (!/^[a-p]{32}$/.test(id)) {
          return _cwsReply(cb, false, undefined, 'invalid_id');
        }
        const meta = _cwsMeta[id];
        const name = (meta && meta.name) || _cwsCleanTitleName();
        if (cb) {
          const list = _cwsWaiters[id] || (_cwsWaiters[id] = []);
          list.push((ok, err) => _cwsReply(cb, ok, undefined, err));
          post({ cmd: 'cws_install', id, name });
          return undefined;
        }
        return new Promise((resolve, reject) => {
          const list = _cwsWaiters[id] || (_cwsWaiters[id] = []);
          list.push((ok, err) => (ok ? resolve(undefined) : reject(new Error(err || 'Install error'))));
          post({ cmd: 'cws_install', id, name });
        });
      };

      _cwsAssign(wsp, 'completeInstall', startCwsInstall);
      _cwsAssign(wsp, 'completeInstallWithCV', startCwsInstall);
      _cwsAssign(wsp, 'install', startCwsInstall);
      _cwsAssign(wsp, 'getExtensionStatus', function (id, ...rest) {
        const key = String(id || '').trim().toLowerCase();
        const cb = typeof rest[rest.length - 1] === 'function' ? rest[rest.length - 1] : null;
        if (_cwsInstalled.has(key)) {
          return _cwsReply(cb, true, 'enabled', '');
        }
        if (origGetStatus) {
          return origGetStatus(id, ...rest);
        }
        return _cwsReply(cb, true, 'installable', '');
      });
    } catch (_) {}
  }

  let _nbTtPolicy = undefined;
  function _getTtPolicy() {
    if (_nbTtPolicy !== undefined) return _nbTtPolicy;
    _nbTtPolicy = null;
    try {
      const tt = window.trustedTypes;
      if (tt && typeof tt.createPolicy === 'function') {
        for (const name of ['nb#ui', 'dompurify', 'default']) {
          try {
            _nbTtPolicy = tt.createPolicy(name, { createHTML: (s) => String(s) });
            if (_nbTtPolicy) break;
          } catch (_) {}
        }
      }
    } catch (_) {}
    return _nbTtPolicy;
  }
  const _SVG_NS = 'http://www.w3.org/2000/svg';
  const _SVG_TAGS = new Set([
    'svg', 'g', 'path', 'circle', 'rect', 'line', 'polyline', 'polygon',
    'ellipse', 'defs', 'lineargradient', 'radialgradient', 'stop', 'clippath',
  ]);
  const _SVG_TAG_CASE = {
    lineargradient: 'linearGradient',
    radialgradient: 'radialGradient',
    clippath: 'clipPath',
  };
  function _buildSvgDom(raw) {
    const s = String(raw || '').trim();
    if (!s.startsWith('<svg')) return null;
    try {
      const tokenRe = /<\/?([a-zA-Z][\w-]*)([^>]*?)(\/?)>/g;
      const attrRe = /([a-zA-Z_:][\w:.-]*)\s*=\s*(?:"([^"]*)"|'([^']*)')/g;
      const stack = [];
      let root = null;
      let m;
      while ((m = tokenRe.exec(s)) !== null) {
        const isClose = m[0].startsWith('</');
        const lowTag = m[1].toLowerCase();
        if (isClose) {
          if (stack.length > 1) stack.pop();
          continue;
        }
        if (!_SVG_TAGS.has(lowTag)) continue;
        const el = document.createElementNS(_SVG_NS, _SVG_TAG_CASE[lowTag] || lowTag);
        const attrStr = m[2] || '';
        let am;
        attrRe.lastIndex = 0;
        while ((am = attrRe.exec(attrStr)) !== null) {
          const k = am[1];
          if (/^on/i.test(k)) continue;
          const v = am[2] !== undefined ? am[2] : (am[3] || '');
          el.setAttribute(k, v);
        }
        if (!root) {
          root = el;
        } else if (stack.length) {
          stack[stack.length - 1].appendChild(el);
        }
        if (m[3] !== '/') stack.push(el);
      }
      return root;
    } catch (_) {
      return null;
    }
  }
  function _setHtml(node, html) {
    if (!node) return;
    const raw = html == null ? '' : String(html);
    if (!raw) {
      while (node.firstChild) node.removeChild(node.firstChild);
      return;
    }
    const trimmed = raw.trim();
    if (trimmed.startsWith('<svg') && window.trustedTypes && !_getTtPolicy()) {
      const svgNode = _buildSvgDom(trimmed);
      if (svgNode) {
        while (node.firstChild) node.removeChild(node.firstChild);
        node.appendChild(svgNode);
        return;
      }
    }
    try {
      const pol = _getTtPolicy();
      node.innerHTML = pol ? pol.createHTML(raw) : raw;
    } catch (_) {
      if (trimmed.startsWith('<svg')) {
        const svgNode = _buildSvgDom(trimmed);
        if (svgNode) {
          while (node.firstChild) node.removeChild(node.firstChild);
          node.appendChild(svgNode);
          return;
        }
      }
      try {
        while (node.firstChild) node.removeChild(node.firstChild);
        const pol = _getTtPolicy();
        const range = document.createRange();
        node.appendChild(range.createContextualFragment(pol ? pol.createHTML(raw) : raw));
      } catch (_2) {}
    }
  }
  try {
    ['log', 'info', 'warn', 'error'].forEach((lvl) => {
      const orig = console[lvl];
      if (typeof orig === 'function') {
        console[lvl] = function (...args) {
          try {
            const msg = args.map((a) => {
              if (typeof a === 'string') return a;
              try { return JSON.stringify(a); } catch (_) { return String(a); }
            }).join(' ').slice(0, 500);
            _pushBuf(_consoleLogs, { ts: Date.now(), level: lvl, text: msg });
          } catch (_) {}
          return orig.apply(this, args);
        };
      }
    });
    window.addEventListener('error', (ev) => {
      _pushBuf(_consoleLogs, {
        ts: Date.now(),
        level: 'pageerror',
        text: String(ev && ev.message ? ev.message : 'Script error').slice(0, 500),
      });
    }, true);
    window.addEventListener('unhandledrejection', (ev) => {
      const r = ev && ev.reason ? (ev.reason.message || String(ev.reason)) : 'Unhandled rejection';
      _pushBuf(_consoleLogs, { ts: Date.now(), level: 'rejection', text: String(r).slice(0, 500) });
    });
  } catch (_) {}
  try {
    const _origFetch = window.fetch;
    if (typeof _origFetch === 'function') {
      window.fetch = function (input, init) {
        const t0 = Date.now();
        const url = typeof input === 'string' ? input : (input && input.url ? input.url : '');
        const method = ((init && init.method) || (input && input.method) || 'GET').toUpperCase();
        return _origFetch.apply(this, arguments).then((res) => {
          _pushBuf(_networkLog, { ts: t0, kind: 'fetch', method, url: String(url).slice(0, 320), status: res ? res.status : 0, ms: Date.now() - t0 });
          return res;
        }, (err) => {
          _pushBuf(_networkLog, { ts: t0, kind: 'fetch', method, url: String(url).slice(0, 320), status: 0, error: String(err || 'error').slice(0, 140), ms: Date.now() - t0 });
          throw err;
        });
      };
    }
    const _xhrOpen = XMLHttpRequest.prototype.open;
    const _xhrSend = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.open = function (m, u) {
      this.__nb_xhr = { method: String(m || 'GET').toUpperCase(), url: String(u || '').slice(0, 320), t0: 0 };
      return _xhrOpen.apply(this, arguments);
    };
    XMLHttpRequest.prototype.send = function () {
      if (this.__nb_xhr) {
        this.__nb_xhr.t0 = Date.now();
        this.addEventListener('loadend', () => {
          const meta = this.__nb_xhr;
          _pushBuf(_networkLog, { ts: meta.t0, kind: 'xhr', method: meta.method, url: meta.url, status: this.status || 0, ms: Date.now() - meta.t0 });
        }, { once: true });
      }
      return _xhrSend.apply(this, arguments);
    };
  } catch (_) {}

  // Layer 2: Anti-Breakage Ad Stubs, Popunder Guard, ABPVN Cosmetic CSS & Smart YouTube Skipper
  const POPUNDER_PATTERNS = [
    'popads.', 'popcash.', 'onclickads.', 'onclkds.', 'adsterra',
    'profitablecpmrate.', 'effectivegatecpm.', 'highperformanceformat.',
    'topcreativeformat.', 'exoclick.', 'exosrv.', 'realsrv.', 'magsrv.',
    'tsyndicate.', 'clickadu.', 'hilltopads.', 'evadav.', 'galaksion.',
    'juicyads.', 'trafficjunky.', 'admaven.', 'ad-maven.', 'bidgear.',
    'monetag.', 'popmyads.', 'doubleclick.net', 'googlesyndication.com',
    'admicro.vn', 'adtima.vn', '/popunder'
  ];

  function isPopunderUrl(rawUrl) {
    if (!rawUrl) return true;
    const s = String(rawUrl).trim().toLowerCase();
    if (!s || s === 'about:blank' || s.startsWith('javascript:')) return true;
    return POPUNDER_PATTERNS.some((p) => s.includes(p));
  }

  try {
    const _origOpen = window.open;
    if (typeof _origOpen === 'function') {
      window.open = function (url, target, features) {
        if (window.__nb_shield !== false && isPopunderUrl(url)) {
          return {
            closed: false,
            focus: function () {},
            blur: function () {},
            close: function () {},
            postMessage: function () {},
            location: { href: String(url || ''), replace: function () {}, assign: function () {} }
          };
        }
        return _origOpen.apply(this, arguments);
      };
    }
  } catch (_) {}

  function installAdBreakageStubs() {
    if (window.__nb_shield === false) return;
    try {
      if (!window.adsbygoogle) {
        window.adsbygoogle = { loaded: true, push: function () {} };
      }
      if (!window.googletag) {
        const pubadsObj = {
          enableSingleRequest: function () {},
          collapseEmptyDivs: function () {},
          setTargeting: function () { return this; },
          refresh: function () {},
          addEventListener: function () {},
          clear: function () {},
          getSlots: function () { return []; }
        };
        const slotObj = {
          addService: function () { return this; },
          setTargeting: function () { return this; },
          defineSizeMapping: function () { return this; }
        };
        window.googletag = {
          cmd: { push: function (fn) { try { if (typeof fn === 'function') fn(); } catch (_) {} } },
          apiReady: true,
          pubadsReady: true,
          pubads: function () { return pubadsObj; },
          companionAds: function () { return { setRefreshUnfilledSlots: function () {} }; },
          enableServices: function () {},
          display: function () {},
          defineSlot: function () { return slotObj; },
          defineOutOfPageSlot: function () { return slotObj; },
          sizeMapping: function () { return { addSize: function () { return this; }, build: function () { return []; } }; },
          destroySlots: function () {}
        };
      }
    } catch (_) {}
  }
  installAdBreakageStubs();

  const COSMETIC_CSS = `
    .adsbygoogle, ins.adsbygoogle, [id^="div-gpt-ad"], [data-ad-slot], [data-ad-client],
    [id^="admzone"], [id^="adm-"], .adm-ads, [id^="adtima"], .adtima-banner,
    [id^="eclick"], [id^="ants_ad"], [id^="novanet"],
    .ad-banner, .banner-ads, .ads-container, .ad-wrapper, .adsbox, .ad-slot,
    #catfish, #float-ads, #float_ads, .catfish-ads, .qc-floating,
    [id*="taboola"], [class*="taboola"], [id*="outbrain"], .OUTBRAIN, [data-widget-id^="M"],
    ytd-ad-slot-renderer, ytd-in-feed-ad-layout-renderer, ytd-banner-promo-renderer,
    ytd-promoted-sparkles-web-renderer, #masthead-ad, #player-ads, ytd-companion-slot-renderer,
    .ytp-ad-overlay-container, .ytp-ad-text-overlay, .ytp-ad-image-overlay,
    ytd-rich-item-renderer:has(ytd-ad-slot-renderer) {
      display: none !important;
      visibility: hidden !important;
      pointer-events: none !important;
    }
  `;

  function applyCosmeticShield(enabled) {
    let st = document.getElementById('__nb_cosmetic_css');
    if (enabled) {
      installAdBreakageStubs();
      if (!st && (document.head || document.documentElement)) {
        st = document.createElement('style');
        st.id = '__nb_cosmetic_css';
        st.textContent = COSMETIC_CSS;
        (document.head || document.documentElement).appendChild(st);
      }
    } else if (st) {
      st.remove();
    }
  }

  let ytWatcherStarted = false;
  let _ytMutedByShield = false;
  function startYouTubeAdSkipper() {
    if (ytWatcherStarted) return;
    if (!location.hostname.includes('youtube.com')) return;
    ytWatcherStarted = true;

    const skip = () => {
      if (window.__nb_shield === false) return;
      const player = document.querySelector('.html5-video-player');
      const video = player ? player.querySelector('video') : null;
      const closeOverlay = document.querySelector('.ytp-ad-overlay-close-button');
      if (closeOverlay) closeOverlay.click();

      const inAd = !!(player && (player.classList.contains('ad-showing') || player.classList.contains('ad-interrupting')));
      if (inAd) {
        const btn = document.querySelector(
          '.ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern'
        );
        if (btn) btn.click();
        if (video) {
          if (!video.muted) {
            video.muted = true;
            _ytMutedByShield = true;
          }
          try { video.playbackRate = 16; } catch (_) {}
          if (isFinite(video.duration) && video.duration > 0.5 && video.currentTime < video.duration - 0.15) {
            try { video.currentTime = video.duration - 0.05; } catch (_) {}
          }
        }
      } else if (video && _ytMutedByShield) {
        video.muted = false;
        _ytMutedByShield = false;
        try {
          if (video.playbackRate > 2) video.playbackRate = 1;
        } catch (_) {}
      }
    };

    const obs = new MutationObserver(skip);
    const target = document.documentElement || document.body;
    if (target) {
      obs.observe(target, { childList: true, subtree: true, attributes: true, attributeFilter: ['class'] });
    }
    setInterval(skip, 180);
  }

  applyCosmeticShield(window.__nb_shield !== false);
  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', () => {
      applyCosmeticShield(window.__nb_shield !== false);
      startYouTubeAdSkipper();
    });
  } else {
    startYouTubeAdSkipper();
  }

  function isVisible(el) {
    if (!el || el.nodeType !== 1) return false;
    const style = window.getComputedStyle(el);
    if (!style || style.display === 'none' || style.visibility === 'hidden' || style.opacity === '0') {
      return false;
    }
    const r = el.getBoundingClientRect();
    return r.width > 1 && r.height > 1;
  }

  function roleOf(el) {
    const tag = el.tagName.toLowerCase();
    const role = (el.getAttribute('role') || '').toLowerCase();
    if (role === 'button' || tag === 'button') return 'button';
    if (role === 'link' || tag === 'a') return 'link';
    if (tag === 'textarea') return 'textarea';
    if (tag === 'select') return 'select';
    if (tag === 'input') {
      const t = (el.getAttribute('type') || 'text').toLowerCase();
      if (t === 'submit' || t === 'button' || t === 'reset' || t === 'image') return 'button';
      return 'input';
    }
    return role || tag;
  }

  function labelOf(el) {
    const raw =
      el.getAttribute('aria-label') ||
      el.getAttribute('title') ||
      el.getAttribute('placeholder') ||
      el.getAttribute('alt') ||
      el.innerText ||
      el.value ||
      '';
    return raw.replace(/\s+/g, ' ').trim().slice(0, 100);
  }

  function clearOverlays() {
    const old = document.getElementById('__nb_overlay_root');
    if (old) old.remove();
  }

  function renderOverlays(items) {
    clearOverlays();
    const root = document.createElement('div');
    root.id = '__nb_overlay_root';
    root.style.cssText = 'position:fixed;inset:0;pointer-events:none;z-index:2147483647;';
    for (const item of items) {
      if (item.top < -20 || item.top > window.innerHeight || item.left < -20 || item.left > window.innerWidth) {
        continue;
      }
      const badge = document.createElement('div');
      badge.textContent = item.ref;
      badge.style.cssText =
        `position:fixed;left:${Math.max(2, item.left)}px;top:${Math.max(2, item.top)}px;` +
        'background:#141417;color:#f4f4f6;font:700 10px/1.2 Consolas,monospace;' +
        'padding:2px 5px;border-radius:4px;box-shadow:0 2px 6px rgba(0,0,0,0.45);' +
        'border:1px solid rgba(255,255,255,0.45);pointer-events:none;';
      root.appendChild(badge);
    }
    (document.documentElement || document.body).appendChild(root);
  }

  function _renderQrSvg(text) {
    // Compact byte-mode QR encoder (Versions 1..6 ECC Level L, up to 134 UTF-8 bytes)
    try {
      const bytes = Array.from(new TextEncoder().encode(String(text || 'https://nanobrowse.local'))).slice(0, 134);
      const VERS = [
        [1, 21, 19, 7],
        [2, 25, 34, 10],
        [3, 29, 55, 15],
        [4, 33, 80, 20],
        [5, 37, 108, 26],
        [6, 41, 136, 18],
      ];
      const spec = VERS.find((v) => bytes.length + 2 <= v[2]) || VERS[5];
      const [ver, size, dataCw, ecLen] = spec;
      const bits = [0, 1, 0, 0];
      const len = bytes.length;
      for (let i = 7; i >= 0; i--) bits.push((len >> i) & 1);
      for (const b of bytes) for (let i = 7; i >= 0; i--) bits.push((b >> i) & 1);
      for (let i = 0; i < 4 && bits.length < dataCw * 8; i++) bits.push(0);
      while (bits.length % 8 !== 0) bits.push(0);
      const padBytes = [0xec, 0x11];
      let pi = 0;
      while (bits.length < dataCw * 8) {
        const pb = padBytes[pi++ % 2];
        for (let i = 7; i >= 0; i--) bits.push((pb >> i) & 1);
      }
      const data = [];
      for (let i = 0; i < dataCw; i++) {
        let b = 0;
        for (let j = 0; j < 8; j++) b = (b << 1) | bits[i * 8 + j];
        data.push(b);
      }
      const GF_EXP = new Uint8Array(512), GF_LOG = new Uint8Array(256);
      let x = 1;
      for (let i = 0; i < 255; i++) {
        GF_EXP[i] = x; GF_LOG[x] = i;
        x <<= 1;
        if (x & 256) x ^= 0x11d;
      }
      for (let i = 255; i < 512; i++) GF_EXP[i] = GF_EXP[i - 255];
      const gfMul = (a, b) => (a === 0 || b === 0) ? 0 : GF_EXP[GF_LOG[a] + GF_LOG[b]];
      const rsGen = (deg) => {
        let g = [1];
        for (let i = 0; i < deg; i++) {
          const ng = new Array(g.length + 1).fill(0);
          for (let j = 0; j < g.length; j++) {
            ng[j] ^= g[j];
            ng[j + 1] ^= gfMul(g[j], GF_EXP[i]);
          }
          g = ng;
        }
        return g;
      };
      const rsEncode = (chunk, ec) => {
        const gen = rsGen(ec);
        const rem = chunk.concat(new Array(ec).fill(0));
        for (let i = 0; i < chunk.length; i++) {
          const coef = rem[i];
          if (coef !== 0) for (let j = 1; j < gen.length; j++) rem[i + j] ^= gfMul(gen[j], coef);
        }
        return rem.slice(chunk.length);
      };
      let blocks;
      if (ver < 6) {
        blocks = [{ d: data, e: rsEncode(data, ecLen) }];
      } else {
        const b1 = data.slice(0, 68), b2 = data.slice(68);
        blocks = [{ d: b1, e: rsEncode(b1, ecLen) }, { d: b2, e: rsEncode(b2, ecLen) }];
      }
      const codewords = [];
      const maxD = Math.max(...blocks.map((b) => b.d.length));
      for (let i = 0; i < maxD; i++) for (const b of blocks) if (i < b.d.length) codewords.push(b.d[i]);
      for (let i = 0; i < ecLen; i++) for (const b of blocks) codewords.push(b.e[i]);
      const stream = [];
      for (const cw of codewords) for (let i = 7; i >= 0; i--) stream.push((cw >> i) & 1);
      while (stream.length < size * size) stream.push(0);

      const m = Array.from({ length: size }, () => new Int8Array(size).fill(-1));
      const res = Array.from({ length: size }, () => new Uint8Array(size));
      const setRes = (r, c, v) => { if (r >= 0 && r < size && c >= 0 && c < size) { m[r][c] = v ? 1 : 0; res[r][c] = 1; } };
      const addFinder = (r0, c0) => {
        for (let r = -1; r <= 7; r++) for (let c = -1; c <= 7; c++) {
          const on = (r >= 0 && r <= 6 && c >= 0 && c <= 6) && (r === 0 || r === 6 || c === 0 || c === 6 || (r >= 2 && r <= 4 && c >= 2 && c <= 4));
          setRes(r0 + r, c0 + c, on);
        }
      };
      addFinder(0, 0); addFinder(0, size - 7); addFinder(size - 7, 0);
      if (ver >= 2) {
        const pos = size - 7;
        for (let r = -2; r <= 2; r++) for (let c = -2; c <= 2; c++) {
          setRes(pos + r, pos + c, Math.max(Math.abs(r), Math.abs(c)) !== 1);
        }
      }
      for (let i = 8; i < size - 8; i++) { setRes(6, i, i % 2 === 0); setRes(i, 6, i % 2 === 0); }
      setRes(4 * ver + 9, 8, 1);
      for (let i = 0; i < 9; i++) { if (m[8][i] === -1) setRes(8, i, 0); if (m[i][8] === -1) setRes(i, 8, 0); }
      for (let i = 0; i < 8; i++) { if (m[8][size - 1 - i] === -1) setRes(8, size - 1 - i, 0); if (i < 7 && m[size - 1 - i][8] === -1) setRes(size - 1 - i, 8, 0); }
      let si = 0, up = true;
      for (let col = size - 1; col > 0; col -= 2) {
        if (col === 6) col--;
        for (let i = 0; i < size; i++) {
          const r = up ? size - 1 - i : i;
          for (let dc = 0; dc < 2; dc++) {
            const c = col - dc;
            if (!res[r][c]) {
              const bit = stream[si++] || 0;
              m[r][c] = ((r + c) % 2 === 0) ? (bit ^ 1) : bit;
            }
          }
        }
        up = !up;
      }
      // Format info for ECC L (01), mask 0 (000) -> BCH + 0x5412 = 0x77c4 (111011111000100)
      const fmt = [1, 1, 1, 0, 1, 1, 1, 1, 1, 0, 0, 0, 1, 0, 0];
      for (let i = 0; i < 15; i++) {
        const b = fmt[i];
        if (i < 6) m[8][i] = b;
        else if (i < 8) m[8][i + 1] = b;
        else m[14 - i][8] = b;
        if (i < 7) m[size - 1 - i][8] = b;
        else m[8][size - 15 + i] = b;
      }
      let rects = '';
      for (let r = 0; r < size; r++) {
        for (let c = 0; c < size; c++) {
          if (m[r][c] === 1) rects += `<rect x="${c + 2}" y="${r + 2}" width="1" height="1"/>`;
        }
      }
      const vb = size + 4;
      return `<svg width="96" height="96" viewBox="0 0 ${vb} ${vb}" xmlns="http://www.w3.org/2000/svg" shape-rendering="crispEdges"><rect width="${vb}" height="${vb}" fill="#ffffff"/><g fill="#111113">${rects}</g></svg>`;
    } catch (_) {
      return '';
    }
  }

  let _lastEditable = null;
  function _isLightMode(mode) {
    const m = mode || window.__nb_theme || 'system';
    return m === 'light' || (m === 'system' && window.matchMedia && window.matchMedia('(prefers-color-scheme: light)').matches);
  }
  function _glassPalette(mode) {
    const acc = window.__nb_accent || '';
    const lightAcc = acc || '#2563eb';
    const darkAcc = acc || '#3b82f6';
    return _isLightMode(mode)
      ? `--bg:rgba(255,255,255,0.97);--bd:rgba(17,20,28,0.11);--ink:#11141c;--muted:#535c6e;--hov:rgba(17,20,28,0.06);--hov-ink:#11141c;--sep:rgba(17,20,28,0.08);--danger:#b91c1c;--danger-bg:rgba(185,28,28,0.10);--accent:${lightAcc};--cta:#11141c;--cta-ink:#ffffff;--sh:0 4px 12px rgba(15,23,42,0.07),0 20px 44px -10px rgba(15,23,42,0.16);`
      : `--bg:rgba(19,23,32,0.96);--bd:rgba(242,244,248,0.13);--ink:#f2f4f8;--muted:#8c94a6;--hov:rgba(255,255,255,0.08);--hov-ink:#ffffff;--sep:rgba(242,244,248,0.08);--danger:#f87171;--danger-bg:rgba(248,113,113,0.14);--accent:${darkAcc};--cta:#f2f4f8;--cta-ink:#0a0c10;--sh:inset 0 1px 0 rgba(255,255,255,0.075),0 18px 48px -8px rgba(0,0,0,0.72);`;
  }

  function _queryAllDeep(selector, root, out, cap) {
    out = out || [];
    cap = cap || 350;
    const base = root || document;
    if (!base || out.length >= cap) return out;
    try {
      const list = base.querySelectorAll(selector);
      for (const el of list) {
        out.push(el);
        if (out.length >= cap) return out;
      }
    } catch (_) {}
    try {
      const all = base.querySelectorAll('*');
      for (const node of all) {
        if (node.shadowRoot) {
          _queryAllDeep(selector, node.shadowRoot, out, cap);
          if (out.length >= cap) return out;
        }
      }
    } catch (_) {}
    return out;
  }

  function _resolveTarget(target, payload) {
    if (payload && typeof payload.x === 'number' && typeof payload.y === 'number') {
      const hit = document.elementFromPoint(payload.x, payload.y);
      if (hit) return hit;
    }
    if (!target) return null;
    const s = String(target).trim();
    if (!s) return null;
    if (/^@e\d+$/i.test(s)) {
      const hit = _queryAllDeep(`[data-nb-ref="${s}"]`, document, [], 1)[0];
      if (hit) return hit;
    }
    if (s.toLowerCase().startsWith('text=')) {
      const needle = s.slice(5).trim().toLowerCase();
      if (needle) {
        const cands = _queryAllDeep('a[href],button,input,textarea,select,[role="button"],[role="tab"],[role="menuitem"],label,span,div', document, [], 400);
        let partial = null;
        for (const el of cands) {
          if (!isVisible(el)) continue;
          const t = (el.innerText || el.textContent || el.value || el.getAttribute('aria-label') || '').replace(/\s+/g, ' ').trim().toLowerCase();
          if (!t) continue;
          if (t === needle) return el;
          if (!partial && t.includes(needle) && t.length <= 160) partial = el;
        }
        if (partial) return partial;
      }
    }
    try {
      const direct = document.querySelector(s);
      if (direct) return direct;
    } catch (_) {}
    return _queryAllDeep(s, document, [], 1)[0] || null;
  }

  let _aiCursorTimer = null;
  function _showAiCursor(x, y, label, enabled) {
    if (enabled === false || window.__nb_ai_cursor === false) return;
    try {
      const rootHost = document.documentElement || document.body;
      if (!rootHost || !isFinite(x) || !isFinite(y)) return;
      let el = document.getElementById('__nb_ai_cursor');
      if (!el) {
        el = document.createElement('div');
        el.id = '__nb_ai_cursor';
        el.style.cssText = 'position:fixed;inset:0;pointer-events:none;z-index:2147483647;';
        const ring = document.createElement('div');
        ring.id = '__nb_ai_ring';
        ring.style.cssText = 'position:fixed;width:24px;height:24px;border-radius:999px;border:2px solid #3b82f6;background:rgba(59,130,246,0.18);transform:translate(-50%,-50%) scale(1);transition:left 140ms ease-out,top 140ms ease-out,opacity 180ms ease;box-shadow:0 0 0 4px rgba(59,130,246,0.16);';
        const lbl = document.createElement('div');
        lbl.id = '__nb_ai_lbl';
        lbl.style.cssText = 'position:fixed;padding:2px 7px;border-radius:6px;background:#111115;color:#f4f4f6;border:1px solid rgba(255,255,255,0.22);font:600 11px/1.3 Consolas,monospace;transform:translate(12px,10px);transition:left 140ms ease-out,top 140ms ease-out;';
        el.appendChild(ring);
        el.appendChild(lbl);
        rootHost.appendChild(el);
      }
      const ring = document.getElementById('__nb_ai_ring');
      const lbl = document.getElementById('__nb_ai_lbl');
      if (ring && lbl) {
        el.style.opacity = '1';
        ring.style.left = Math.round(x) + 'px';
        ring.style.top = Math.round(y) + 'px';
        lbl.style.left = Math.round(x) + 'px';
        lbl.style.top = Math.round(y) + 'px';
        lbl.textContent = label || 'AI';
        clearTimeout(_aiCursorTimer);
        _aiCursorTimer = setTimeout(() => {
          if (el) el.style.opacity = '0';
        }, 950);
      }
    } catch (_) {}
  }

  function _buildRichSnapshot(maxEl) {
    const selector = 'a[href], button, input:not([type="hidden"]), textarea, select, [role="button"], [role="link"], [role="textbox"], [onclick], [tabindex]:not([tabindex="-1"])';
    const nodes = _queryAllDeep(selector, document, [], 500);
    const elems = [];
    const lines = [];
    let idx = 1;
    const cap = maxEl || 120;
    for (const el of nodes) {
      if (idx > cap) break;
      if (!isVisible(el)) continue;
      const ref = '@e' + idx++;
      el.setAttribute('data-nb-ref', ref);
      const role = roleOf(el);
      const lbl = labelOf(el);
      const r = el.getBoundingClientRect();
      const rect = { x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) };
      const href = el.tagName === 'A' ? (el.href || null) : null;
      const val = (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT')
        ? (el.type === 'password' ? '***' : String(el.value || '').slice(0, 80))
        : null;
      const checked = (el.tagName === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio')) ? !!el.checked : null;
      const item = { ref, role, label: lbl, rect };
      if (href) item.href = href;
      if (val !== null && val !== '') item.value = val;
      if (checked !== null) item.checked = checked;
      elems.push(item);
      lines.push(`${ref} [${role}] (${rect.x},${rect.y} ${rect.w}x${rect.h}) ${lbl}${href ? ' -> ' + href : ''}`);
    }
    const headingNodes = document.querySelectorAll('h1,h2,h3,p');
    const textLines = [];
    for (const h of headingNodes) {
      if (!isVisible(h)) continue;
      const t = (h.innerText || '').replace(/\s+/g, ' ').trim();
      if (t) textLines.push(t);
      if (textLines.length >= 25) break;
    }
    const text = `# ${document.title || ''}\nURL: ${location.href}\n\n${textLines.join('\n')}\n\n## Interactive (${elems.length})\n${lines.join('\n')}`;
    return {
      url: location.href,
      title: document.title || '',
      viewport: {
        width: window.innerWidth || 0,
        height: window.innerHeight || 0,
        scrollX: Math.round(window.scrollX || 0),
        scrollY: Math.round(window.scrollY || 0)
      },
      interactive_count: elems.length,
      elements: elems,
      text
    };
  }

  window.__nb = {
    playTabReveal() {
      // Zero-veil instant tab switch (matches native Chrome/Edge 0ms switch with zero flash)
    },

    setShield(enabled) {
      window.__nb_shield = !!enabled;
      applyCosmeticShield(!!enabled);
    },

    setPrefs(p) {
      if (!p) return;
      if (typeof p.shield === 'boolean') {
        window.__nb_shield = p.shield;
        applyCosmeticShield(p.shield);
      }
      if (p.theme) window.__nb_theme = p.theme;
      if (p.lang) window.__nb_lang = p.lang;
      if (p.accent) window.__nb_accent = p.accent;
      if (typeof p.ai_cursor === 'boolean') window.__nb_ai_cursor = p.ai_cursor;
      if (typeof p.selection_bar === 'boolean') {
        window.__nb_selection_bar = p.selection_bar;
        if (!p.selection_bar) {
          const sb = document.getElementById('__nb_sel_bar_host');
          if (sb) sb.remove();
        }
      }
      if (typeof p.video_dl_btn === 'boolean') {
        window.__nb_video_dl_btn = p.video_dl_btn;
        if (!p.video_dl_btn) {
          const vb = document.getElementById('__nb_video_dl_host');
          if (vb) vb.remove();
        }
      }
      if (typeof p.network_boost === 'boolean') {
        window.__nb_network_boost = p.network_boost;
      }
    },

    setTempSomOverlay(on) {
      const old = document.getElementById('__nb_som_root');
      if (old) old.remove();
      if (!on) return { ok: true, count: 0 };
      const snap = _buildRichSnapshot(90);
      const root = document.createElement('div');
      root.id = '__nb_som_root';
      root.style.cssText = 'position:fixed;inset:0;pointer-events:none;z-index:2147483647;';
      let painted = 0;
      const colors = ['#2563eb', '#059669', '#d97706', '#dc2626', '#7c3aed'];
      for (let i = 0; i < snap.elements.length; i++) {
        const it = snap.elements[i];
        const rc = it.rect;
        if (rc.y + rc.h < 0 || rc.y > window.innerHeight || rc.x + rc.w < 0 || rc.x > window.innerWidth) continue;
        const col = colors[i % colors.length];
        const box = document.createElement('div');
        box.style.cssText = `position:fixed;left:${rc.x}px;top:${rc.y}px;width:${rc.w}px;height:${rc.h}px;border:1.5px solid ${col};border-radius:4px;background:rgba(37,99,235,0.06);box-sizing:border-box;`;
        const tag = document.createElement('div');
        tag.textContent = it.ref;
        tag.style.cssText = `position:fixed;left:${Math.max(2, rc.x)}px;top:${Math.max(2, rc.y - 16)}px;background:${col};color:#ffffff;font:700 11px/1.25 Consolas,monospace;padding:1px 5px;border-radius:4px;box-shadow:0 2px 6px rgba(0,0,0,0.45);`;
        root.appendChild(box);
        root.appendChild(tag);
        painted++;
      }
      (document.documentElement || document.body).appendChild(root);
      return { ok: true, count: painted };
    },

    checkWaitFor(pred) {
      try {
        if (!pred) return { matched: false };
        if (pred.url_contains && !location.href.includes(pred.url_contains)) {
          return { matched: false };
        }
        if (pred.text) {
          const txt = (document.body && (document.body.innerText || document.body.textContent)) || '';
          if (!txt.includes(pred.text)) return { matched: false };
        }
        if (pred.target) {
          const el = _resolveTarget(pred.target, null);
          if (!el || !isVisible(el)) return { matched: false };
        }
        return { matched: true, url: location.href, title: document.title || '' };
      } catch (_) {
        return { matched: false };
      }
    },

    togglePiP() {
      try {
        if (document.pictureInPictureElement) {
          document.exitPictureInPicture();
          return true;
        }
        const vids = [];
        const collect = (root) => {
          if (!root || !root.querySelectorAll) return;
          root.querySelectorAll('video').forEach((v) => vids.push(v));
          root.querySelectorAll('*').forEach((el) => {
            if (el.shadowRoot) collect(el.shadowRoot);
          });
        };
        collect(document);
        const ready = vids.filter((v) => v.readyState >= 1 && (v.videoWidth > 0 || isVisible(v)));
        ready.sort((a, b) => {
          const ap = (!a.paused && !a.ended) ? 1 : 0;
          const bp = (!b.paused && !b.ended) ? 1 : 0;
          if (ap !== bp) return bp - ap;
          return (b.clientWidth * b.clientHeight) - (a.clientWidth * a.clientHeight);
        });
        if (ready[0] && typeof ready[0].requestPictureInPicture === 'function') {
          ready[0].requestPictureInPicture().catch(() => {});
          return true;
        }
        if (this.showToast) {
          this.showToast(window.__nb_lang === 'en' ? 'No active video found for Picture-in-Picture' : 'Không tìm thấy video đang phát để bật Hình trong hình');
        }
      } catch (_) {}
      return false;
    },

    openCommandPalette(cfg) {
      const prev = document.getElementById('__nb_cmd_host');
      if (prev) { prev.remove(); return; }
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;
      const en = cfg && cfg.lang === 'en';
      const host = document.createElement('div');
      host.id = '__nb_cmd_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:auto;';
      const shadow = host.attachShadow({ mode: 'closed' });
      const palette = _glassPalette(cfg && cfg.theme);
      const actions = [
        { id: 'toggle_split', label: en ? (cfg && cfg.split_active ? 'Exit Split View' : 'Split View (2 tabs side-by-side)') : (cfg && cfg.split_active ? 'Thoát chia đôi màn hình' : 'Chia đôi màn hình (2 tab song song)'), kbd: 'Alt+S', group: en ? 'Workspace' : 'Không gian' },
        { id: 'toggle_sidebar', label: en ? 'Toggle AI & Dev Sidebar' : 'Bật/tắt Sidebar AI & Ghi chú', kbd: 'Ctrl+Shift+A', group: en ? 'Workspace' : 'Không gian' },
        { id: 'new_tab', label: en ? 'New Tab' : 'Mở Tab mới', kbd: 'Ctrl+T', group: en ? 'Tabs' : 'Tab' },
        { id: 'new_incog', label: en ? 'New Incognito Tab' : 'Mở Tab Ẩn danh', kbd: 'Ctrl+Shift+N', group: en ? 'Tabs' : 'Tab' },
        { id: 'close_dups', label: en ? 'Close Duplicate Tabs' : 'Đóng các Tab trùng lặp', kbd: '', group: en ? 'Tabs' : 'Tab' },
        { id: 'free_ram', label: en ? 'Sleep Background Tabs (Save RAM)' : 'Ngủ đông tab nền (Tiết kiệm RAM)', kbd: '', group: en ? 'Performance' : 'Hiệu năng' },
        { id: 'pick_wallpaper', label: en ? 'Choose Custom Wallpaper (Video / GIF / Image)' : 'Chọn hình nền (Video / GIF / Ảnh)', kbd: '', group: en ? 'Appearance' : 'Giao diện' },
        { id: 'toggle_bm_bar', label: en ? 'Toggle Bookmarks Bar' : 'Ẩn/hiện thanh dấu trang', kbd: 'Ctrl+Shift+B', group: en ? 'Appearance' : 'Giao diện' },
        { id: 'toggle_reader', label: en ? 'Toggle Reader Mode' : 'Chế độ đọc sạch', kbd: 'Alt+R', group: en ? 'Page' : 'Trang' },
        { id: 'toggle_pip', label: en ? 'Video Picture-in-Picture' : 'Thu nhỏ Video nổi (PiP)', kbd: 'Alt+P', group: en ? 'Page' : 'Trang' },
        { id: 'copy_clean_url', label: en ? 'Copy Clean URL (Strip trackers)' : 'Chép URL sạch (Xoá mã theo dõi)', kbd: 'Ctrl+Shift+C', group: en ? 'Privacy' : 'Riêng tư' },
        { id: 'open_capture', label: en ? 'Screenshot / Crop Page' : 'Chụp / Cắt ảnh trang', kbd: 'Ctrl+Shift+S', group: en ? 'Tools' : 'Công cụ' },
        { id: 'open_settings', label: en ? 'Settings & Appearance' : 'Cài đặt & Giao diện', kbd: 'Ctrl+,', group: 'NanoBrowse' },
        { id: 'open_bookmarks', label: en ? 'Bookmarks Manager' : 'Quản lý dấu trang', kbd: 'Ctrl+Shift+O', group: 'NanoBrowse' },
        { id: 'open_history', label: en ? 'History' : 'Nhật ký duyệt web', kbd: 'Ctrl+H', group: 'NanoBrowse' },
        { id: 'open_downloads', label: en ? 'Downloads' : 'Tệp tải xuống', kbd: 'Ctrl+J', group: 'NanoBrowse' },
        { id: 'open_sync', label: en ? 'Cloud Sync & Profiles' : 'Đồng bộ & Hồ sơ', kbd: '', group: 'NanoBrowse' },
      ];
      const tabItems = ((cfg && cfg.tabs) || []).map((t) => ({
        id: 'tab:' + t.id,
        label: (t.title || t.url || 'Tab'),
        sub: t.url || '',
        kbd: t.active ? (en ? 'Active' : 'Đang mở') : (t.group || ''),
        group: en ? 'Switch Tab' : 'Chuyển Tab',
      }));
      const bmItems = ((cfg && cfg.bookmarks) || []).map((b) => ({
        id: 'url:' + b.url,
        label: b.title || b.url,
        sub: b.url,
        kbd: 'Bookmark',
        group: en ? 'Bookmarks' : 'Dấu trang',
      }));
      const allItems = [...actions, ...tabItems, ...bmItems];
      _setHtml(shadow, `
        <style>
          :host { ${palette} font-family: "Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }
          .wrap { position:fixed; inset:0; background:rgba(0,0,0,0.42); backdrop-filter:blur(4px); display:flex; align-items:flex-start; justify-content:center; padding-top:78px; }
          .box { width:min(620px,92vw); border-radius:16px; background:var(--bg); border:1px solid var(--bd); box-shadow:var(--sh); overflow:hidden; color:var(--ink); }
          .top { display:flex; align-items:center; gap:10px; padding:12px 16px; border-bottom:1px solid var(--sep); }
          .top svg { color:var(--muted); flex-shrink:0; }
          .inp { flex:1; border:0; background:transparent; outline:none; color:var(--ink); font:500 15px/1.3 inherit; }
          .inp::placeholder { color:var(--muted); }
          .list { max-height:380px; overflow:auto; padding:6px; }
          .row { width:100%; display:flex; align-items:center; gap:10px; padding:9px 12px; border:0; border-radius:10px; background:transparent; color:var(--ink); text-align:left; cursor:pointer; font:500 13px/1.3 inherit; }
          .row:hover, .row.sel { background:var(--hov); }
          .row.sel { outline:1px solid var(--accent); }
          .grp { font-size:12px; color:var(--muted); min-width:86px; }
          .lbl { flex:1; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
          .sub { color:var(--muted); font-size:12px; max-width:180px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
          .kbd { font:600 12px/1.2 Consolas,monospace; color:var(--muted); background:var(--hov); border:1px solid var(--sep); border-radius:6px; padding:2px 7px; }
        </style>
        <div class="wrap" id="wrap">
          <div class="box" role="dialog" aria-label="Command Palette">
            <div class="top">
              <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/></svg>
              <input class="inp" id="inp" placeholder="${en ? 'Type a command, tab name, or URL...' : 'Gõ lệnh, tên tab, dấu trang hoặc URL...'}" autocomplete="off"/>
              <span class="kbd">Esc</span>
            </div>
            <div class="list" id="list"></div>
          </div>
        </div>
      `);
      rootHost.appendChild(host);
      const inp = shadow.getElementById('inp');
      const listEl = shadow.getElementById('list');
      let filtered = allItems.slice(0, 14);
      let selIdx = 0;
      const close = () => host.remove();
      const exec = (item) => {
        close();
        if (item) post({ cmd: 'cmd_palette_exec', id: item.id });
      };
      const render = () => {
        const q = (inp.value || '').trim().toLowerCase();
        filtered = q
          ? allItems.filter((it) => (it.label + ' ' + (it.sub || '') + ' ' + it.group).toLowerCase().includes(q)).slice(0, 14)
          : allItems.slice(0, 14);
        if (q && !filtered.length) {
          filtered = [{ id: 'url:' + inp.value.trim(), label: (en ? 'Open / Search: ' : 'Mở / Tìm: ') + inp.value.trim(), kbd: 'Enter', group: 'Web' }];
        }
        if (selIdx >= filtered.length) selIdx = Math.max(0, filtered.length - 1);
        _setHtml(listEl, '');
        filtered.forEach((it, idx) => {
          const btn = document.createElement('button');
          btn.className = 'row' + (idx === selIdx ? ' sel' : '');
          btn.type = 'button';
          _setHtml(btn, `<span class="grp"></span><span class="lbl"></span>${it.sub ? '<span class="sub"></span>' : ''}${it.kbd ? '<span class="kbd"></span>' : ''}`);
          btn.querySelector('.grp').textContent = it.group;
          btn.querySelector('.lbl').textContent = it.label;
          if (it.sub) btn.querySelector('.sub').textContent = it.sub;
          if (it.kbd) btn.querySelector('.kbd').textContent = it.kbd;
          btn.addEventListener('click', () => exec(it));
          listEl.appendChild(btn);
        });
      };
      inp.addEventListener('input', () => { selIdx = 0; render(); });
      inp.addEventListener('keydown', (ev) => {
        if (ev.key === 'Escape') { ev.preventDefault(); close(); }
        else if (ev.key === 'ArrowDown') { ev.preventDefault(); selIdx = (selIdx + 1) % Math.max(1, filtered.length); render(); }
        else if (ev.key === 'ArrowUp') { ev.preventDefault(); selIdx = (selIdx - 1 + Math.max(1, filtered.length)) % Math.max(1, filtered.length); render(); }
        else if (ev.key === 'Enter') { ev.preventDefault(); exec(filtered[selIdx]); }
      });
      shadow.getElementById('wrap').addEventListener('click', (ev) => { if (ev.target.id === 'wrap') close(); });
      render();
      setTimeout(() => inp.focus(), 10);
    },

    showSiteInfoPopover(cfg) {
      const prev = document.getElementById('__nb_site_host');
      if (prev) { prev.remove(); return; }
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;
      const en = cfg && cfg.lang === 'en';
      const host = document.createElement('div');
      host.id = '__nb_site_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:auto;';
      const shadow = host.attachShadow({ mode: 'closed' });
      const palette = _glassPalette(cfg && cfg.theme);
      const qrTarget = String((cfg && (cfg.clean_url || cfg.url)) || location.href).slice(0, 128);
      const qrSvg = _renderQrSvg(qrTarget);
      const secText = cfg.internal
        ? (en ? 'Internal NanoBrowse Page' : 'Trang nội bộ NanoBrowse')
        : (cfg.https ? (en ? 'Secure HTTPS Connection' : 'Kết nối HTTPS an toàn') : (en ? 'Not Encrypted (HTTP)' : 'Chưa mã hoá (HTTP)'));
      const siteHost = (cfg && cfg.host) || '';
      const shieldPaused = !!(cfg && cfg.allowlisted);

      _setHtml(shadow, `
        <style>
          :host { ${palette} font-family: "Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }
          .back { position:fixed; inset:0; }
          .pop { position:fixed; top:10px; left:140px; width:348px; max-width:92vw; border-radius:14px; background:var(--bg); border:1px solid var(--bd); box-shadow:var(--sh); padding:14px; color:var(--ink); backdrop-filter:blur(18px); }
          .hd { display:flex; align-items:center; justify-content:space-between; gap:8px; padding-bottom:10px; border-bottom:1px solid var(--sep); }
          .sec { font:700 13px/1.3 inherit; }
          .host { font-size:12px; color:var(--muted); margin-top:2px; word-break:break-all; }
          .row { display:flex; align-items:center; justify-content:space-between; gap:8px; padding:8px 0; border-bottom:1px solid var(--sep); font-size:12.5px; }
          .pill { font:600 12px/1.2 inherit; padding:3px 8px; border-radius:999px; background:var(--hov); color:var(--ink); }
          .btns { display:flex; flex-direction:column; gap:7px; margin-top:10px; }
          .btn { width:100%; border:1px solid var(--bd); border-radius:9px; padding:8px 10px; background:var(--hov); color:var(--ink); font:600 12.5px/1.3 inherit; cursor:pointer; text-align:left; }
          .btn:hover { border-color:var(--accent); }
          .qrwrap { display:flex; align-items:center; gap:12px; margin-top:10px; padding:10px; border-radius:10px; background:#ffffff; color:#111113; border:1px solid rgba(0,0,0,0.1); }
          .qrmeta { font-size:12px; line-height:1.4; color:#27272a; }
        </style>
        <div class="back" id="back"></div>
        <div class="pop" role="dialog" aria-label="Site Info">
          <div class="hd">
            <div>
              <div class="sec" id="secLbl"></div>
              <div class="host" id="hostLbl"></div>
            </div>
            <button class="pill" id="closeBtn" type="button" style="border:0;cursor:pointer;">✕</button>
          </div>
          <div class="row"><span>DNS-over-HTTPS</span><span class="pill">${cfg.doh_enabled ? (cfg.doh_label || 'DoH') : 'Off'}</span></div>
          <div class="row"><span>Anti-DPI Tunnel</span><span class="pill">${cfg.anti_dpi ? 'SNI Active' : 'Off'}</span></div>
          <div class="row"><span>${en ? 'Ads & Trackers Blocked' : 'Quảng cáo đã chặn'}</span><span class="pill">${cfg.blocked || 0}</span></div>
          <div class="btns">
            ${siteHost ? `<button class="btn" id="shieldBtn" type="button">${shieldPaused ? (en ? 'Resume Shield for this site' : 'Bật lại Lá chắn cho trang này') : (en ? 'Pause Shield on this site (Fix broken layout)' : 'Tạm tắt Lá chắn cho trang này (Sửa lỗi trang)')}</button>` : ''}
            <button class="btn" id="cleanBtn" type="button">${en ? 'Copy Clean URL (No UTM/fbclid)' : 'Chép URL sạch (Xoá mã theo dõi)'}</button>
          </div>
          <div class="qrwrap">
            <div style="flex-shrink:0;line-height:0">${qrSvg}</div>
            <div class="qrmeta"><strong>${en ? 'Scan to open on phone' : 'Quét QR mở trên điện thoại'}</strong><br/><span style="word-break:break-all;color:#52525b">${qrTarget.slice(0, 64)}</span></div>
          </div>
        </div>
      `);
      rootHost.appendChild(host);
      shadow.getElementById('secLbl').textContent = secText;
      shadow.getElementById('hostLbl').textContent = siteHost || qrTarget;
      const close = () => host.remove();
      shadow.getElementById('back').addEventListener('click', close);
      shadow.getElementById('closeBtn').addEventListener('click', close);
      const sb = shadow.getElementById('shieldBtn');
      if (sb) sb.addEventListener('click', () => { close(); post({ cmd: 'toggle_site_shield', host: siteHost }); });
      shadow.getElementById('cleanBtn').addEventListener('click', () => {
        post({ cmd: 'copy_text', text: cfg.clean_url || cfg.url, toast: en ? 'Copied clean URL' : 'Đã chép URL sạch' });
        close();
      });
    },

    insertPastedText(txt) {
      const el = _lastEditable || document.activeElement;
      if (!el || txt == null) return;
      try {
        el.focus && el.focus();
        if (el.isContentEditable) {
          document.execCommand('insertText', false, txt);
        } else if (typeof el.selectionStart === 'number' && typeof el.value === 'string') {
          const s = el.selectionStart;
          const e = el.selectionEnd;
          const next = el.value.slice(0, s) + txt + el.value.slice(e);
          const proto = el.tagName === 'TEXTAREA' ? window.HTMLTextAreaElement.prototype : window.HTMLInputElement.prototype;
          const desc = Object.getOwnPropertyDescriptor(proto, 'value');
          if (desc && desc.set) desc.set.call(el, next);
          else el.value = next;
          el.selectionStart = el.selectionEnd = s + txt.length;
          el.dispatchEvent(new Event('input', { bubbles: true }));
        }
      } catch (_) {}
    },

    find(query, backwards) {
      if (!query) return false;
      return window.find(query, false, !!backwards, true, false, true, false);
    },

    scan(showOverlay) {
      const selector = 'a[href], button, input:not([type="hidden"]), textarea, select, [role="button"], [onclick]';
      const nodes = document.querySelectorAll(selector);
      const out = [];
      const overlayItems = [];
      let idx = 1;
      for (const el of nodes) {
        if (idx > 250) break;
        if (!isVisible(el)) continue;
        const ref = '@e' + idx++;
        el.setAttribute('data-nb-ref', ref);
        const r = el.getBoundingClientRect();
        out.push({
          ref,
          tag: el.tagName.toLowerCase(),
          role: roleOf(el),
          label: labelOf(el),
          href: el.tagName === 'A' ? (el.href || null) : null,
          placeholder: el.getAttribute('placeholder') || null,
        });
        overlayItems.push({ ref, left: Math.round(r.left), top: Math.round(r.top) });
      }
      if (showOverlay) renderOverlays(overlayItems);
      else clearOverlays();
      post({ cmd: 'dom_scan', elements: out });
      return out.length;
    },

    click(refId) {
      const el = document.querySelector(`[data-nb-ref="${refId}"]`);
      if (!el) return false;
      el.scrollIntoView({ block: 'center', behavior: 'smooth' });
      const prevOutline = el.style.outline;
      el.style.outline = '2px solid #60a5fa';
      setTimeout(() => { el.style.outline = prevOutline; }, 450);
      el.focus && el.focus();
      el.click();
      return true;
    },

    fill(refId, value) {
      const el = document.querySelector(`[data-nb-ref="${refId}"]`);
      if (!el) return false;
      el.scrollIntoView({ block: 'center', behavior: 'smooth' });
      el.focus && el.focus();
      const tag = el.tagName;
      if (tag === 'INPUT') {
        const desc = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value');
        if (desc && desc.set) desc.set.call(el, value);
        else el.value = value;
      } else if (tag === 'TEXTAREA') {
        const desc = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value');
        if (desc && desc.set) desc.set.call(el, value);
        else el.value = value;
      } else {
        el.value = value;
      }
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.dispatchEvent(new Event('change', { bubbles: true }));
      return true;
    },

    extractMarkdown() {
      const root = document.querySelector('main, article, [role="main"]') || document.body;
      if (!root) {
        post({ cmd: 'page_markdown', markdown: '' });
        return;
      }
      const lines = [];
      if (document.title) lines.push('# ' + document.title.trim(), '');
      const blocks = root.querySelectorAll('h1,h2,h3,h4,p,li,pre,blockquote');
      const seen = new Set();
      for (const b of blocks) {
        if (!isVisible(b)) continue;
        const txt = (b.innerText || '').replace(/\s+/g, ' ').trim();
        if (!txt || seen.has(txt)) continue;
        seen.add(txt);
        const tag = b.tagName;
        if (tag === 'H1') lines.push('# ' + txt, '');
        else if (tag === 'H2') lines.push('## ' + txt, '');
        else if (tag === 'H3' || tag === 'H4') lines.push('### ' + txt, '');
        else if (tag === 'LI') lines.push('- ' + txt);
        else if (tag === 'PRE') lines.push('```\n' + (b.innerText || '').trim() + '\n```', '');
        else if (tag === 'BLOCKQUOTE') lines.push('> ' + txt, '');
        else lines.push(txt, '');
        if (lines.length > 500) break;
      }
      post({ cmd: 'page_markdown', markdown: lines.join('\n').slice(0, 24000) });
    },

    evalAndReport(code) {
      try {
        const val = (0, eval)(code);
        const out = val === undefined ? 'undefined' : (typeof val === 'object' ? JSON.stringify(val, null, 2) : String(val));
        post({ cmd: 'eval_result', output: out });
      } catch (e) {
        post({ cmd: 'eval_result', output: 'Error: ' + (e && e.message ? e.message : String(e)) });
      }
    },

    async prepareFullPageCapture(reqId, openUi) {
      const origY = window.scrollY || 0;
      const root = document.documentElement;
      const body = document.body;
      const docHeight = () => Math.max(
        root ? root.scrollHeight : 0,
        body ? body.scrollHeight : 0,
        window.innerHeight || 800
      );
      const docWidth = () => Math.max(
        root ? root.scrollWidth : 0,
        body ? body.scrollWidth : 0,
        window.innerWidth || 1280
      );

      let totalH = Math.min(docHeight(), 10500);
      const step = Math.max(360, Math.round((window.innerHeight || 720) * 0.85));
      let y = 0;
      let hops = 0;
      while (y + step < totalH && hops < 24) {
        y += step;
        hops++;
        window.scrollTo({ top: y, behavior: 'smooth' });
        await new Promise(r => setTimeout(r, 110));
        totalH = Math.min(docHeight(), 10500);
      }
      window.scrollTo({ top: 0, behavior: 'instant' });
      await new Promise(r => setTimeout(r, 140));
      const finalW = Math.min(docWidth(), 4096);
      const finalH = Math.min(docHeight(), 10500);
      post({
        cmd: 'fullpage_ready',
        req_id: reqId || 0,
        after: typeof openUi === 'string' ? openUi : (openUi ? 'studio' : 'live'),
        open_ui: openUi === true || openUi === 'studio',
        width: finalW,
        height: finalH,
        orig_y: origY
      });
    },

    finishCaptureScroll(origY) {
      try { window.scrollTo({ top: origY || 0, behavior: 'instant' }); } catch (_) {}
    },

    liveExec(reqId, action, payload) {
      try {
        const resolveEl = (target) => _resolveTarget(target, payload);
        const buildSnapshot = (maxEl) => _buildRichSnapshot(maxEl);
        const aiVis = payload && payload._ai_cursor !== false;

        let out = null;
        if (action === 'snapshot') {
          out = { snapshot: buildSnapshot(payload && payload.max_elements) };
        } else if (action === 'click') {
          const el = resolveEl(payload && payload.target);
          if (!el) throw new Error('Không tìm thấy phần tử: ' + ((payload && payload.target) || `${payload && payload.x},${payload && payload.y}`));
          el.scrollIntoView({ block: 'center', behavior: 'instant' });
          const r = el.getBoundingClientRect();
          const cx = (payload && typeof payload.x === 'number') ? payload.x : (r.left + r.width / 2);
          const cy = (payload && typeof payload.y === 'number') ? payload.y : (r.top + r.height / 2);
          _showAiCursor(cx, cy, 'Click', aiVis);
          ['pointerover', 'mouseover', 'pointerdown', 'mousedown'].forEach((t) => {
            el.dispatchEvent(new MouseEvent(t, { bubbles: true, cancelable: true, clientX: cx, clientY: cy }));
          });
          el.focus && el.focus();
          el.click();
          ['pointerup', 'mouseup'].forEach((t) => {
            el.dispatchEvent(new MouseEvent(t, { bubbles: true, cancelable: true, clientX: cx, clientY: cy }));
          });
          out = { clicked: (payload && payload.target) || `${Math.round(cx)},${Math.round(cy)}`, snapshot: buildSnapshot(100) };
        } else if (action === 'hover') {
          const el = resolveEl(payload && payload.target);
          if (!el) throw new Error('Không tìm thấy phần tử để hover: ' + ((payload && payload.target) || ''));
          el.scrollIntoView({ block: 'center', behavior: 'instant' });
          const r = el.getBoundingClientRect();
          const cx = (payload && typeof payload.x === 'number') ? payload.x : (r.left + r.width / 2);
          const cy = (payload && typeof payload.y === 'number') ? payload.y : (r.top + r.height / 2);
          _showAiCursor(cx, cy, 'Hover', aiVis);
          ['pointerover', 'pointerenter', 'mouseover', 'mouseenter', 'mousemove'].forEach((t) => {
            el.dispatchEvent(new MouseEvent(t, { bubbles: true, cancelable: true, clientX: cx, clientY: cy }));
          });
          out = {
            hovered: (payload && payload.target) || `${Math.round(cx)},${Math.round(cy)}`,
            rect: { x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height) },
            snapshot: buildSnapshot(80)
          };
        } else if (action === 'fill') {
          const el = resolveEl(payload && payload.target);
          if (!el) throw new Error('Không tìm thấy ô nhập: ' + (payload && payload.target));
          const val = (payload && payload.value) || '';
          el.scrollIntoView({ block: 'center', behavior: 'instant' });
          const r = el.getBoundingClientRect();
          _showAiCursor(r.left + r.width / 2, r.top + r.height / 2, 'Fill', aiVis);
          el.focus && el.focus();
          const tag = el.tagName;
          if (el.isContentEditable) {
            el.textContent = val;
          } else if (tag === 'INPUT') {
            const desc = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value');
            if (desc && desc.set) desc.set.call(el, val); else el.value = val;
          } else if (tag === 'TEXTAREA') {
            const desc = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value');
            if (desc && desc.set) desc.set.call(el, val); else el.value = val;
          } else {
            el.value = val;
          }
          el.dispatchEvent(new Event('input', { bubbles: true }));
          el.dispatchEvent(new Event('change', { bubbles: true }));
          out = { filled: payload.target, value: val, snapshot: buildSnapshot(100) };
        } else if (action === 'type') {
          const el = (payload && payload.target) ? resolveEl(payload.target) : document.activeElement;
          if (!el) throw new Error('Không tìm thấy ô nhập để gõ: ' + ((payload && payload.target) || 'activeElement'));
          const text = String((payload && payload.text) || '');
          el.scrollIntoView({ block: 'center', behavior: 'instant' });
          const r = el.getBoundingClientRect();
          _showAiCursor(r.left + r.width / 2, r.top + r.height / 2, 'Type', aiVis);
          el.focus && el.focus();
          const setVal = (next) => {
            if (el.isContentEditable) {
              el.textContent = next;
            } else if (el.tagName === 'INPUT') {
              const d = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value');
              if (d && d.set) d.set.call(el, next); else el.value = next;
            } else if (el.tagName === 'TEXTAREA') {
              const d = Object.getOwnPropertyDescriptor(window.HTMLTextAreaElement.prototype, 'value');
              if (d && d.set) d.set.call(el, next); else el.value = next;
            } else {
              el.value = next;
            }
          };
          if (payload && payload.clear) setVal('');
          let cur = el.isContentEditable ? (el.textContent || '') : String(el.value || '');
          for (const ch of text) {
            el.dispatchEvent(new KeyboardEvent('keydown', { key: ch, bubbles: true, cancelable: true }));
            cur += ch;
            setVal(cur);
            el.dispatchEvent(new InputEvent('input', { bubbles: true, data: ch, inputType: 'insertText' }));
            el.dispatchEvent(new KeyboardEvent('keyup', { key: ch, bubbles: true }));
          }
          el.dispatchEvent(new Event('change', { bubbles: true }));
          out = { typed: text, value: cur, snapshot: buildSnapshot(80) };
        } else if (action === 'press_key') {
          const key = String((payload && payload.key) || '').trim();
          if (!key) throw new Error('Thiếu tên phím (key)');
          const el = (payload && payload.target) ? resolveEl(payload.target) : (document.activeElement || document.body);
          const mods = Array.isArray(payload && payload.modifiers) ? payload.modifiers.map((m) => String(m).toLowerCase()) : [];
          const init = {
            key,
            code: key.length === 1 ? 'Key' + key.toUpperCase() : key,
            bubbles: true,
            cancelable: true,
            ctrlKey: mods.includes('ctrl') || mods.includes('control'),
            shiftKey: mods.includes('shift'),
            altKey: mods.includes('alt'),
            metaKey: mods.includes('meta'),
          };
          el.focus && el.focus();
          const notCanceled = el.dispatchEvent(new KeyboardEvent('keydown', init));
          el.dispatchEvent(new KeyboardEvent('keypress', init));
          el.dispatchEvent(new KeyboardEvent('keyup', init));
          if (notCanceled && key === 'Enter' && el && el.tagName === 'INPUT' && el.form) {
            if (typeof el.form.requestSubmit === 'function') el.form.requestSubmit();
            else el.form.submit();
          }
          out = { pressed: key, url: location.href, title: document.title || '' };
        } else if (action === 'scroll') {
          const dir = String((payload && payload.direction) || 'down').toLowerCase();
          const amt = Number((payload && payload.amount) || 520);
          if (payload && payload.target) {
            const el = resolveEl(payload.target);
            if (!el) throw new Error('Không tìm thấy phần tử để cuộn: ' + payload.target);
            el.scrollIntoView({ block: 'center', behavior: 'instant' });
          } else if (payload && typeof payload.x === 'number' && typeof payload.y === 'number') {
            window.scrollTo({ left: payload.x, top: payload.y, behavior: 'instant' });
          } else if (dir === 'top') {
            window.scrollTo({ top: 0, behavior: 'instant' });
          } else if (dir === 'bottom') {
            window.scrollTo({ top: document.documentElement.scrollHeight || 999999, behavior: 'instant' });
          } else if (dir === 'up') {
            window.scrollBy({ top: -amt, behavior: 'instant' });
          } else if (dir === 'left') {
            window.scrollBy({ left: -amt, behavior: 'instant' });
          } else if (dir === 'right') {
            window.scrollBy({ left: amt, behavior: 'instant' });
          } else {
            window.scrollBy({ top: amt, behavior: 'instant' });
          }
          out = {
            scrollX: Math.round(window.scrollX || 0),
            scrollY: Math.round(window.scrollY || 0),
            maxScrollY: Math.max(0, (document.documentElement.scrollHeight || 0) - (window.innerHeight || 0))
          };
        } else if (action === 'select') {
          const el = resolveEl(payload && payload.target);
          if (!el || el.tagName !== 'SELECT') throw new Error('Không tìm thấy <select>: ' + ((payload && payload.target) || ''));
          const val = String((payload && payload.value) || '');
          let matched = false;
          for (let i = 0; i < el.options.length; i++) {
            const opt = el.options[i];
            if (opt.value === val || (opt.textContent || '').trim().toLowerCase() === val.toLowerCase()) {
              el.selectedIndex = i;
              matched = true;
              break;
            }
          }
          if (!matched) throw new Error('Không khớp tùy chọn: ' + val);
          el.dispatchEvent(new Event('input', { bubbles: true }));
          el.dispatchEvent(new Event('change', { bubbles: true }));
          const chosen = el.options[el.selectedIndex];
          out = { selected: el.value, label: chosen ? chosen.textContent.trim() : '', snapshot: buildSnapshot(80) };
        } else if (action === 'extract') {
          const sel = String((payload && payload.selector) || '');
          if (!sel) throw new Error("Thiếu 'selector'");
          const limit = Number((payload && payload.limit) || 50);
          const fields = (payload && payload.fields) || {};
          const nodes = _queryAllDeep(sel, document, [], limit);
          const items = [];
          for (const node of nodes.slice(0, limit)) {
            const keys = Object.keys(fields);
            if (!keys.length) {
              items.push({ text: (node.innerText || node.textContent || '').replace(/\s+/g, ' ').trim() });
              continue;
            }
            const rec = {};
            for (const k of keys) {
              const spec = String(fields[k] || '');
              const atIdx = spec.lastIndexOf('@');
              let sub = spec;
              let attr = null;
              if (atIdx >= 0) {
                sub = spec.slice(0, atIdx).trim();
                attr = spec.slice(atIdx + 1).trim();
              }
              const target = sub ? node.querySelector(sub) : node;
              if (!target) { rec[k] = null; continue; }
              rec[k] = attr ? (target.getAttribute(attr) || target[attr] || null) : (target.innerText || target.textContent || '').replace(/\s+/g, ' ').trim();
            }
            items.push(rec);
          }
          out = { count: items.length, items };
        } else if (action === 'console_logs') {
          const lim = Number((payload && payload.limit) || 50);
          const logs = _consoleLogs.slice(-lim);
          if (payload && payload.clear) _consoleLogs.length = 0;
          out = { count: logs.length, logs };
        } else if (action === 'network_log') {
          const lim = Number((payload && payload.limit) || 50);
          const entries = _networkLog.slice(-lim);
          if (payload && payload.clear) _networkLog.length = 0;
          out = { count: entries.length, entries };
        } else if (action === 'submit') {
          let form = payload && payload.target ? resolveEl(payload.target) : document.querySelector('form');
          if (form && form.tagName !== 'FORM' && form.closest) form = form.closest('form');
          if (!form) throw new Error('Không tìm thấy biểu mẫu <form> trên trang');
          if (typeof form.requestSubmit === 'function') form.requestSubmit(); else form.submit();
          out = { submitted: true, snapshot: buildSnapshot(100) };
        } else if (action === 'markdown') {
          const root = document.querySelector('main, article, [role="main"]') || document.body;
          const lines = [];
          if (document.title) lines.push('# ' + document.title.trim(), '');
          if (root) {
            const seen = new Set();
            for (const b of root.querySelectorAll('h1,h2,h3,h4,p,li,pre,blockquote')) {
              if (!isVisible(b)) continue;
              const txt = (b.innerText || '').replace(/\s+/g, ' ').trim();
              if (!txt || seen.has(txt)) continue;
              seen.add(txt);
              const t = b.tagName;
              if (t === 'H1') lines.push('# ' + txt, '');
              else if (t === 'H2') lines.push('## ' + txt, '');
              else if (t === 'H3' || t === 'H4') lines.push('### ' + txt, '');
              else if (t === 'LI') lines.push('- ' + txt);
              else if (t === 'PRE') lines.push('```\n' + (b.innerText || '').trim() + '\n```', '');
              else lines.push(txt, '');
              if (lines.length > 500) break;
            }
          }
          const maxChars = (payload && payload.max_chars) || 16000;
          out = { markdown: lines.join('\n').slice(0, maxChars) };
        } else if (action === 'eval') {
          let val = (0, eval)((payload && payload.script) || '');
          try {
            JSON.stringify(val);
          } catch (_) {
            val = String(val);
          }
          out = { value: val === undefined ? null : val, url: location.href, title: document.title };
        }
        return { ok: true, data: out };
      } catch (e) {
        return { ok: false, error: (e && e.message) ? e.message : String(e) };
      }
    },

    closeMenu() {
      const host = document.getElementById('__nb_menu_host');
      if (host) host.remove();
      this.hideChromeTip();
    },

    hideChromeTip() {
      const tip = document.getElementById('__nb_tip_host');
      if (tip) tip.remove();
      _hideFloatingGlassTip();
    },

    showChromeTip(cfg) {
      if (!cfg || !cfg.label) { this.hideChromeTip(); return; }
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;
      const isLight = _isLightMode(cfg.theme);
      let host = document.getElementById('__nb_tip_host');
      let shadow;
      if (!host) {
        host = document.createElement('div');
        host.id = '__nb_tip_host';
        host.style.cssText = 'position:fixed;inset:0;z-index:2147483646;pointer-events:none;';
        shadow = host.attachShadow({ mode: 'closed' });
        host._nbShadow = shadow;
        rootHost.appendChild(host);
      } else {
        shadow = host._nbShadow;
      }
      if (!shadow) return;
      const bg = isLight ? '#ffffff' : '#172126';
      const bd = isLight ? 'rgba(24,38,42,0.12)' : 'rgba(214,234,238,0.16)';
      const ink = isLight ? '#182226' : '#eef5f7';
      const muted = isLight ? '#516166' : '#9db2ba';
      const kbg = isLight ? 'rgba(24,38,42,0.06)' : 'rgba(220,238,242,0.08)';
      const kbd = isLight ? 'rgba(24,38,42,0.12)' : 'rgba(214,234,238,0.14)';
      const sh = isLight
        ? '0 10px 24px rgba(24,38,42,0.14)'
        : '0 12px 28px rgba(0,0,0,0.52),inset 0 1px 0 rgba(255,255,255,0.06)';
      _setHtml(shadow, `
        <style>
          .tip {
            position:fixed;top:5px;left:0;display:inline-flex;align-items:center;gap:7px;
            padding:5px 11px;border-radius:10px;background:${bg};border:1px solid ${bd};
            color:${ink};font:600 12.5px/1.25 "Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif;
            box-shadow:${sh};white-space:nowrap;
            animation:tipIn 85ms cubic-bezier(0.16,1,0.3,1);
          }
          @keyframes tipIn { from { opacity:0; transform:translateY(-2px); } to { opacity:1; transform:none; } }
          kbd {
            font:500 12px/1.2 "JetBrains Mono",Consolas,monospace;color:${muted};
            background:${kbg};border:1px solid ${kbd};border-radius:5px;padding:1px 6px;
          }
        </style>
        <div class="tip"><span class="l"></span>${cfg.kbd ? '<kbd class="k"></kbd>' : ''}</div>
      `);
      const tipEl = shadow.querySelector('.tip');
      shadow.querySelector('.l').textContent = String(cfg.label);
      if (cfg.kbd) {
        const kEl = shadow.querySelector('.k');
        if (kEl) kEl.textContent = String(cfg.kbd);
      }
      const vw = window.innerWidth || 1280;
      const w = tipEl.offsetWidth || 120;
      const left = Math.max(8, Math.min(Math.round((cfg.x || vw / 2) - w / 2), vw - w - 8));
      tipEl.style.left = left + 'px';
    },

    showMenu(cfg) {
      this.closeMenu();
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;

      const isLight =
        cfg.theme === 'light' ||
        (cfg.theme === 'system' && window.matchMedia && window.matchMedia('(prefers-color-scheme: light)').matches);

      const icScroll = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="3" width="16" height="18" rx="2"/><line x1="8" y1="8" x2="16" y2="8"/><line x1="8" y1="12" x2="16" y2="12"/><polyline points="9 16 12 19 15 16"/></svg>';
      const icTab = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"><line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/></svg>';
      const icShield = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M3 11h18"/><path d="M5 11l2.1-6a1.4 1.4 0 0 1 1.8-.88L12 5l3.1-.88a1.4 1.4 0 0 1 1.8.88L19 11"/><circle cx="7.5" cy="16.5" r="2.9"/><circle cx="16.5" cy="16.5" r="2.9"/><path d="M10.4 16.5c.6-.55 2.6-.55 3.2 0"/></svg>';
      const icStar = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/></svg>';
      const icFolder = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>';
      const icPin = '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5"/><path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/></svg>';
      const ICONS = {
        fullpage: icScroll,
        scroll: icScroll,
        camera: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z"/><circle cx="12" cy="13" r="4"/></svg>',
        folder: icFolder,
        plus: icTab,
        tab: icTab,
        incognito: icShield,
        shield: icShield,
        bookmark: icStar,
        star: icStar,
        trash: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/><path d="M10 11v6"/><path d="M14 11v6"/></svg>',
        reload: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"/><path d="M20.49 15a9 9 0 1 1-2.12-9.36L23 10"/></svg>',
        copy: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>',
        cut: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><line x1="20" y1="4" x2="8.12" y2="15.88"/><line x1="14.47" y1="14.48" x2="20" y2="20"/><line x1="8.12" y1="8.12" x2="12" y2="12"/></svg>',
        paste: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M16 4h2a2 2 0 0 1 2 2v14a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h2"/><rect x="8" y="2" width="8" height="4" rx="1"/></svg>',
        link: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"/><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"/></svg>',
        image: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2"/><circle cx="8.5" cy="8.5" r="1.5"/><polyline points="21 15 16 10 5 21"/></svg>',
        search: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/></svg>',
        translate: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="m5 8 6 6"/><path d="m4 14 6-6 2-3"/><path d="M2 5h12"/><path d="M7 2h1"/><path d="m22 22-5-10-5 10"/><path d="M14 18h6"/></svg>',
        reader: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M2 3h6a4 4 0 0 1 4 4v14a3 3 0 0 0-3-3H2z"/><path d="M22 3h-6a4 4 0 0 0-4 4v14a3 3 0 0 1 3-3h7z"/></svg>',
        inspect: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><polyline points="16 18 22 12 16 6"/><polyline points="8 6 2 12 8 18"/></svg>',
        volume: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><path d="M15.54 8.46a5 5 0 0 1 0 7.07"/></svg>',
        mute: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><polygon points="11 5 6 9 2 9 2 15 6 15 11 19 11 5"/><line x1="23" y1="9" x2="17" y2="15"/><line x1="17" y1="9" x2="23" y2="15"/></svg>',
        download: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>',
        globe: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="2" y1="12" x2="22" y2="12"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/></svg>',
        close: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>',
        sync: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"/><polyline points="1 20 1 14 7 14"/><path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"/></svg>',
        eye: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M17.94 17.94A10.07 10.07 0 0 1 12 20c-7 0-11-8-11-8a18.45 18.45 0 0 1 5.06-5.94"/><line x1="1" y1="1" x2="23" y2="23"/></svg>',
        eye_off: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M17.94 17.94A10.07 10.07 0 0 1 12 20c-7 0-11-8-11-8a18.45 18.45 0 0 1 5.06-5.94"/><line x1="1" y1="1" x2="23" y2="23"/></svg>',
        pin: icPin,
        back: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 18 9 12 15 6"/></svg>',
        forward: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 18 15 12 9 6"/></svg>',
        history: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><polyline points="12 7 12 12 15 14"/></svg>',
        settings: '<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.6.77 1 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>'
      };

      const host = document.createElement('div');
      host.id = '__nb_menu_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:auto;';
      const shadow = host.attachShadow({ mode: 'closed' });

      const palette = _glassPalette(cfg.theme);

      const style = document.createElement('style');
      style.textContent = `
        :host { ${palette} font-family: "Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }
        .backdrop { position: fixed; inset: 0; }
        .menu {
          position: fixed;
          min-width: 248px;
          max-width: 340px;
          padding: 5px;
          border-radius: 12px;
          background: var(--bg);
          backdrop-filter: blur(18px) saturate(1.4);
          border: 1px solid var(--bd);
          box-shadow: var(--sh);
          color: var(--ink);
          transform-origin: top center;
          animation: popIn 135ms cubic-bezier(0.16, 1, 0.3, 1);
          outline: none;
        }
        @keyframes popIn {
          from { opacity: 0; transform: translateY(-5px) scale(0.96); }
          to { opacity: 1; transform: translateY(0) scale(1); }
        }
        .item {
          width: 100%;
          border: none;
          background: transparent;
          color: var(--ink);
          border-radius: 7px;
          padding: 7px 10px;
          font: 500 13px/1.35 inherit;
          display: flex;
          align-items: center;
          gap: 10px;
          cursor: pointer;
          text-align: left;
          transition: background-color 95ms ease-out, color 95ms ease-out;
        }
        .item:hover, .item:focus-visible { background: var(--hov); color: var(--hov-ink); outline: none; }
        .item.danger { color: var(--danger); }
        .item.danger:hover, .item.danger:focus-visible { background: var(--danger-bg); color: var(--danger); }
        .ic { width: 15px; height: 15px; display: inline-flex; align-items: center; justify-content: center; flex-shrink: 0; opacity: 0.9; }
        .lbl { flex: 1; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
        .sc { font-family: "JetBrains Mono", Consolas, monospace; font-size: 11px; color: var(--muted); flex-shrink: 0; }
        .sep { height: 1px; background: var(--sep); margin: 4px 6px; }
        @media (prefers-reduced-motion: reduce) { .menu { animation: none; } }
      `;

      const backdrop = document.createElement('div');
      backdrop.className = 'backdrop';
      backdrop.onmousedown = () => this.closeMenu();

      const menu = document.createElement('div');
      menu.className = 'menu';
      menu.setAttribute('role', 'menu');
      menu.tabIndex = -1;

      const btns = [];
      for (const it of (cfg.items || [])) {
        if (it.sep) {
          const s = document.createElement('div');
          s.className = 'sep';
          menu.appendChild(s);
          continue;
        }
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'item' + (it.danger ? ' danger' : '');
        b.setAttribute('role', 'menuitem');
        _setHtml(b, `<span class="ic"></span><span class="lbl"></span>${it.shortcut ? `<span class="sc"></span>` : ''}`);
        const icSpan = b.querySelector('.ic');
        if (it.favicon && it.favicon !== '127.0.0.1' && it.favicon !== 'localhost') {
          const favImg = document.createElement('img');
          favImg.width = 15; favImg.height = 15; favImg.alt = '';
          favImg.style.cssText = 'border-radius:3px;display:block;object-fit:contain;';
          favImg.src = `https://www.google.com/s2/favicons?domain=${encodeURIComponent(it.favicon)}&sz=32`;
          favImg.onerror = () => { _setHtml(icSpan, ICONS[it.icon] || ICONS.globe); };
          icSpan.appendChild(favImg);
        } else {
          _setHtml(icSpan, ICONS[it.icon] || '');
        }
        b.querySelector('.lbl').textContent = it.label || '';
        if (it.shortcut) b.querySelector('.sc').textContent = it.shortcut;
        b.onclick = () => {
          const ex = cfg.extra || {};
          if (cfg.menu_id === 'page_ctx') {
            if (it.id === 'cut') {
              const sel = window.getSelection ? window.getSelection().toString() : '';
              try { document.execCommand('cut'); } catch (_) {}
              this.closeMenu();
              if (sel) post({ cmd: 'page_ctx_action', action: 'copy_text', text: sel });
              return;
            }
            if (it.id === 'copy_sel') {
              const sel = (ex.text || (window.getSelection ? window.getSelection().toString() : ''));
              try { document.execCommand('copy'); } catch (_) {}
              this.closeMenu();
              post({ cmd: 'page_ctx_action', action: 'copy_text', text: sel });
              return;
            }
            if (it.id === 'select_all') {
              this.closeMenu();
              try {
                if (_lastEditable && typeof _lastEditable.select === 'function') _lastEditable.select();
                else document.execCommand('selectAll');
              } catch (_) {}
              return;
            }
            if (it.id === 'reader') {
              this.closeMenu();
              this.toggleReaderMode({});
              return;
            }
            if (it.id === 'translate_page') {
              this.closeMenu();
              this.togglePageTranslate({ lang: window.__nb_lang || 'vi', theme: window.__nb_theme || 'system' });
              return;
            }
            if (it.id === 'capture') {
              this.closeMenu();
              this.openCaptureOverlay({ theme: window.__nb_theme || 'system', lang: window.__nb_lang || 'vi' });
              return;
            }
          }
          this.closeMenu();
          post({
            cmd: 'menu_select',
            menu_id: cfg.menu_id || '',
            item_id: it.id || '',
            extra: ex
          });
        };
        menu.appendChild(b);
        btns.push(b);
      }

      const onKey = (e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          cleanup();
        } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
          e.preventDefault();
          if (!btns.length) return;
          const cur = btns.indexOf(shadow.activeElement);
          const next = e.key === 'ArrowDown'
            ? (cur + 1) % btns.length
            : (cur <= 0 ? btns.length - 1 : cur - 1);
          btns[next].focus();
        }
      };
      const cleanup = () => {
        document.removeEventListener('keydown', onKey, true);
        window.removeEventListener('blur', cleanup);
        this.closeMenu();
      };
      backdrop.onmousedown = cleanup;
      document.addEventListener('keydown', onKey, true);
      window.addEventListener('blur', cleanup);

      shadow.appendChild(style);
      shadow.appendChild(backdrop);
      shadow.appendChild(menu);
      rootHost.appendChild(host);

      // Position cleanly inside viewport top edge right under chrome_wv
      const mw = menu.offsetWidth || 260;
      const mh = menu.offsetHeight || 220;
      const vw = window.innerWidth || 1280;
      const vh = window.innerHeight || 720;
      let left = typeof cfg.right === 'number'
        ? Math.round(cfg.right - mw)
        : (typeof cfg.x === 'number' ? Math.round(cfg.x) : (vw - mw - 18));
      left = Math.max(8, Math.min(left, vw - mw - 8));
      const top = Math.max(6, Math.min(Math.round(cfg.y ?? 8), vh - mh - 8));
      menu.style.left = left + 'px';
      menu.style.top = top + 'px';
      menu.focus();
    },

    showToast(text) {
      const old = document.getElementById('__nb_toast_host');
      if (old) old.remove();
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;
      const host = document.createElement('div');
      host.id = '__nb_toast_host';
      host.style.cssText = 'position:fixed;right:20px;bottom:20px;z-index:2147483647;pointer-events:none;';
      const shadow = host.attachShadow({ mode: 'closed' });
      const style = document.createElement('style');
      style.textContent = `
        .t {
          font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif;
          font-size:13px;font-weight:500;color:#f4f4f6;
          background:rgba(19,19,24,0.95);border:1px solid rgba(255,255,255,0.14);
          border-radius:10px;padding:10px 15px;
          box-shadow:0 16px 38px -10px rgba(0,0,0,0.65);
          backdrop-filter:blur(14px);
          animation:pop 160ms cubic-bezier(0.16,1,0.3,1);
        }
        @keyframes pop { from { opacity:0; transform:translateY(6px); } to { opacity:1; transform:none; } }
      `;
      const pill = document.createElement('div');
      pill.className = 't';
      pill.textContent = String(text || '');
      shadow.appendChild(style);
      shadow.appendChild(pill);
      rootHost.appendChild(host);
      setTimeout(() => { if (host.isConnected) host.remove(); }, 2400);
    },

    closeCaptureOverlay() {
      const host = document.getElementById('__nb_capture_host');
      if (host) {
        if (typeof host.__nbCleanup === 'function') host.__nbCleanup();
        else host.remove();
      }
    },

    openCaptureOverlay(cfg) {
      this.closeMenu();
      this.closeCaptureOverlay();
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;

      const en = cfg && cfg.lang === 'en';
      const L = {
        visible: en ? 'Capture visible page' : 'Chụp trang hiển thị',
        full: en ? 'Capture full page' : 'Chụp toàn bộ trang',
        pdf: en ? 'Save page as PDF' : 'Lưu trang ở dạng PDF',
        cropHint: en ? 'Drag to crop & capture' : 'Cắt gọt để chụp',
        capture: en ? 'Capture' : 'Chụp ảnh',
        copy: en ? 'Quick Copy' : 'Sao chép ngay',
        reset: en ? 'Reselect' : 'Chọn lại',
        closeTip: en ? 'Close (Esc)' : 'Đóng (Esc)'
      };

      const host = document.createElement('div');
      host.id = '__nb_capture_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:auto;';
      const shadow = host.attachShadow({ mode: 'closed' });
      _bindShadowGlassTips(shadow, 'dark');

      const style = document.createElement('style');
      style.textContent = `
        :host { font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; user-select:none; }
        .stage { position:fixed; inset:0; cursor:crosshair; }
        .backdrop { position:fixed; inset:0; background:rgba(8,10,15,0.52); transition:background-color 120ms ease-out; }
        .stage.cropping .backdrop { background:transparent; }

        .top-bar {
          position:fixed; top:14px; left:50%; transform:translateX(-50%);
          z-index:4; display:inline-flex; align-items:center; gap:8px;
          padding:6px 8px; border-radius:999px;
          background:rgba(19,19,24,0.90);
          border:1px solid rgba(255,255,255,0.14);
          backdrop-filter:blur(16px) saturate(1.4);
          box-shadow:0 16px 40px -10px rgba(0,0,0,0.65);
          cursor:default;
          animation:barIn 160ms cubic-bezier(0.16,1,0.3,1);
        }
        @keyframes barIn { from { opacity:0; transform:translate(-50%,-6px); } to { opacity:1; transform:translate(-50%,0); } }
        .pill-btn {
          border:1px solid rgba(255,255,255,0.14);
          background:rgba(44,51,64,0.86);
          color:#f1f5f9;
          font-family:inherit; font-size:12.5px; font-weight:500;
          padding:7px 14px; border-radius:9px;
          cursor:pointer; white-space:nowrap;
          display:inline-flex; align-items:center; gap:7px;
          transition:background-color 110ms ease-out, border-color 110ms ease-out, transform 90ms ease-out;
        }
        .pill-btn:hover { background:rgba(62,72,90,0.96); border-color:rgba(255,255,255,0.28); }
        .pill-btn:active { transform:scale(0.98); }
        .pill-btn:focus-visible { outline:2px solid #6ba3ff; outline-offset:2px; }
        .close-btn {
          width:31px; height:31px; padding:0; justify-content:center;
          border-radius:999px; background:transparent; border-color:transparent; color:#cbd5e1;
        }
        .close-btn:hover { background:rgba(255,255,255,0.12); color:#ffffff; }

        .idle-guide {
          position:fixed; left:50%; top:54%; transform:translate(-50%,-50%);
          width:min(410px, 66vw); height:min(198px, 34vh);
          border:2px dashed rgba(255,255,255,0.88);
          border-radius:4px;
          display:flex; align-items:center; justify-content:center;
          pointer-events:none; z-index:2;
          box-shadow:0 0 0 1px rgba(0,0,0,0.25);
        }
        .idle-label {
          color:#ffffff; font-size:24px; font-weight:600; letter-spacing:-0.01em;
          text-shadow:0 2px 12px rgba(0,0,0,0.65);
          padding:8px 18px;
        }
        .idle-plus {
          position:absolute; right:-10px; bottom:-10px; width:20px; height:20px;
          color:#ffffff; filter:drop-shadow(0 1px 4px rgba(0,0,0,0.85));
        }

        .crop-box {
          position:fixed; display:none; z-index:2; pointer-events:none;
          border:1.5px dashed #ffffff;
          box-shadow:0 0 0 9999px rgba(8,10,15,0.58);
        }
        .crop-box.show { display:block; }
        .crop-size {
          position:absolute; left:0; top:-28px;
          font-family:ui-monospace,Consolas,monospace; font-size:12px; font-weight:600;
          color:#f8fafc; background:rgba(15,19,28,0.9);
          border:1px solid rgba(255,255,255,0.2); border-radius:6px; padding:2px 8px;
          white-space:nowrap;
        }
        .corner {
          position:absolute; width:9px; height:9px; border-radius:2px;
          background:#ffffff; border:1px solid #18181b;
        }
        .c-tl { top:-5px; left:-5px; } .c-tr { top:-5px; right:-5px; }
        .c-bl { bottom:-5px; left:-5px; } .c-br { bottom:-5px; right:-5px; }

        .crop-actions {
          position:fixed; display:none; z-index:4; cursor:default;
          align-items:center; gap:7px; padding:6px; border-radius:11px;
          background:rgba(19,19,24,0.95); border:1px solid rgba(255,255,255,0.14);
          backdrop-filter:blur(16px); box-shadow:0 16px 36px -8px rgba(0,0,0,0.7);
        }
        .crop-actions.show { display:inline-flex; }
        .act-primary { background:#f4f4f6; border-color:#f4f4f6; color:#09090b; font-weight:600; }
        .act-primary:hover { background:#ffffff; border-color:#ffffff; color:#09090b; }
      `;

      const stage = document.createElement('div');
      stage.className = 'stage';
      _setHtml(stage, `
        <div class="backdrop"></div>
        <div class="top-bar">
          <button type="button" class="pill-btn" data-act="viewport">${L.visible}</button>
          <button type="button" class="pill-btn" data-act="full_page">${L.full}</button>
          <button type="button" class="pill-btn" data-act="pdf">${L.pdf}</button>
          <button type="button" class="pill-btn close-btn" data-act="close" aria-label="${L.closeTip}" data-nb-tip="${L.closeTip}">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>
          </button>
        </div>
        <div class="idle-guide" id="idleGuide">
          <span class="idle-label">${L.cropHint}</span>
          <svg class="idle-plus" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><line x1="10" y1="2" x2="10" y2="18"/><line x1="2" y1="10" x2="18" y2="10"/></svg>
        </div>
        <div class="crop-box" id="cropBox">
          <span class="crop-size" id="cropSize">0 × 0</span>
          <span class="corner c-tl"></span><span class="corner c-tr"></span>
          <span class="corner c-bl"></span><span class="corner c-br"></span>
        </div>
        <div class="crop-actions" id="cropActions">
          <button type="button" class="pill-btn act-primary" data-crop="editor">
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M23 19a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h4l2-3h6l2 3h4a2 2 0 0 1 2 2z"/><circle cx="12" cy="13" r="4"/></svg>
            ${L.capture}
          </button>
          <button type="button" class="pill-btn" data-crop="copy">
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><rect x="9" y="9" width="13" height="13" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/></svg>
            ${L.copy}
          </button>
          <button type="button" class="pill-btn" data-crop="reset">${L.reset}</button>
        </div>
      `);

      shadow.appendChild(style);
      shadow.appendChild(stage);
      rootHost.appendChild(host);

      const topBar = stage.querySelector('.top-bar');
      const idleGuide = stage.querySelector('#idleGuide');
      const cropBox = stage.querySelector('#cropBox');
      const cropSize = stage.querySelector('#cropSize');
      const cropActions = stage.querySelector('#cropActions');

      let dragging = false;
      let startX = 0, startY = 0;
      let cropRect = null;

      const updateBox = (r) => {
        cropBox.style.left = r.left + 'px';
        cropBox.style.top = r.top + 'px';
        cropBox.style.width = r.width + 'px';
        cropBox.style.height = r.height + 'px';
        cropSize.textContent = `${Math.round(r.width)} × ${Math.round(r.height)}`;
      };

      const resetSelection = () => {
        cropRect = null;
        stage.classList.remove('cropping');
        idleGuide.style.display = 'flex';
        cropBox.classList.remove('show');
        cropActions.classList.remove('show');
      };

      const positionActions = (r) => {
        cropActions.classList.add('show');
        const aw = cropActions.offsetWidth || 320;
        const ah = cropActions.offsetHeight || 44;
        const vw = window.innerWidth || 1280;
        const vh = window.innerHeight || 720;
        const left = Math.max(10, Math.min(r.left, vw - aw - 10));
        let top = r.top + r.height + 10;
        if (top + ah > vh - 10) {
          top = Math.max(66, r.top - ah - 10);
        }
        cropActions.style.left = Math.round(left) + 'px';
        cropActions.style.top = Math.round(top) + 'px';
      };

      const onMove = (e) => {
        if (!dragging) return;
        const x1 = Math.max(0, Math.min(e.clientX, window.innerWidth || 1280));
        const y1 = Math.max(0, Math.min(e.clientY, window.innerHeight || 720));
        const left = Math.min(startX, x1);
        const top = Math.min(startY, y1);
        const width = Math.abs(x1 - startX);
        const height = Math.abs(y1 - startY);
        cropRect = { left, top, width, height };
        if (width >= 6 || height >= 6) {
          stage.classList.add('cropping');
          idleGuide.style.display = 'none';
          cropBox.classList.add('show');
          updateBox(cropRect);
        }
      };

      const onUp = () => {
        if (!dragging) return;
        dragging = false;
        window.removeEventListener('mousemove', onMove, true);
        window.removeEventListener('mouseup', onUp, true);
        if (cropRect && cropRect.width >= 12 && cropRect.height >= 12) {
          positionActions(cropRect);
        } else {
          resetSelection();
        }
      };

      const onKey = (e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          cleanup();
        } else if (e.key === 'Enter' && cropRect && cropRect.width >= 12 && cropRect.height >= 12) {
          e.preventDefault();
          finish('region', 'editor', cropRect);
        }
      };

      const cleanup = () => {
        dragging = false;
        document.removeEventListener('keydown', onKey, true);
        window.removeEventListener('mousemove', onMove, true);
        window.removeEventListener('mouseup', onUp, true);
        if (host.isConnected) host.remove();
      };
      host.__nbCleanup = cleanup;

      const finish = (mode, after, rect) => {
        const snapshotRect = rect ? {
          left: Math.round(rect.left),
          top: Math.round(rect.top),
          width: Math.round(rect.width),
          height: Math.round(rect.height),
          vw: window.innerWidth || 1280,
          vh: window.innerHeight || 720
        } : null;
        cleanup();
        requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(() => {
          post({ cmd: 'capture_overlay_action', mode, after, rect: snapshotRect });
        }, 45)));
      };

      stage.addEventListener('mousedown', (e) => {
        if (e.button !== 0) return;
        if (topBar.contains(e.target) || cropActions.contains(e.target)) return;
        e.preventDefault();
        cropActions.classList.remove('show');
        dragging = true;
        startX = e.clientX;
        startY = e.clientY;
        cropRect = { left: startX, top: startY, width: 0, height: 0 };
        window.addEventListener('mousemove', onMove, true);
        window.addEventListener('mouseup', onUp, true);
      });

      topBar.addEventListener('mousedown', (e) => e.stopPropagation());
      cropActions.addEventListener('mousedown', (e) => e.stopPropagation());

      topBar.querySelectorAll('button').forEach((btn) => {
        btn.onclick = () => {
          const act = btn.dataset.act;
          if (act === 'close') cleanup();
          else if (act === 'viewport') finish('viewport', 'editor', null);
          else if (act === 'full_page') finish('full_page', 'editor', null);
          else if (act === 'pdf') finish('pdf', 'save', null);
        };
      });

      cropActions.querySelectorAll('button').forEach((btn) => {
        btn.onclick = () => {
          const act = btn.dataset.crop;
          if (act === 'reset') resetSelection();
          else if (cropRect) finish('region', act, cropRect);
        };
      });

      document.addEventListener('keydown', onKey, true);
    },

    cropAndFinishCapture(cfg) {
      if (!cfg || !cfg.b64) return;
      const img = new Image();
      img.onload = () => {
        const vw = Math.max(1, cfg.vw || window.innerWidth || img.naturalWidth);
        const vh = Math.max(1, cfg.vh || window.innerHeight || img.naturalHeight);
        const rx = img.naturalWidth / vw;
        const ry = img.naturalHeight / vh;
        const sx = Math.max(0, Math.round((cfg.left || 0) * rx));
        const sy = Math.max(0, Math.round((cfg.top || 0) * ry));
        const sw = Math.max(8, Math.min(img.naturalWidth - sx, Math.round((cfg.width || 100) * rx)));
        const sh = Math.max(8, Math.min(img.naturalHeight - sy, Math.round((cfg.height || 100) * ry)));
        const cvs = document.createElement('canvas');
        cvs.width = sw;
        cvs.height = sh;
        cvs.getContext('2d').drawImage(img, sx, sy, sw, sh, 0, 0, sw, sh);
        const outB64 = cvs.toDataURL('image/png').split(',')[1] || '';
        if (!outB64) return;
        const after = cfg.after || 'copy';
        if (after === 'editor') {
          this.openCaptureEditor({ b64: outB64, width: sw, height: sh, mode: 'region' });
          post({ cmd: 'store_cropped_capture', b64: outB64, width: sw, height: sh });
        } else {
          post({ cmd: 'editor_export', action: after === 'save' ? 'save' : 'copy_close', b64: outB64 });
        }
      };
      img.src = 'data:image/png;base64,' + cfg.b64;
    },

    closeCaptureEditor() {
      const host = document.getElementById('__nb_editor_host');
      if (host) {
        if (typeof host.__nbCleanup === 'function') host.__nbCleanup();
        else host.remove();
      }
    },

    openCaptureEditor(cfg) {
      this.closeMenu();
      this.closeCaptureOverlay();
      this.closeCaptureEditor();
      const rootHost = document.documentElement || document.body;
      if (!rootHost || !cfg || !cfg.data_url) return;

      const en = cfg.lang === 'en';
      const isLight =
        cfg.theme === 'light' ||
        (cfg.theme === 'system' && window.matchMedia && window.matchMedia('(prefers-color-scheme: light)').matches);

      const T = {
        title: en ? 'Edit screenshot' : 'Chỉnh sửa ảnh chụp màn hình',
        meme: 'Meme',
        undo: en ? 'Undo' : 'Hoàn tác',
        copyClose: en ? 'Copy and close' : 'Sao chép và đóng',
        saveImg: en ? 'Save image' : 'Lưu ảnh',
        topMemePh: en ? 'Top caption...' : 'Chữ phía trên...',
        botMemePh: en ? 'Bottom caption...' : 'Chữ phía dưới...',
        apply: en ? 'Apply' : 'Áp dụng',
        textPh: en ? 'Type note & press Enter...' : 'Nhập chữ rồi Enter...',
        tArrow: en ? 'Arrow' : 'Mũi tên',
        tBlur: en ? 'Blur / Pixelate' : 'Làm mờ vùng',
        tPen: en ? 'Pen' : 'Bút vẽ',
        tHi: en ? 'Highlighter' : 'Bút dạ quang',
        tRect: en ? 'Rectangle' : 'Khung chữ nhật',
        tSticker: en ? 'Sticker' : 'Nhãn dán',
        tText: en ? 'Text' : 'Chèn chữ',
        tCrop: en ? 'Crop image' : 'Cắt ảnh'
      };

      const host = document.createElement('div');
      host.id = '__nb_editor_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:auto;';
      const shadow = host.attachShadow({ mode: 'closed' });
      _bindShadowGlassTips(shadow, isLight ? 'light' : 'dark');

      const pal = isLight
        ? `--win:#f5f7fa;--bar:#eef1f6;--stage:#dfe5ee;--bd:rgba(15,23,42,0.14);--ink:#14171f;--muted:#525d73;--btn-bg:#ffffff;--btn-hov:#e2e8f0;--cta:#14171f;--cta-ink:#ffffff;--sec-bg:#e2e8f0;--sec-ink:#14171f;`
        : `--win:#20232a;--bar:#191c22;--stage:#11141a;--bd:rgba(255,255,255,0.12);--ink:#edf0f5;--muted:#8f9ab0;--btn-bg:#2a2e38;--btn-hov:#353a46;--cta:#edf0f5;--cta-ink:#11141a;--sec-bg:#383d48;--sec-ink:#edf0f5;`;

      const style = document.createElement('style');
      style.textContent = `
        :host { ${pal} font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; user-select:none; }
        .dim {
          position:fixed; inset:0; background:rgba(6,8,13,0.62); backdrop-filter:blur(4px);
          display:flex; align-items:center; justify-content:center; padding:18px;
          animation:dimIn 140ms ease-out;
        }
        @keyframes dimIn { from { opacity:0; } to { opacity:1; } }
        .win {
          width:min(1080px, 92vw); height:min(720px, 88vh);
          background:var(--win); color:var(--ink);
          border:1px solid var(--bd); border-radius:12px;
          box-shadow:0 28px 80px -12px rgba(0,0,0,0.75);
          display:flex; flex-direction:column; overflow:hidden;
          animation:winIn 160ms cubic-bezier(0.16,1,0.3,1);
        }
        .win.max { width:97vw; height:94vh; }
        @keyframes winIn { from { opacity:0; transform:scale(0.985); } to { opacity:1; transform:scale(1); } }

        .titlebar {
          height:38px; padding:0 10px 0 14px; flex-shrink:0;
          background:var(--bar); border-bottom:1px solid var(--bd);
          display:flex; align-items:center; justify-content:space-between; gap:10px;
        }
        .title-left { display:inline-flex; align-items:center; gap:9px; font-size:12.5px; font-weight:500; }
        .win-ctrls { display:inline-flex; align-items:center; gap:4px; }
        .wbtn {
          width:28px; height:26px; border:none; border-radius:6px; background:transparent;
          color:var(--muted); display:inline-flex; align-items:center; justify-content:center; cursor:pointer;
        }
        .wbtn:hover { background:var(--btn-hov); color:var(--ink); }
        .wbtn.cls:hover { background:rgba(220,38,38,0.85); color:#ffffff; }

        .toolbar {
          min-height:48px; padding:6px 14px; flex-shrink:0;
          background:var(--bar); border-bottom:1px solid var(--bd);
          display:flex; align-items:center; justify-content:space-between; gap:10px; flex-wrap:wrap;
        }
        .tb-grp { display:inline-flex; align-items:center; gap:4px; position:relative; }
        .tbtn {
          height:32px; min-width:32px; padding:0 7px; border:1px solid transparent; border-radius:7px;
          background:transparent; color:var(--muted); cursor:pointer;
          display:inline-flex; align-items:center; justify-content:center; gap:5px;
          font-family:inherit; font-size:12px; font-weight:500;
          transition:background-color 110ms ease-out, color 110ms ease-out, border-color 110ms ease-out;
        }
        .tbtn:hover:not(:disabled) { background:var(--btn-hov); color:var(--ink); }
        .tbtn.active { background:var(--btn-bg); color:var(--ink); border-color:var(--bd); box-shadow:0 1px 4px rgba(0,0,0,0.2); }
        .tbtn:disabled { opacity:0.4; cursor:default; }
        .zoom-read { font-size:12px; font-weight:600; color:var(--ink); min-width:38px; text-align:center; font-variant-numeric:tabular-nums; }
        .sep-v { width:1px; height:20px; background:var(--bd); margin:0 4px; }

        .swatches { display:inline-flex; align-items:center; gap:5px; margin-left:4px; }
        .dot {
          width:15px; height:15px; border-radius:50%; border:2px solid transparent; cursor:pointer; padding:0;
        }
        .dot.active { border-color:var(--ink); transform:scale(1.12); }

        .sub-pop {
          position:absolute; top:40px; left:0; z-index:20;
          background:var(--bar); border:1px solid var(--bd); border-radius:10px;
          padding:8px 10px; box-shadow:0 14px 36px rgba(0,0,0,0.55);
          display:none; align-items:center; gap:6px;
        }
        .sub-pop.show { display:inline-flex; }
        .sub-inp {
          width:130px; height:28px; border-radius:6px; border:1px solid var(--bd);
          background:var(--stage); color:var(--ink); padding:0 8px; font-family:inherit; font-size:12px;
        }
        .emoji-btn {
          width:28px; height:28px; border:none; border-radius:6px; background:transparent;
          cursor:pointer; font-size:16px; display:inline-flex; align-items:center; justify-content:center;
        }
        .emoji-btn:hover { background:var(--btn-hov); }

        .stage {
          flex:1; min-height:0; overflow:auto; position:relative;
          background:var(--stage);
          display:flex; align-items:center; justify-content:center; padding:18px;
          scrollbar-width:thin; scrollbar-color:rgba(148,163,184,0.32) transparent;
        }
        .stage::-webkit-scrollbar { width:8px; height:8px; }
        .stage::-webkit-scrollbar-track { background:transparent; }
        .stage::-webkit-scrollbar-thumb { background:rgba(148,163,184,0.28); border-radius:999px; }
        .stage::-webkit-scrollbar-thumb:hover { background:rgba(148,163,184,0.48); }
        .canvas-wrap {
          position:relative; display:inline-block; line-height:0;
          box-shadow:0 14px 44px -8px rgba(0,0,0,0.65);
          border-radius:3px; overflow:hidden;
        }
        #edBase, #edPrev { display:block; }
        #edPrev { position:absolute; inset:0; pointer-events:auto; cursor:crosshair; }
        .txt-float {
          position:absolute; display:none; z-index:10;
          min-width:150px; padding:4px 8px; border-radius:6px;
          background:rgba(15,19,28,0.92); color:#ffffff; border:1px solid #6ba3ff;
          font-family:inherit; font-size:15px; font-weight:600;
        }

        .footer {
          height:54px; padding:0 14px; flex-shrink:0;
          background:var(--bar); border-top:1px solid var(--bd);
          display:flex; align-items:center; justify-content:space-between; gap:12px;
        }
        .dims { font-size:12px; color:var(--muted); font-family:ui-monospace,Consolas,monospace; }
        .foot-btns { display:inline-flex; align-items:center; gap:9px; }
        .fbtn {
          height:34px; padding:0 16px; border-radius:8px; border:1px solid var(--bd);
          background:var(--sec-bg); color:var(--sec-ink);
          font-family:inherit; font-size:12.5px; font-weight:600; cursor:pointer;
          transition:opacity 110ms ease-out, transform 90ms ease-out;
        }
        .fbtn:hover { opacity:0.92; }
        .fbtn:active { transform:scale(0.985); }
        .fbtn.primary { background:var(--cta); color:var(--cta-ink); border-color:transparent; }
      `;

      const wrap = document.createElement('div');
      wrap.className = 'dim';
      _setHtml(wrap, `
        <div class="win" id="edWin" role="dialog" aria-label="${T.title}">
          <div class="titlebar">
            <div class="title-left">
              <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"/><line x1="14.31" y1="8" x2="20.05" y2="17.94"/><line x1="9.69" y1="8" x2="21.17" y2="8"/><line x1="7.38" y1="12" x2="13.12" y2="2.06"/><line x1="9.69" y1="16" x2="3.95" y2="6.06"/><line x1="14.31" y1="16" x2="2.83" y2="16"/><line x1="16.62" y1="12" x2="10.88" y2="21.94"/></svg>
              <span>${T.title}</span>
            </div>
            <div class="win-ctrls">
              <button type="button" class="wbtn" id="edMax" aria-label="Maximize">
                <svg width="12" height="12" viewBox="0 0 12 12"><rect x="1.5" y="1.5" width="9" height="9" rx="1.2" fill="none" stroke="currentColor" stroke-width="1.3"/></svg>
              </button>
              <button type="button" class="wbtn cls" id="edClose" aria-label="Close">
                <svg width="12" height="12" viewBox="0 0 12 12"><line x1="2" y1="2" x2="10" y2="10" stroke="currentColor" stroke-width="1.4"/><line x1="10" y1="2" x2="2" y2="10" stroke="currentColor" stroke-width="1.4"/></svg>
              </button>
            </div>
          </div>

          <div class="toolbar">
            <div class="tb-grp">
              <button type="button" class="tbtn" id="edZOut" aria-label="Zoom out">
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><line x1="8" y1="11" x2="14" y2="11"/></svg>
              </button>
              <span class="zoom-read" id="edZoomVal">100%</span>
              <button type="button" class="tbtn" id="edZIn" aria-label="Zoom in">
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/><line x1="11" y1="8" x2="11" y2="14"/><line x1="8" y1="11" x2="14" y2="11"/></svg>
              </button>
              <span class="sep-v"></span>
              <button type="button" class="tbtn" id="edMemeBtn">
                <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><circle cx="8" cy="13" r="3"/><circle cx="16" cy="13" r="3"/><line x1="11" y1="13" x2="13" y2="13"/><path d="M5 13l1-5"/><path d="M19 13l-1-5"/></svg>
                <span>${T.meme}</span>
              </button>
              <div class="sub-pop" id="edMemePop">
                <input type="text" class="sub-inp" id="edMemeTop" placeholder="${T.topMemePh}" />
                <input type="text" class="sub-inp" id="edMemeBot" placeholder="${T.botMemePh}" />
                <button type="button" class="tbtn active" id="edMemeApply">${T.apply}</button>
              </div>
            </div>

            <div class="tb-grp">
              <button type="button" class="tbtn active" data-tool="arrow" aria-label="${T.tArrow}" data-nb-tip="${T.tArrow}">
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><line x1="5" y1="19" x2="19" y2="5"/><polyline points="9 5 19 5 19 15"/></svg>
              </button>
              <button type="button" class="tbtn" data-tool="blur" aria-label="${T.tBlur}" data-nb-tip="${T.tBlur}">
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M12 2.69l5.66 5.66a8 8 0 1 1-11.31 0z"/></svg>
              </button>
              <button type="button" class="tbtn" data-tool="pen" aria-label="${T.tPen}" data-nb-tip="${T.tPen}">
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M12 19l7-7 3 3-7 7-3-3z"/><path d="M18 13l-1.5-7.5L2 2l3.5 14.5L13 18l5-5z"/></svg>
              </button>
              <button type="button" class="tbtn" data-tool="highlighter" aria-label="${T.tHi}" data-nb-tip="${T.tHi}">
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M9 11l-6 6v3h9l3-3"/><path d="M22 12l-4.6 4.6a2 2 0 0 1-2.8 0l-5.2-5.2a2 2 0 0 1 0-2.8L14 4"/></svg>
              </button>
              <button type="button" class="tbtn" data-tool="rect" aria-label="${T.tRect}" data-nb-tip="${T.tRect}">
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><rect x="4" y="4" width="16" height="16" rx="2"/></svg>
              </button>
              <button type="button" class="tbtn" data-tool="text" aria-label="${T.tText}" data-nb-tip="${T.tText}">
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><polyline points="4 7 4 4 20 4 20 7"/><line x1="9" y1="20" x2="15" y2="20"/><line x1="12" y1="4" x2="12" y2="20"/></svg>
              </button>
              <button type="button" class="tbtn" data-tool="sticker" aria-label="${T.tSticker}" data-nb-tip="${T.tSticker}">
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><circle cx="12" cy="12" r="9"/><path d="M8 14s1.5 2 4 2 4-2 4-2"/><line x1="9" y1="9" x2="9.01" y2="9"/><line x1="15" y1="9" x2="15.01" y2="9"/></svg>
              </button>
              <button type="button" class="tbtn" data-tool="crop" aria-label="${T.tCrop}" data-nb-tip="${T.tCrop}">
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><path d="M6 2v14a2 2 0 0 0 2 2h14"/><path d="M18 22V8a2 2 0 0 0-2-2H2"/></svg>
              </button>
              <div class="sub-pop" id="edStickerPop">
                <button type="button" class="emoji-btn">👍</button>
                <button type="button" class="emoji-btn">✅</button>
                <button type="button" class="emoji-btn">❌</button>
                <button type="button" class="emoji-btn">🔥</button>
                <button type="button" class="emoji-btn">⚠️</button>
                <button type="button" class="emoji-btn">❤️</button>
                <button type="button" class="emoji-btn">😂</button>
                <button type="button" class="emoji-btn">👀</button>
              </div>
              <span class="sep-v"></span>
              <div class="swatches" id="edColors">
                <button type="button" class="dot active" data-col="#ef4444" style="background:#ef4444;" aria-label="Red"></button>
                <button type="button" class="dot" data-col="#fbbf24" style="background:#fbbf24;" aria-label="Amber"></button>
                <button type="button" class="dot" data-col="#22c55e" style="background:#22c55e;" aria-label="Green"></button>
                <button type="button" class="dot" data-col="#38bdf8" style="background:#38bdf8;" aria-label="Blue"></button>
                <button type="button" class="dot" data-col="#ffffff" style="background:#ffffff;" aria-label="White"></button>
              </div>
            </div>

            <div class="tb-grp">
              <button type="button" class="tbtn" id="edUndo" disabled>
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9"><polyline points="9 14 4 9 9 4"/><path d="M20 20v-7a4 4 0 0 0-4-4H4"/></svg>
                <span>${T.undo}</span>
              </button>
            </div>
          </div>

          <div class="stage" id="edStage">
            <div class="canvas-wrap" id="edWrap">
              <canvas id="edBase"></canvas>
              <canvas id="edPrev"></canvas>
              <input type="text" class="txt-float" id="edTxtInp" placeholder="${T.textPh}" />
            </div>
          </div>

          <div class="footer">
            <span class="dims" id="edDims">${cfg.width || 0} × ${cfg.height || 0} px</span>
            <div class="foot-btns">
              <button type="button" class="fbtn" id="edCopyClose">${T.copyClose}</button>
              <button type="button" class="fbtn primary" id="edSaveImg">${T.saveImg}</button>
            </div>
          </div>
        </div>
      `);

      shadow.appendChild(style);
      shadow.appendChild(wrap);
      rootHost.appendChild(host);

      const edWin = wrap.querySelector('#edWin');
      const edStage = wrap.querySelector('#edStage');
      const baseCvs = wrap.querySelector('#edBase');
      const prevCvs = wrap.querySelector('#edPrev');
      const bCtx = baseCvs.getContext('2d');
      const pCtx = prevCvs.getContext('2d');
      const zoomVal = wrap.querySelector('#edZoomVal');
      const dimsEl = wrap.querySelector('#edDims');
      const undoBtn = wrap.querySelector('#edUndo');
      const txtInp = wrap.querySelector('#edTxtInp');
      const memePop = wrap.querySelector('#edMemePop');
      const stickerPop = wrap.querySelector('#edStickerPop');

      let activeTool = 'arrow';
      let activeColor = '#ef4444';
      let activeEmoji = '👍';
      let zoom = 1;
      let modified = false;
      const undoStack = [];

      const syncDims = () => {
        const cw = Math.max(20, Math.round(baseCvs.width * zoom));
        const ch = Math.max(20, Math.round(baseCvs.height * zoom));
        baseCvs.style.width = cw + 'px';
        baseCvs.style.height = ch + 'px';
        prevCvs.style.width = cw + 'px';
        prevCvs.style.height = ch + 'px';
        zoomVal.textContent = Math.round(zoom * 100) + '%';
        dimsEl.textContent = `${baseCvs.width} × ${baseCvs.height} px`;
      };

      const pushUndo = () => {
        try {
          if (undoStack.length >= 20) undoStack.shift();
          undoStack.push({
            w: baseCvs.width,
            h: baseCvs.height,
            data: bCtx.getImageData(0, 0, baseCvs.width, baseCvs.height)
          });
          undoBtn.disabled = false;
        } catch (_) {}
      };

      const doUndo = () => {
        if (!undoStack.length) return;
        const snap = undoStack.pop();
        baseCvs.width = snap.w;
        baseCvs.height = snap.h;
        prevCvs.width = snap.w;
        prevCvs.height = snap.h;
        bCtx.putImageData(snap.data, 0, 0);
        syncDims();
        undoBtn.disabled = undoStack.length === 0;
        modified = undoStack.length > 0;
      };

      const img = new Image();
      img.onload = () => {
        baseCvs.width = img.naturalWidth || cfg.width || 800;
        baseCvs.height = img.naturalHeight || cfg.height || 600;
        prevCvs.width = baseCvs.width;
        prevCvs.height = baseCvs.height;
        bCtx.drawImage(img, 0, 0);
        const sw = Math.max(280, edStage.clientWidth - 44);
        const sh = Math.max(180, edStage.clientHeight - 44);
        zoom = Math.min(1, sw / baseCvs.width, sh / baseCvs.height);
        zoom = Math.max(0.15, Math.floor(zoom * 20) / 20);
        if (baseCvs.height * zoom > sh && zoom > 0.15) zoom = Math.max(0.15, +(zoom - 0.05).toFixed(2));
        syncDims();
      };
      img.src = cfg.data_url;

      const drawArrow = (ctx, x0, y0, x1, y1, col) => {
        const lw = Math.max(3, Math.round(Math.min(baseCvs.width, baseCvs.height) * 0.0045));
        const head = lw * 3.6;
        const ang = Math.atan2(y1 - y0, x1 - x0);
        ctx.save();
        ctx.strokeStyle = col;
        ctx.fillStyle = col;
        ctx.lineWidth = lw;
        ctx.lineCap = 'round';
        ctx.beginPath();
        ctx.moveTo(x0, y0);
        ctx.lineTo(x1 - Math.cos(ang) * head * 0.5, y1 - Math.sin(ang) * head * 0.5);
        ctx.stroke();
        ctx.beginPath();
        ctx.moveTo(x1, y1);
        ctx.lineTo(x1 - head * Math.cos(ang - Math.PI / 6), y1 - head * Math.sin(ang - Math.PI / 6));
        ctx.lineTo(x1 - head * Math.cos(ang + Math.PI / 6), y1 - head * Math.sin(ang + Math.PI / 6));
        ctx.closePath();
        ctx.fill();
        ctx.restore();
      };

      const pixelateBox = (x, y, w, h) => {
        if (w < 6 || h < 6) return;
        const blk = Math.max(8, Math.round(Math.min(w, h) * 0.09));
        const tmp = document.createElement('canvas');
        const tw = Math.max(2, Math.round(w / blk));
        const th = Math.max(2, Math.round(h / blk));
        tmp.width = tw; tmp.height = th;
        const tctx = tmp.getContext('2d');
        tctx.drawImage(baseCvs, x, y, w, h, 0, 0, tw, th);
        bCtx.save();
        bCtx.imageSmoothingEnabled = false;
        bCtx.drawImage(tmp, 0, 0, tw, th, x, y, w, h);
        bCtx.restore();
      };

      const toCanvasXY = (e) => {
        const r = prevCvs.getBoundingClientRect();
        return {
          x: Math.max(0, Math.min(baseCvs.width, (e.clientX - r.left) * (baseCvs.width / (r.width || 1)))),
          y: Math.max(0, Math.min(baseCvs.height, (e.clientY - r.top) * (baseCvs.height / (r.height || 1))))
        };
      };

      let drawing = false;
      let sx = 0, sy = 0;

      prevCvs.addEventListener('mousedown', (e) => {
        if (e.button !== 0) return;
        memePop.classList.remove('show');
        stickerPop.classList.remove('show');
        const pt = toCanvasXY(e);
        if (activeTool === 'text') {
          txtInp.style.display = 'block';
          txtInp.style.left = Math.round(pt.x * zoom) + 'px';
          txtInp.style.top = Math.round(pt.y * zoom) + 'px';
          txtInp.dataset.cx = String(pt.x);
          txtInp.dataset.cy = String(pt.y);
          txtInp.value = '';
          setTimeout(() => txtInp.focus(), 0);
          return;
        }
        if (activeTool === 'sticker') {
          pushUndo();
          const sz = Math.max(32, Math.round(baseCvs.height * 0.065));
          bCtx.save();
          bCtx.font = `${sz}px "Segoe UI Emoji","Apple Color Emoji",sans-serif`;
          bCtx.textAlign = 'center';
          bCtx.textBaseline = 'middle';
          bCtx.fillText(activeEmoji, pt.x, pt.y);
          bCtx.restore();
          modified = true;
          return;
        }
        drawing = true;
        sx = pt.x; sy = pt.y;
        if (activeTool === 'pen' || activeTool === 'highlighter') {
          pushUndo();
          bCtx.save();
          bCtx.strokeStyle = activeColor;
          bCtx.lineCap = 'round';
          bCtx.lineJoin = 'round';
          bCtx.lineWidth = activeTool === 'highlighter' ? 18 : 3.5;
          bCtx.globalAlpha = activeTool === 'highlighter' ? 0.35 : 1.0;
          bCtx.beginPath();
          bCtx.moveTo(sx, sy);
        }
      });

      const onDrawMove = (e) => {
        if (!drawing) return;
        const pt = toCanvasXY(e);
        if (activeTool === 'pen' || activeTool === 'highlighter') {
          bCtx.lineTo(pt.x, pt.y);
          bCtx.stroke();
          modified = true;
          return;
        }
        pCtx.clearRect(0, 0, prevCvs.width, prevCvs.height);
        const x = Math.min(sx, pt.x), y = Math.min(sy, pt.y);
        const w = Math.abs(pt.x - sx), h = Math.abs(pt.y - sy);
        if (activeTool === 'arrow') {
          drawArrow(pCtx, sx, sy, pt.x, pt.y, activeColor);
        } else if (activeTool === 'rect') {
          pCtx.save();
          pCtx.strokeStyle = activeColor;
          pCtx.lineWidth = 3.5;
          pCtx.strokeRect(x, y, w, h);
          pCtx.restore();
        } else if (activeTool === 'blur' || activeTool === 'crop') {
          pCtx.save();
          pCtx.strokeStyle = '#ffffff';
          pCtx.setLineDash([6, 4]);
          pCtx.lineWidth = 2;
          pCtx.strokeRect(x, y, w, h);
          pCtx.restore();
        }
      };

      const onDrawUp = (e) => {
        if (!drawing) return;
        drawing = false;
        const pt = toCanvasXY(e);
        pCtx.clearRect(0, 0, prevCvs.width, prevCvs.height);
        if (activeTool === 'pen' || activeTool === 'highlighter') {
          bCtx.restore();
          return;
        }
        const x = Math.round(Math.min(sx, pt.x)), y = Math.round(Math.min(sy, pt.y));
        const w = Math.round(Math.abs(pt.x - sx)), h = Math.round(Math.abs(pt.y - sy));
        if (w < 6 && h < 6) return;
        if (activeTool === 'arrow') {
          pushUndo();
          drawArrow(bCtx, sx, sy, pt.x, pt.y, activeColor);
          modified = true;
        } else if (activeTool === 'rect') {
          pushUndo();
          bCtx.save();
          bCtx.strokeStyle = activeColor;
          bCtx.lineWidth = 3.5;
          bCtx.strokeRect(x, y, w, h);
          bCtx.restore();
          modified = true;
        } else if (activeTool === 'blur') {
          pushUndo();
          pixelateBox(x, y, w, h);
          modified = true;
        } else if (activeTool === 'crop' && w >= 24 && h >= 24) {
          pushUndo();
          const cut = bCtx.getImageData(x, y, w, h);
          baseCvs.width = w; baseCvs.height = h;
          prevCvs.width = w; prevCvs.height = h;
          bCtx.putImageData(cut, 0, 0);
          syncDims();
          modified = true;
        }
      };

      window.addEventListener('mousemove', onDrawMove, true);
      window.addEventListener('mouseup', onDrawUp, true);

      txtInp.addEventListener('keydown', (e) => {
        if (e.key === 'Enter') {
          e.preventDefault();
          const v = txtInp.value.trim();
          if (v) {
            pushUndo();
            bCtx.save();
            const fsz = Math.max(20, Math.round(baseCvs.height * 0.032));
            bCtx.font = `700 ${fsz}px "Be Vietnam Pro","Segoe UI",sans-serif`;
            bCtx.fillStyle = activeColor;
            bCtx.strokeStyle = 'rgba(0,0,0,0.85)';
            bCtx.lineWidth = 3;
            const cx = parseFloat(txtInp.dataset.cx || '20');
            const cy = parseFloat(txtInp.dataset.cy || '20') + fsz * 0.85;
            bCtx.strokeText(v, cx, cy);
            bCtx.fillText(v, cx, cy);
            bCtx.restore();
            modified = true;
          }
          txtInp.style.display = 'none';
        } else if (e.key === 'Escape') {
          e.stopPropagation();
          txtInp.style.display = 'none';
        }
      });

      wrap.querySelector('#edMemeBtn').onclick = () => {
        stickerPop.classList.remove('show');
        memePop.classList.toggle('show');
      };
      wrap.querySelector('#edMemeApply').onclick = () => {
        const top = wrap.querySelector('#edMemeTop').value.trim().toUpperCase();
        const bot = wrap.querySelector('#edMemeBot').value.trim().toUpperCase();
        if (!top && !bot) return;
        pushUndo();
        const fsz = Math.max(26, Math.round(baseCvs.height * 0.075));
        bCtx.save();
        bCtx.font = `900 ${fsz}px Impact,"Arial Black",sans-serif`;
        bCtx.textAlign = 'center';
        bCtx.fillStyle = '#ffffff';
        bCtx.strokeStyle = '#000000';
        bCtx.lineWidth = Math.max(4, Math.round(fsz * 0.12));
        if (top) { bCtx.strokeText(top, baseCvs.width / 2, fsz + 14); bCtx.fillText(top, baseCvs.width / 2, fsz + 14); }
        if (bot) { bCtx.strokeText(bot, baseCvs.width / 2, baseCvs.height - 18); bCtx.fillText(bot, baseCvs.width / 2, baseCvs.height - 18); }
        bCtx.restore();
        modified = true;
        memePop.classList.remove('show');
      };

      wrap.querySelectorAll('[data-tool]').forEach((b) => {
        b.onclick = () => {
          activeTool = b.dataset.tool;
          wrap.querySelectorAll('[data-tool]').forEach(x => x.classList.toggle('active', x === b));
          memePop.classList.remove('show');
          if (activeTool === 'sticker') stickerPop.classList.toggle('show');
          else stickerPop.classList.remove('show');
        };
      });
      stickerPop.querySelectorAll('.emoji-btn').forEach((eb) => {
        eb.onclick = () => { activeEmoji = eb.textContent; stickerPop.classList.remove('show'); };
      });
      wrap.querySelectorAll('[data-col]').forEach((cb) => {
        cb.onclick = () => {
          activeColor = cb.dataset.col;
          wrap.querySelectorAll('[data-col]').forEach(x => x.classList.toggle('active', x === cb));
        };
      });

      wrap.querySelector('#edZOut').onclick = () => { zoom = Math.max(0.15, +(zoom - 0.1).toFixed(2)); syncDims(); };
      wrap.querySelector('#edZIn').onclick = () => { zoom = Math.min(3.0, +(zoom + 0.1).toFixed(2)); syncDims(); };
      wrap.querySelector('#edMax').onclick = () => edWin.classList.toggle('max');
      undoBtn.onclick = doUndo;

      const exportAction = (act) => {
        let b64 = null;
        if (modified) {
          try {
            b64 = baseCvs.toDataURL('image/png').split(',')[1] || null;
          } catch (_) {}
        }
        if (act === 'copy_close') cleanup();
        post({ cmd: 'editor_export', action: act, b64 });
      };

      wrap.querySelector('#edCopyClose').onclick = () => exportAction('copy_close');
      wrap.querySelector('#edSaveImg').onclick = () => exportAction('save');

      const onKey = (e) => {
        if (e.key === 'Escape') { e.preventDefault(); cleanup(); }
        else if (e.ctrlKey && e.key.toLowerCase() === 'z') { e.preventDefault(); doUndo(); }
        else if (e.ctrlKey && e.key.toLowerCase() === 'c' && shadow.activeElement !== txtInp) { e.preventDefault(); exportAction('copy_close'); }
        else if (e.ctrlKey && e.key.toLowerCase() === 's') { e.preventDefault(); exportAction('save'); }
      };

      const cleanup = () => {
        drawing = false;
        document.removeEventListener('keydown', onKey, true);
        window.removeEventListener('mousemove', onDrawMove, true);
        window.removeEventListener('mouseup', onDrawUp, true);
        if (host.isConnected) host.remove();
      };
      host.__nbCleanup = cleanup;
      wrap.querySelector('#edClose').onclick = cleanup;
      wrap.addEventListener('mousedown', (e) => { if (e.target === wrap) cleanup(); });
      document.addEventListener('keydown', onKey, true);
    },

    closeOmniPopup() {
      const h = document.getElementById('__nb_omni_host');
      if (h) h.remove();
    },

    showOmniPopup(cfg) {
      this.closeOmniPopup();
      const items = (cfg && cfg.items) || [];
      if (!items.length) return;
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;

      const host = document.createElement('div');
      host.id = '__nb_omni_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483645;pointer-events:none;';
      const shadow = host.attachShadow({ mode: 'closed' });
      const vw = window.innerWidth || 1280;
      const w = Math.max(360, Math.min(cfg.width || 560, vw - 16));
      const left = Math.max(8, Math.min(Math.round(cfg.x || 160), vw - w - 8));

      const OMNI_IC = {
        bookmark: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/></svg>',
        history: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><circle cx="12" cy="12" r="9"/><polyline points="12 7 12 12 15 14"/></svg>',
        search: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><circle cx="11" cy="11" r="8"/><line x1="21" y1="21" x2="16.65" y2="16.65"/></svg>',
        hub: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><polygon points="13 2 3 14 12 14 11 22 21 10 12 10 13 2"/></svg>',
        url: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8"><circle cx="12" cy="12" r="10"/><line x1="2" y1="12" x2="22" y2="12"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/></svg>'
      };

      const style = document.createElement('style');
      style.textContent = `
        :host { ${_glassPalette(cfg.theme)} font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }
        .pop {
          position:fixed; top:4px; left:${left}px; width:${w}px; pointer-events:auto;
          background:var(--bg); border:1px solid var(--bd); border-radius:12px; padding:6px;
          backdrop-filter:blur(18px) saturate(1.4); box-shadow:var(--sh); color:var(--ink);
          animation:op 110ms cubic-bezier(0.16,1,0.3,1);
        }
        @keyframes op { from { opacity:0; transform:translateY(-4px); } to { opacity:1; transform:none; } }
        .row {
          width:100%; display:flex; align-items:center; gap:10px; padding:8px 10px;
          border:none; border-radius:8px; background:transparent; color:var(--ink);
          font-family:inherit; font-size:13px; text-align:left; cursor:pointer;
        }
        .row:hover, .row.sel { background:var(--hov); }
        .ic { color:var(--muted); display:inline-flex; flex-shrink:0; }
        .row.sel .ic { color:var(--accent); }
        .main { flex:1; min-width:0; display:flex; align-items:baseline; gap:8px; }
        .ttl { font-weight:500; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; max-width:52%; }
        .sub { color:var(--muted); font-size:12px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; flex:1; }
        .bdg { font-size:11px; color:var(--muted); padding:2px 7px; border-radius:5px; background:var(--sep); flex-shrink:0; }
      `;
      const box = document.createElement('div');
      box.className = 'pop';
      for (let i = 0; i < items.length; i++) {
        const it = items[i];
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'row' + (cfg.selected === i ? ' sel' : '');
        _setHtml(b, `<span class="ic"></span><span class="main"><span class="ttl"></span><span class="sub"></span></span>${it.badge ? '<span class="bdg"></span>' : ''}`);
        const icSpan = b.querySelector('.ic');
        let itemHost = '';
        if (it.kind !== 'search' && it.kind !== 'hub') {
          try { itemHost = new URL(it.url || '').hostname; } catch (_) {}
        }
        if (itemHost && itemHost !== '127.0.0.1' && itemHost !== 'localhost') {
          const fav = document.createElement('img');
          fav.width = 14; fav.height = 14; fav.alt = '';
          fav.style.cssText = 'border-radius:3px;display:block;object-fit:contain;';
          fav.src = `https://www.google.com/s2/favicons?domain=${encodeURIComponent(itemHost)}&sz=32`;
          fav.onerror = () => { _setHtml(icSpan, OMNI_IC[it.kind] || OMNI_IC.url); };
          icSpan.appendChild(fav);
        } else {
          _setHtml(icSpan, OMNI_IC[it.kind] || OMNI_IC.url);
        }
        b.querySelector('.ttl').textContent = it.title || it.url;
        b.querySelector('.sub').textContent = it.hint || it.url;
        if (it.badge) b.querySelector('.bdg').textContent = it.badge;
        b.onmousedown = (e) => {
          e.preventDefault();
          e.stopPropagation();
          this.closeOmniPopup();
          post({ cmd: 'omni_pick', url: it.url });
        };
        box.appendChild(b);
      }
      shadow.appendChild(style);
      shadow.appendChild(box);
      rootHost.appendChild(host);
    },

    closeDownloadsPopover() {
      const h = document.getElementById('__nb_dl_host');
      if (h) h.remove();
    },

    refreshDownloadsPopover(cfg) {
      const existing = document.getElementById('__nb_dl_host');
      if (existing && typeof existing.__nbUpdate === 'function') {
        existing.__nbUpdate(cfg || {});
      }
    },

    showDownloadsPopover(cfg) {
      cfg = cfg || {};
      const toggleSame = !!cfg.toggle && !!document.getElementById('__nb_dl_host');
      const existing = document.getElementById('__nb_dl_host');
      if (toggleSame) {
        this.closeDownloadsPopover();
        return;
      }
      if (!cfg.toggle && existing && typeof existing.__nbUpdate === 'function') {
        existing.__nbUpdate(cfg);
        return;
      }
      this.closeDownloadsPopover();
      this.closeMenu();
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;

      const host = document.createElement('div');
      host.id = '__nb_dl_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483646;pointer-events:auto;';
      const shadow = host.attachShadow({ mode: 'closed' });
      _bindShadowGlassTips(shadow, cfg.theme);

      const style = document.createElement('style');
      style.textContent = `
        :host { ${_glassPalette(cfg.theme)} font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }
        .back { position:fixed; inset:0; }
        .pop {
          position:fixed; top:6px; right:14px; width:min(368px, calc(100vw - 24px));
          background:var(--bg); border:1px solid var(--bd); border-radius:14px;
          backdrop-filter:blur(18px) saturate(1.4); box-shadow:var(--sh); color:var(--ink);
          overflow:hidden; animation:dlIn 140ms cubic-bezier(0.16,1,0.3,1);
        }
        @keyframes dlIn { from { opacity:0; transform:translateY(-6px) scale(0.985); } to { opacity:1; transform:none; } }
        .hd { display:flex; align-items:center; justify-content:space-between; padding:12px 14px; border-bottom:1px solid var(--sep); font-weight:600; font-size:13.5px; }
        .list { max-height:330px; overflow-y:auto; padding:6px; display:flex; flex-direction:column; gap:4px; }
        .row { padding:9px 10px; border-radius:9px; display:flex; align-items:center; gap:10px; }
        .row:hover { background:var(--hov); }
        .meta { flex:1; min-width:0; }
        .name { font-size:13px; font-weight:500; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
        .info { font-size:11.5px; color:var(--muted); margin-top:2px; font-variant-numeric:tabular-nums; }
        .bar { height:3px; background:var(--sep); border-radius:3px; margin-top:5px; overflow:hidden; }
        .bar > i { display:block; height:100%; background:var(--accent); transition:width 120ms linear; }
        .acts { display:inline-flex; align-items:center; gap:5px; flex-shrink:0; }
        .abtn {
          border:1px solid var(--bd); background:transparent; color:var(--ink);
          border-radius:7px; padding:4px 8px; font-size:11.5px; font-weight:500; cursor:pointer;
          font-family:inherit; display:inline-flex; align-items:center; gap:4px;
        }
        .abtn:hover { background:var(--hov); }
        .empty { padding:24px 14px; text-align:center; color:var(--muted); font-size:12.5px; }
        .ft { border-top:1px solid var(--sep); padding:8px 12px; display:flex; justify-content:flex-end; }
        .all { border:none; background:transparent; color:var(--accent); font-family:inherit; font-size:12.5px; font-weight:600; cursor:pointer; padding:4px 8px; border-radius:6px; }
        .all:hover { background:var(--hov); }
      `;

      const fmtB = (b) => {
        if (!b || b <= 0) return '0 KB';
        const u = ['B', 'KB', 'MB', 'GB'];
        let i = 0, v = b;
        while (v >= 1024 && i < 3) { v /= 1024; i++; }
        return v.toFixed(i === 0 ? 0 : 1) + ' ' + u[i];
      };

      const back = document.createElement('div');
      back.className = 'back';
      back.onmousedown = () => this.closeDownloadsPopover();

      const pop = document.createElement('div');
      pop.className = 'pop';
      _setHtml(pop, `<div class="hd"><span class="hd-t"></span></div><div class="list"></div><div class="ft"><button type="button" class="all"></button></div>`);
      const hdText = pop.querySelector('.hd-t');
      const listEl = pop.querySelector('.list');
      const allBtn = pop.querySelector('.all');
      allBtn.onclick = () => { this.closeDownloadsPopover(); post({ cmd: 'dl_action', sub: 'all' }); };

      const renderItems = (nextCfg) => {
        const en = ((nextCfg && nextCfg.lang) || window.__nb_lang) === 'en';
        const items = (nextCfg && nextCfg.items) || [];
        if (nextCfg && nextCfg.theme) {
          host.style.cssText = 'position:fixed;inset:0;z-index:2147483646;pointer-events:auto;';
          style.textContent = style.textContent.replace(/:host \{[^}]*\}/, `:host { ${_glassPalette(nextCfg.theme)} font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }`);
        }
        hdText.textContent = en ? 'Downloads' : 'Tải xuống gần đây';
        allBtn.textContent = en ? 'Show all downloads (Ctrl+J)' : 'Xem toàn bộ (Ctrl+J)';
        _setHtml(listEl, '');
        if (!items.length) {
          _setHtml(listEl, `<div class="empty">${en ? 'No downloads yet.' : 'Chưa có tệp tải xuống nào.'}</div>`);
          return;
        }
        for (const d of items.slice(0, 6)) {
          const row = document.createElement('div');
          row.className = 'row';
          const hasTotal = d.total_bytes > 0;
          const pct = hasTotal ? Math.min(100, Math.round((d.received_bytes / d.total_bytes) * 100)) : 0;
          const stTxt = d.state === 'completed'
            ? fmtB(d.total_bytes || d.received_bytes)
            : d.state === 'interrupted'
              ? (en ? 'Interrupted' : 'Bị gián đoạn')
              : d.state === 'paused'
                ? (en ? 'Paused' : 'Tạm dừng')
                : hasTotal
                  ? `${fmtB(d.received_bytes)} / ${fmtB(d.total_bytes)} · ${pct}%`
                  : fmtB(d.received_bytes);
          const barHtml = d.state === 'in_progress'
            ? (hasTotal
                ? `<div class="bar"><i style="width:${pct}%"></i></div>`
                : '<div class="bar"><i style="width:38%;opacity:0.75"></i></div>')
            : '';
          _setHtml(row, `<div class="meta"><div class="name"></div><div class="info"></div>${barHtml}</div><div class="acts"></div>`);
          row.querySelector('.name').textContent = d.file_name || 'file';
          row.querySelector('.info').textContent = stTxt;
          const acts = row.querySelector('.acts');
          if (d.state === 'completed' && d.path) {
            const openBtn = document.createElement('button');
            openBtn.type = 'button'; openBtn.className = 'abtn';
            const isCrx = (d.file_name || '').toLowerCase().endsWith('.crx');
            openBtn.textContent = isCrx ? (en ? 'Installed' : 'Đã tự cài') : (en ? 'Open' : 'Mở tệp');
            openBtn.onclick = () => { this.closeDownloadsPopover(); post({ cmd: 'dl_action', sub: 'open', path: d.path }); };
            acts.appendChild(openBtn);
          }
          if (d.path) {
            const fldBtn = document.createElement('button');
            fldBtn.type = 'button'; fldBtn.className = 'abtn';
            fldBtn.dataset.nbTip = en ? 'Show in folder' : 'Mở thư mục chứa tệp';
            fldBtn.textContent = en ? 'Folder' : 'Thư mục';
            fldBtn.onclick = () => { this.closeDownloadsPopover(); post({ cmd: 'dl_action', sub: 'folder', path: d.path }); };
            acts.appendChild(fldBtn);
          }
          listEl.appendChild(row);
        }
      };

      host.__nbUpdate = renderItems;
      renderItems(cfg);
      shadow.appendChild(style);
      shadow.appendChild(back);
      shadow.appendChild(pop);
      rootHost.appendChild(host);
    },

    closeExtensionsPopover() {
      const h = document.getElementById('__nb_ext_host');
      if (h) h.remove();
    },

    refreshExtensionsPopover(cfg) {
      const existing = document.getElementById('__nb_ext_host');
      if (existing && typeof existing.__nbUpdate === 'function') {
        existing.__nbUpdate(cfg || {});
      }
    },

    showExtensionsPopover(cfg) {
      cfg = cfg || {};
      const existing = document.getElementById('__nb_ext_host');
      if (cfg.toggle && existing) {
        this.closeExtensionsPopover();
        return;
      }
      if (!cfg.toggle && existing && typeof existing.__nbUpdate === 'function') {
        existing.__nbUpdate(cfg);
        return;
      }
      this.closeExtensionsPopover();
      this.closeDownloadsPopover();
      this.closeMenu();
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;

      const host = document.createElement('div');
      host.id = '__nb_ext_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483646;pointer-events:auto;';
      const shadow = host.attachShadow({ mode: 'closed' });
      _bindShadowGlassTips(shadow, cfg.theme);

      const style = document.createElement('style');
      style.textContent = `
        :host { ${_glassPalette(cfg.theme)} font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }
        .back { position:fixed; inset:0; }
        .pop {
          position:fixed; top:6px; right:18px; width:min(368px, calc(100vw - 24px));
          background:var(--bg); border:1px solid var(--bd); border-radius:16px;
          backdrop-filter:blur(20px) saturate(1.4); box-shadow:var(--sh); color:var(--ink);
          overflow:hidden; animation:extIn 140ms cubic-bezier(0.16,1,0.3,1);
        }
        @keyframes extIn { from { opacity:0; transform:translateY(-6px) scale(0.985); } to { opacity:1; transform:none; } }
        .hd { display:flex; align-items:center; justify-content:space-between; padding:12px 14px; border-bottom:1px solid var(--sep); font-weight:700; font-size:13.5px; }
        .hd-cnt { font-size:11.5px; font-weight:600; color:var(--muted); background:var(--hov); padding:2px 7px; border-radius:999px; font-variant-numeric:tabular-nums; }
        .list { max-height:340px; overflow-y:auto; padding:6px; display:flex; flex-direction:column; gap:3px; }
        .row { padding:8px 9px; border-radius:11px; display:flex; align-items:center; gap:10px; transition:background-color 110ms ease-out; }
        .row:hover { background:var(--hov); }
        .main-btn { flex:1; min-width:0; border:none; background:transparent; color:inherit; font-family:inherit; display:flex; align-items:center; gap:10px; padding:0; cursor:pointer; text-align:left; }
        .ico { width:30px; height:30px; border-radius:8px; background:var(--hov); border:1px solid var(--bd); display:inline-flex; align-items:center; justify-content:center; flex-shrink:0; overflow:hidden; color:var(--muted); }
        .ico img { width:20px; height:20px; object-fit:contain; display:block; }
        .meta { flex:1; min-width:0; }
        .name { font-size:13px; font-weight:600; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; color:var(--ink); }
        .sub { font-size:11.5px; color:var(--muted); margin-top:1px; font-variant-numeric:tabular-nums; }
        .acts { display:inline-flex; align-items:center; gap:4px; flex-shrink:0; }
        .ibtn {
          width:28px; height:28px; border:1px solid transparent; border-radius:8px; background:transparent;
          color:var(--muted); cursor:pointer; display:inline-flex; align-items:center; justify-content:center; padding:0;
          transition:background-color 110ms ease-out, color 110ms ease-out, border-color 110ms ease-out;
        }
        .ibtn:hover { background:var(--hov); color:var(--ink); border-color:var(--bd); }
        .ibtn.pinned { color:var(--accent); background:color-mix(in oklab, var(--accent) 14%, transparent); border-color:color-mix(in oklab, var(--accent) 32%, transparent); }
        .ibtn.danger:hover { color:var(--danger); background:var(--danger-bg); border-color:transparent; }
        .sw { position:relative; width:32px; height:18px; display:inline-flex; align-items:center; cursor:pointer; margin:0 2px; }
        .sw input { position:absolute; opacity:0; inset:0; margin:0; cursor:pointer; }
        .sw-tr { width:32px; height:18px; border-radius:999px; background:var(--sep); border:1px solid var(--bd); position:relative; transition:background-color 130ms ease-out; }
        .sw-th { width:12px; height:12px; border-radius:50%; background:var(--muted); position:absolute; top:2px; left:2px; transition:transform 130ms cubic-bezier(0.22,1,0.36,1), background-color 130ms ease-out; }
        .sw input:checked + .sw-tr { background:var(--accent); border-color:var(--accent); }
        .sw input:checked + .sw-tr .sw-th { transform:translateX(14px); background:#ffffff; }
        .empty { padding:24px 16px; text-align:center; color:var(--muted); font-size:12.5px; line-height:1.5; }
        .ft { border-top:1px solid var(--sep); padding:8px 10px; display:flex; align-items:center; justify-content:space-between; gap:6px; }
        .fbtn { border:1px solid var(--bd); background:transparent; color:var(--ink); font-family:inherit; font-size:12px; font-weight:600; cursor:pointer; padding:6px 10px; border-radius:9px; display:inline-flex; align-items:center; gap:6px; }
        .fbtn:hover { background:var(--hov); }
        .fbtn.pri { background:var(--accent); border-color:var(--accent); color:#ffffff; }
        .fbtn.pri:hover { filter:brightness(1.08); }
      `;

      const back = document.createElement('div');
      back.className = 'back';
      back.onmousedown = () => this.closeExtensionsPopover();

      const pop = document.createElement('div');
      pop.className = 'pop';
      _setHtml(pop, '<div class="hd"><span class="hd-t"></span><span class="hd-cnt">0</span></div><div class="list"></div><div class="ft"><button type="button" class="fbtn" id="extManageBtn"></button><button type="button" class="fbtn pri" id="extStoreBtn"></button></div>');
      const hdTitle = pop.querySelector('.hd-t');
      const hdCnt = pop.querySelector('.hd-cnt');
      const listEl = pop.querySelector('.list');
      const manageBtn = pop.querySelector('#extManageBtn');
      const storeBtn = pop.querySelector('#extStoreBtn');

      manageBtn.onclick = () => { this.closeExtensionsPopover(); post({ cmd: 'ext_pop_action', sub: 'manage' }); };
      storeBtn.onclick = () => { this.closeExtensionsPopover(); post({ cmd: 'ext_pop_action', sub: 'store' }); };

      const puzzleSvg = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M19.439 7.85c-.049.322.059.648.289.878l1.568 1.568c.47.47.706 1.087.706 1.704s-.235 1.233-.706 1.704l-1.611 1.611a.98.98 0 0 1-.837.276c-.47-.07-.802-.48-.968-.925a2.501 2.501 0 1 0-3.214 3.214c.446.166.855.497.925.968a.979.979 0 0 1-.276.837l-1.61 1.61a2.404 2.404 0 0 1-1.705.707 2.402 2.402 0 0 1-1.704-.706l-1.568-1.568a1.026 1.026 0 0 0-.877-.29c-.493.074-.84.504-1.02.968a2.5 2.5 0 1 1-3.237-3.237c.464-.18.894-.527.967-1.02a1.026 1.026 0 0 0-.289-.877l-1.568-1.568A2.402 2.402 0 0 1 1.998 12c0-.617.236-1.234.706-1.704L4.23 8.77c.24-.24.581-.353.917-.303.515.077.877.528 1.073 1.01a2.5 2.5 0 1 0 3.259-3.259c-.482-.196-.933-.558-1.01-1.073-.05-.336.062-.676.303-.917l1.525-1.525A2.402 2.402 0 0 1 12 1.998c.617 0 1.234.236 1.704.706l1.568 1.568c.23.23.556.338.877.29.493-.074.84-.504 1.02-.968a2.5 2.5 0 1 1 3.237 3.237c-.464.18-.894.527-.967 1.02Z"/></svg>';
      const pinSvg = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><line x1="12" y1="17" x2="12" y2="22"/><path d="M5 17h14v-1.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V6h1a2 2 0 0 0 0-4H8a2 2 0 0 0 0 4h1v4.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24Z"/></svg>';
      const optSvg = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.6.77 1 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/></svg>';

      const renderList = (nextCfg) => {
        const en = ((nextCfg && nextCfg.lang) || window.__nb_lang) === 'en';
        const items = (nextCfg && nextCfg.items) || [];
        const port = (nextCfg && nextCfg.port) || 9333;
        if (nextCfg && nextCfg.theme) {
          style.textContent = style.textContent.replace(/:host \{[^}]*\}/, `:host { ${_glassPalette(nextCfg.theme)} font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }`);
        }
        hdTitle.textContent = en ? 'Extensions' : 'Tiện ích mở rộng';
        hdCnt.textContent = String(items.length);
        manageBtn.textContent = en ? 'Manage extensions' : 'Quản lý tiện ích';
        storeBtn.textContent = en ? 'Chrome Web Store' : 'Cửa hàng Chrome';
        _setHtml(listEl, '');
        if (!items.length) {
          _setHtml(listEl, `<div class="empty">${en ? 'No extensions installed yet.<br>Install directly from Chrome Web Store with 1 click!' : 'Chưa cài tiện ích nào.<br>Mở Cửa hàng Chrome để bấm cài 1 chạm!'}</div>`);
          return;
        }
        for (const ext of items) {
          const row = document.createElement('div');
          row.className = 'row';
          const mainBtn = document.createElement('button');
          mainBtn.type = 'button';
          mainBtn.className = 'main-btn';
          const ico = document.createElement('span');
          ico.className = 'ico';
          if (ext.icon_rel_path) {
            const img = document.createElement('img');
            img.alt = '';
            img.src = `http://127.0.0.1:${port}/v1/browser/extensions/icon?id=${encodeURIComponent(ext.id)}`;
            img.onerror = () => _setHtml(ico, puzzleSvg);
            ico.appendChild(img);
          } else {
            _setHtml(ico, puzzleSvg);
          }
          const meta = document.createElement('div');
          meta.className = 'meta';
          const nm = document.createElement('div');
          nm.className = 'name';
          nm.textContent = ext.name || ext.id;
          const sub = document.createElement('div');
          sub.className = 'sub';
          sub.textContent = `v${ext.version || '1.0'} · ${ext.enabled !== false ? (en ? 'Active' : 'Đang bật') : (en ? 'Off' : 'Đã tắt')}`;
          meta.appendChild(nm);
          meta.appendChild(sub);
          mainBtn.appendChild(ico);
          mainBtn.appendChild(meta);
          mainBtn.onclick = () => {
            this.closeExtensionsPopover();
            post({ cmd: 'ext_pop_action', sub: 'popup', id: ext.id });
          };

          const acts = document.createElement('div');
          acts.className = 'acts';

          const pinBtn = document.createElement('button');
          pinBtn.type = 'button';
          pinBtn.className = 'ibtn' + (ext.pinned !== false ? ' pinned' : '');
          pinBtn.dataset.nbTip = ext.pinned !== false
            ? (en ? 'Unpin from toolbar' : 'Bỏ ghim khỏi thanh công cụ')
            : (en ? 'Pin to toolbar' : 'Ghim lên thanh công cụ');
          _setHtml(pinBtn, pinSvg);
          pinBtn.onclick = () => {
            const nextPin = !(ext.pinned !== false);
            ext.pinned = nextPin;
            pinBtn.classList.toggle('pinned', nextPin);
            pinBtn.dataset.nbTip = nextPin
              ? (en ? 'Unpin from toolbar' : 'Bỏ ghim khỏi thanh công cụ')
              : (en ? 'Pin to toolbar' : 'Ghim lên thanh công cụ');
            post({ cmd: 'ext_pop_action', sub: 'pin', id: ext.id, pinned: nextPin });
          };
          acts.appendChild(pinBtn);

          if (ext.options_path) {
            const optBtn = document.createElement('button');
            optBtn.type = 'button';
            optBtn.className = 'ibtn';
            optBtn.dataset.nbTip = en ? 'Extension options' : 'Tuỳ chọn tiện ích';
            _setHtml(optBtn, optSvg);
            optBtn.onclick = () => {
              this.closeExtensionsPopover();
              post({ cmd: 'ext_pop_action', sub: 'options', id: ext.id });
            };
            acts.appendChild(optBtn);
          }

          const sw = document.createElement('label');
          sw.className = 'sw';
          sw.dataset.nbTip = en ? 'Enable / Disable' : 'Bật / Tắt';
          const chk = document.createElement('input');
          chk.type = 'checkbox';
          chk.checked = ext.enabled !== false;
          chk.onchange = () => {
            post({ cmd: 'ext_pop_action', sub: 'toggle', id: ext.id, enabled: chk.checked });
          };
          const tr = document.createElement('span');
          tr.className = 'sw-tr';
          const th = document.createElement('span');
          th.className = 'sw-th';
          tr.appendChild(th);
          sw.appendChild(chk);
          sw.appendChild(tr);
          acts.appendChild(sw);

          row.appendChild(mainBtn);
          row.appendChild(acts);
          listEl.appendChild(row);
        }
      };

      host.__nbUpdate = renderList;
      renderList(cfg);
      shadow.appendChild(style);
      shadow.appendChild(back);
      shadow.appendChild(pop);
      rootHost.appendChild(host);
    },

    closeReaderMode() {
      const h = document.getElementById('__nb_reader_host');
      if (h) {
        if (typeof h.__nbCleanup === 'function') h.__nbCleanup();
        else h.remove();
      }
    },

    toggleReaderMode(cfg) {
      if (document.getElementById('__nb_reader_host')) {
        this.closeReaderMode();
        return;
      }
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;
      const en = (cfg && cfg.lang ? cfg.lang : window.__nb_lang) === 'en';
      const initPaper = _isLightMode(cfg && cfg.theme) ? 'light' : 'dark';

      // Score best readable container
      let best = document.querySelector('article, [role="main"] article, main, [role="main"]');
      if (!best || (best.innerText || '').trim().length < 220) {
        let bestScore = 0;
        for (const c of document.querySelectorAll('article, main, section, div')) {
          const pCount = c.querySelectorAll('p').length;
          const txtLen = (c.innerText || '').trim().length;
          const score = pCount * 90 + Math.min(txtLen, 6000) * 0.2;
          if (pCount >= 2 && score > bestScore) { bestScore = score; best = c; }
        }
      }
      if (!best) best = document.body;

      const clone = best.cloneNode(true);
      clone.querySelectorAll('script, style, nav, aside, footer, form, iframe, button, input, .ad, [aria-hidden="true"]').forEach(n => n.remove());
      const blocks = [];
      const seen = new Set();
      for (const el of clone.querySelectorAll('h1,h2,h3,h4,p,li,pre,blockquote,figure img,p img,article img')) {
        if (el.tagName === 'IMG') {
          const src = el.getAttribute('src') || el.src;
          if (src && !src.startsWith('data:image/gif') && (el.naturalWidth === 0 || el.naturalWidth > 120)) {
            blocks.push(`<figure><img src="${src.replace(/"/g, '&quot;')}" alt="" /></figure>`);
          }
          continue;
        }
        const t = (el.innerText || el.textContent || '').replace(/\s+/g, ' ').trim();
        if (!t || t.length < 2 || seen.has(t)) continue;
        seen.add(t);
        const tag = el.tagName.toLowerCase();
        const safe = t.replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;');
        if (tag === 'pre') blocks.push(`<pre><code>${safe}</code></pre>`);
        else if (tag === 'li') blocks.push(`<p class="li">• ${safe}</p>`);
        else if (['h1','h2','h3','h4','blockquote'].includes(tag)) blocks.push(`<${tag}>${safe}</${tag}>`);
        else blocks.push(`<p>${safe}</p>`);
        if (blocks.length > 400) break;
      }
      const words = seen.size ? Array.from(seen).join(' ').split(/\s+/).length : 0;
      const mins = Math.max(1, Math.round(words / 220));

      const host = document.createElement('div');
      host.id = '__nb_reader_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483644;pointer-events:auto;';
      const shadow = host.attachShadow({ mode: 'closed' });

      const style = document.createElement('style');
      style.textContent = `
        :host { display:block; font-family:"Be Vietnam Pro","Segoe UI",Georgia,serif; }
        .wrap {
          position:fixed; inset:0; overflow-y:auto; padding:0 20px 80px;
          --bg:#101013; --ink:#f4f4f6; --muted:#8f8f9b; --card:#17171c; --bd:rgba(255,255,255,0.095);
          background:var(--bg); color:var(--ink); transition:background-color 140ms, color 140ms;
        }
        .wrap[data-paper="light"] { --bg:#fafbfc; --ink:#171a21; --muted:#5a6375; --card:#eef1f6; --bd:rgba(0,0,0,0.09); }
        .wrap[data-paper="sepia"] { --bg:#f5eedc; --ink:#3b2e1e; --muted:#7c6a53; --card:#eadfc8; --bd:rgba(70,50,20,0.12); }
        .bar {
          position:sticky; top:0; z-index:5; max-width:740px; margin:14px auto 26px;
          display:flex; align-items:center; justify-content:space-between; gap:10px; flex-wrap:wrap;
          padding:8px 14px; border-radius:12px; background:var(--card); border:1px solid var(--bd);
          backdrop-filter:blur(12px);
        }
        .grp { display:inline-flex; align-items:center; gap:6px; font-family:"Be Vietnam Pro","Segoe UI",sans-serif; font-size:12.5px; }
        .rbtn {
          border:1px solid var(--bd); background:transparent; color:var(--ink); border-radius:7px;
          padding:5px 10px; font-size:12px; font-weight:600; cursor:pointer; font-family:inherit;
        }
        .rbtn.on, .rbtn:hover { background:var(--bg); }
        .article { max-width:68ch; margin:0 auto; font-size:18px; line-height:1.78; }
        .article.serif { font-family:Georgia,"Times New Roman",serif; }
        .article h1.doc-t { font-size:30px; line-height:1.25; margin:0 0 8px; font-weight:700; }
        .doc-meta { font-size:13px; color:var(--muted); margin-bottom:26px; font-family:"Be Vietnam Pro",sans-serif; }
        .article h1,.article h2,.article h3 { line-height:1.35; margin:24px 0 10px; }
        .article p { margin:0 0 16px; }
        .article blockquote { border-left:3px solid var(--muted); margin:16px 0; padding:6px 16px; color:var(--muted); }
        .article pre { background:var(--card); border:1px solid var(--bd); padding:12px; border-radius:8px; overflow-x:auto; font-size:14px; }
        .article figure { margin:18px 0; text-align:center; }
        .article img { max-width:100%; border-radius:10px; height:auto; }
      `;
      const wrap = document.createElement('div');
      wrap.className = 'wrap';
      wrap.dataset.paper = initPaper;
      const safeTitle = (document.title || location.hostname).replace(/&/g,'&amp;').replace(/</g,'&lt;');
      const bookSvg = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M2 3h6a4 4 0 0 1 4 4v14a3 3 0 0 0-3-3H2z"/><path d="M22 3h-6a4 4 0 0 0-4 4v14a3 3 0 0 1 3-3h7z"/></svg>';
      const xSvg = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>';
      _setHtml(wrap, `
        <div class="bar">
          <div class="grp" style="gap:8px;">
            <span style="display:inline-flex;opacity:0.85;">${bookSvg}</span>
            <span>${en ? 'Reader Mode' : 'Đọc sạch'} · ~${mins} ${en ? 'min' : 'phút'}</span>
          </div>
          <div class="grp">
            <button type="button" class="rbtn" data-p="dark">${en ? 'Dark' : 'Tối'}</button>
            <button type="button" class="rbtn" data-p="sepia">Sepia</button>
            <button type="button" class="rbtn" data-p="light">${en ? 'Light' : 'Sáng'}</button>
            <button type="button" class="rbtn" id="rSm">A-</button>
            <button type="button" class="rbtn" id="rLg">A+</button>
            <button type="button" class="rbtn" id="rFont">Serif</button>
            <button type="button" class="rbtn" id="rCls" style="display:inline-flex;align-items:center;gap:5px;">${xSvg}<span>${en ? 'Exit' : 'Thoát'}</span></button>
          </div>
        </div>
        <div class="article" id="rArt">
          <h1 class="doc-t">${safeTitle}</h1>
          <div class="doc-meta">${location.hostname}</div>
          ${blocks.length ? blocks.join('') : `<p>${en ? 'No main article body detected on this page.' : 'Không phát hiện đoạn bài viết dài trên trang này.'}</p>`}
        </div>
      `);
      const art = wrap.querySelector('#rArt');
      let fsz = 18;
      wrap.querySelectorAll('[data-p]').forEach(b => {
        if (b.dataset.p === initPaper) b.classList.add('on');
        b.onclick = () => {
          wrap.dataset.paper = b.dataset.p;
          wrap.querySelectorAll('[data-p]').forEach(x => x.classList.toggle('on', x === b));
        };
      });
      wrap.querySelector('#rSm').onclick = () => { fsz = Math.max(14, fsz - 2); art.style.fontSize = fsz + 'px'; };
      wrap.querySelector('#rLg').onclick = () => { fsz = Math.min(26, fsz + 2); art.style.fontSize = fsz + 'px'; };
      wrap.querySelector('#rFont').onclick = (e) => { art.classList.toggle('serif'); e.target.classList.toggle('on'); };
      const onKey = (e) => { if (e.key === 'Escape') { e.preventDefault(); cleanup(); } };
      const cleanup = () => {
        document.removeEventListener('keydown', onKey, true);
        if (host.isConnected) host.remove();
        post({ cmd: 'tab_tool_state', kind: 'reader', active: false });
      };
      host.__nbCleanup = cleanup;
      wrap.querySelector('#rCls').onclick = cleanup;
      document.addEventListener('keydown', onKey, true);
      shadow.appendChild(style);
      shadow.appendChild(wrap);
      rootHost.appendChild(host);
      post({ cmd: 'tab_tool_state', kind: 'reader', active: true });
    },

    closeBookmarkEditor() {
      const h = document.getElementById('__nb_bmedit_host');
      if (h) {
        if (typeof h.__nbCleanup === 'function') h.__nbCleanup();
        else h.remove();
      }
    },

    showBookmarkEditor(cfg) {
      const toggleSame = !!cfg.toggle && !!document.getElementById('__nb_bmedit_host');
      this.closeBookmarkEditor();
      if (toggleSame) return;
      this.closeMenu();
      this.closeDownloadsPopover();
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;

      const en = (cfg && cfg.lang ? cfg.lang : window.__nb_lang) === 'en';
      const item = (cfg && cfg.item) || {};
      let selectedFolder = (item.folder || '').trim();
      const folders = Array.isArray(cfg && cfg.folders) ? cfg.folders.slice() : [];
      if (selectedFolder && !folders.includes(selectedFolder)) folders.unshift(selectedFolder);

      const host = document.createElement('div');
      host.id = '__nb_bmedit_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:auto;';
      const shadow = host.attachShadow({ mode: 'closed' });
      _bindShadowGlassTips(shadow, cfg && cfg.theme);

      const style = document.createElement('style');
      style.textContent = `
        :host { ${_glassPalette(cfg && cfg.theme)} font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }
        .back { position:fixed; inset:0; }
        .card {
          position:fixed; top:6px; right:${Math.max(8, Math.round((cfg && cfg.rightOffset) || 48))}px;
          width:min(332px, calc(100vw - 24px)); max-height:calc(100vh - 20px);
          background:var(--bg); border:1px solid var(--bd); border-radius:14px;
          backdrop-filter:blur(20px) saturate(1.4); box-shadow:var(--sh); color:var(--ink);
          display:flex; flex-direction:column; overflow:hidden;
          animation:bmPop 140ms cubic-bezier(0.16,1,0.3,1);
        }
        @keyframes bmPop { from { opacity:0; transform:translateY(-6px) scale(0.985); } to { opacity:1; transform:none; } }
        .hd {
          display:flex; align-items:center; justify-content:space-between;
          padding:11px 14px 9px; border-bottom:1px solid var(--sep);
          font-size:11.5px; font-weight:700; letter-spacing:0.06em; color:var(--muted);
        }
        .hd-x {
          border:none; background:transparent; color:var(--muted); width:24px; height:24px;
          border-radius:6px; cursor:pointer; display:inline-flex; align-items:center; justify-content:center;
        }
        .hd-x:hover { background:var(--hov); color:var(--ink); }
        .hero {
          margin:10px 12px 8px; border-radius:10px; border:1px solid var(--bd);
          background:rgba(128,128,138,0.08);
          padding:10px; display:flex; flex-direction:column; gap:7px;
        }
        .hero-meta { display:flex; align-items:center; gap:8px; font-size:11.5px; color:var(--muted); }
        .hero-meta img { border-radius:4px; }
        .inp {
          width:100%; box-sizing:border-box; padding:6px 9px; border-radius:7px;
          border:1px solid var(--bd); background:rgba(0,0,0,0.18); color:var(--ink);
          font-family:inherit; font-size:12.5px; outline:none;
        }
        .inp:focus { border-color:var(--accent); }
        .sec-lbl { padding:2px 14px 4px; font-size:11px; font-weight:600; color:var(--muted); }
        .flist { flex:1; min-height:80px; max-height:220px; overflow-y:auto; padding:0 6px 6px; display:flex; flex-direction:column; gap:2px; }
        .frow {
          width:100%; border:none; background:transparent; color:var(--ink);
          border-radius:7px; padding:7px 10px; font-family:inherit; font-size:12.5px;
          display:flex; align-items:center; gap:8px; cursor:pointer; text-align:left;
        }
        .frow:hover { background:var(--hov); }
        .frow.sel { background:var(--hov); color:var(--hov-ink); font-weight:600; }
        .frow .fn { flex:1; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
        .fadd { display:flex; gap:6px; padding:6px 12px 10px; border-top:1px solid var(--sep); }
        .fadd .inp { padding:5px 8px; font-size:12px; }
        .btn-sm {
          border:1px solid var(--bd); background:transparent; color:var(--ink); border-radius:7px;
          padding:5px 10px; font-size:12px; font-weight:600; cursor:pointer; font-family:inherit; white-space:nowrap;
        }
        .btn-sm:hover { background:var(--hov); }
        .ft {
          display:flex; align-items:center; gap:8px; padding:9px 12px;
          border-top:1px solid var(--sep); background:rgba(0,0,0,0.1);
        }
        .btn-del {
          border:1px solid var(--bd); background:transparent; color:var(--danger); border-radius:8px;
          width:32px; height:30px; display:inline-flex; align-items:center; justify-content:center; cursor:pointer;
        }
        .btn-del:hover { background:var(--danger-bg); }
        .btn-mgr {
          flex:1; border:1px solid var(--bd); background:transparent; color:var(--ink); border-radius:8px;
          height:30px; font-size:12px; font-weight:500; cursor:pointer; font-family:inherit;
        }
        .btn-mgr:hover { background:var(--hov); }
        .btn-done {
          border:none; background:var(--cta); color:var(--cta-ink); border-radius:8px; height:30px;
          padding:0 14px; font-size:12px; font-weight:600; cursor:pointer; font-family:inherit;
        }
      `;

      let hostDom = '';
      try { hostDom = new URL(item.url || '').hostname; } catch (_) {}
      const back = document.createElement('div');
      back.className = 'back';
      const card = document.createElement('div');
      card.className = 'card';
      const xCloseSvg = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><line x1="18" y1="6" x2="6" y2="18"/><line x1="6" y1="6" x2="18" y2="18"/></svg>';
      _setHtml(card, `
        <div class="hd">
          <span>${en ? 'EDIT BOOKMARK' : 'CHỈNH SỬA BOOKMARK'}</span>
          <button type="button" class="hd-x" id="bmEdClose" aria-label="Close">${xCloseSvg}</button>
        </div>
        <div class="hero">
          <div class="hero-meta">
            ${hostDom ? `<img width="15" height="15" alt="" src="https://www.google.com/s2/favicons?domain=${encodeURIComponent(hostDom)}&sz=32" />` : ''}
            <span>${(hostDom || 'Bookmark').replace(/</g,'&lt;')}</span>
          </div>
          <input class="inp" id="bmEdTitle" type="text" placeholder="${en ? 'Bookmark name' : 'Tên trang'}" />
          <input class="inp" id="bmEdUrl" type="text" inputmode="url" spellcheck="false" autocapitalize="off" placeholder="tiktok.com..." />
        </div>
        <div class="sec-lbl">${en ? 'Folder' : 'Thư mục lưu'}</div>
        <div class="flist" id="bmEdFList"></div>
        <div class="fadd">
          <input class="inp" id="bmEdNewF" type="text" placeholder="${en ? '+ New folder name...' : '+ Tạo thư mục mới...'}" />
          <button type="button" class="btn-sm" id="bmEdAddF">+</button>
        </div>
        <div class="ft">
          <button type="button" class="btn-del" id="bmEdDel" aria-label="${en ? 'Remove bookmark' : 'Xoá dấu trang'}" data-nb-tip="${en ? 'Remove bookmark' : 'Xoá dấu trang'}">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><polyline points="3 6 5 6 21 6"/><path d="M19 6l-1 14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2L5 6"/></svg>
          </button>
          <button type="button" class="btn-mgr" id="bmEdMgr">${en ? 'View in Bookmarks' : 'Xem trong Bookmark'}</button>
          <button type="button" class="btn-done" id="bmEdDone">${en ? 'Done' : 'Xong'}</button>
        </div>
      `);

      const titleInp = card.querySelector('#bmEdTitle');
      const urlInp = card.querySelector('#bmEdUrl');
      titleInp.value = item.title || '';
      urlInp.value = item.url || '';
      const flist = card.querySelector('#bmEdFList');

      const folderSvg = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>';
      const starSvg = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75"><polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/></svg>';

      const emitSave = () => {
        const rawU = urlInp.value.trim() || item.url || '';
        const normU = !rawU ? '' : (/^[a-z][a-z0-9+.-]*:/i.test(rawU) ? rawU : (/^(localhost|127\.0\.0\.1|\[::1\])([:/]|$)/i.test(rawU) ? 'http://' + rawU : 'https://' + rawU));
        post({
          cmd: 'bm_edit_action',
          sub: 'save',
          id: item.id || '',
          title: titleInp.value.trim() || item.title || '',
          url: normU,
          folder: selectedFolder
        });
      };

      const renderFolders = () => {
        _setHtml(flist, '');
        const allRows = [{ val: '', label: en ? 'Bookmarks Bar (Root)' : 'Thanh dấu trang (Gốc)', ic: starSvg }];
        for (const f of folders) allRows.push({ val: f, label: f, ic: folderSvg });
        for (const r of allRows) {
          const b = document.createElement('button');
          b.type = 'button';
          b.className = 'frow' + (selectedFolder === r.val ? ' sel' : '');
          _setHtml(b, `<span style="display:inline-flex;opacity:0.85;">${r.ic}</span><span class="fn"></span>`);
          b.querySelector('.fn').textContent = r.label;
          b.onclick = () => {
            selectedFolder = r.val;
            renderFolders();
            emitSave();
          };
          flist.appendChild(b);
        }
      };
      renderFolders();

      const addNewFolder = () => {
        const nf = card.querySelector('#bmEdNewF').value.trim();
        if (!nf) return;
        if (!folders.includes(nf)) folders.unshift(nf);
        selectedFolder = nf;
        card.querySelector('#bmEdNewF').value = '';
        renderFolders();
        post({ cmd: 'bm_edit_action', sub: 'create_folder', name: nf });
        emitSave();
      };
      card.querySelector('#bmEdAddF').onclick = addNewFolder;
      card.querySelector('#bmEdNewF').onkeydown = (e) => { if (e.key === 'Enter') { e.preventDefault(); addNewFolder(); } };

      const onKey = (e) => { if (e.key === 'Escape') { e.preventDefault(); cleanup(); } };
      const cleanup = () => {
        document.removeEventListener('keydown', onKey, true);
        if (host.isConnected) host.remove();
      };
      host.__nbCleanup = cleanup;
      back.onmousedown = cleanup;
      card.querySelector('#bmEdClose').onclick = cleanup;
      card.querySelector('#bmEdDone').onclick = () => { emitSave(); cleanup(); };
      card.querySelector('#bmEdDel').onclick = () => {
        post({ cmd: 'bm_edit_action', sub: 'delete', id: item.id || '', url: item.url || '' });
        cleanup();
      };
      card.querySelector('#bmEdMgr').onclick = () => {
        post({ cmd: 'bm_edit_action', sub: 'open_manager' });
        cleanup();
      };
      document.addEventListener('keydown', onKey, true);
      shadow.appendChild(style);
      shadow.appendChild(back);
      shadow.appendChild(card);
      rootHost.appendChild(host);
    },

    offerAutofill(creds) {
      window.__nb_creds = Array.isArray(creds) ? creds : [];
      if (!window.__nb_creds.length || window.__nb_af_wired) return;
      window.__nb_af_wired = true;
      const setNativeVal = (el, val) => {
        try {
          const desc = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value');
          if (desc && desc.set) desc.set.call(el, val);
          else el.value = val;
          el.dispatchEvent(new Event('input', { bubbles: true }));
          el.dispatchEvent(new Event('change', { bubbles: true }));
        } catch (_) {}
      };
      const isLightBg = (el) => {
        try {
          let cur = el;
          while (cur && cur !== document.documentElement) {
            const bg = getComputedStyle(cur).backgroundColor;
            const m = bg && bg.match(/rgba?\((\d+),\s*(\d+),\s*(\d+)(?:,\s*([\d.]+))?/);
            if (m && (m[4] === undefined || parseFloat(m[4]) > 0.25)) {
              const lum = (0.299 * +m[1] + 0.587 * +m[2] + 0.114 * +m[3]) / 255;
              return lum > 0.52;
            }
            cur = cur.parentElement;
          }
        } catch (_) {}
        return _isLightMode(window.__nb_theme || 'system');
      };
      document.addEventListener('focusin', (e) => {
        const el = e.target;
        const list = window.__nb_creds || [];
        if (!el || el.tagName !== 'INPUT' || !list.length) return;
        const tp = (el.type || 'text').toLowerCase();
        if (!['password', 'text', 'email', 'tel'].includes(tp)) return;
        const old = document.getElementById('__nb_af_host');
        if (old) old.remove();
        const r = el.getBoundingClientRect();
        if (r.width < 40 || r.height < 12) return;
        const lightSurface = isLightBg(el);
        const host = document.createElement('div');
        host.id = '__nb_af_host';
        host.style.cssText = 'position:fixed;inset:0;z-index:2147483645;pointer-events:none;';
        const shadow = host.attachShadow({ mode: 'closed' });
        _bindShadowGlassTips(shadow, lightSurface ? 'light' : 'dark');
        const en = window.__nb_lang === 'en';
        const st = document.createElement('style');
        const w = Math.min(280, Math.max(210, Math.round(r.width * 0.78)));
        const bg = lightSurface ? 'rgba(255,255,255,0.97)' : 'rgba(19,19,24,0.96)';
        const ink = lightSurface ? '#111113' : '#f4f4f6';
        const muted = lightSurface ? '#565660' : '#8f8f9b';
        const bd = lightSurface ? 'rgba(17,17,19,0.12)' : 'rgba(244,244,246,0.13)';
        const hov = lightSurface ? 'rgba(17,17,19,0.06)' : 'rgba(255,255,255,0.08)';
        const sh = lightSurface ? '0 10px 28px -6px rgba(0,0,0,0.16), 0 0 0 1px rgba(0,0,0,0.05)' : '0 14px 32px -8px rgba(0,0,0,0.68)';
        const badgeBg = lightSurface ? 'rgba(17,17,19,0.05)' : 'rgba(255,255,255,0.07)';
        st.textContent = `
          :host { font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }
          .af {
            position:fixed; top:${Math.round(r.bottom + 5)}px; left:${Math.round(r.left)}px; width:${w}px;
            pointer-events:auto; background:${bg}; border:1px solid ${bd}; border-radius:10px; padding:4px;
            backdrop-filter:blur(16px); box-shadow:${sh}; color:${ink}; display:flex; flex-direction:column; gap:2px;
            animation:afIn 110ms cubic-bezier(0.16,1,0.3,1);
          }
          @keyframes afIn { from { opacity:0; transform:translateY(-3px); } to { opacity:1; transform:none; } }
          .it {
            width:100%; border:none; background:transparent; color:${ink}; border-radius:7px; padding:6px 8px;
            text-align:left; cursor:pointer; font-family:inherit; display:flex; align-items:center; gap:9px;
          }
          .it:hover { background:${hov}; }
          .av {
            width:24px; height:24px; border-radius:6px; background:${badgeBg}; flex-shrink:0;
            display:inline-flex; align-items:center; justify-content:center; color:${muted};
          }
          .meta { flex:1; min-width:0; display:flex; flex-direction:column; gap:1px; }
          .u { font-size:12.5px; font-weight:600; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
          .s { font-size:10.5px; color:${muted}; letter-spacing:0.06em; }
          .go { color:${muted}; flex-shrink:0; opacity:0.75; }
        `;
        const box = document.createElement('div');
        box.className = 'af';
        const keySvg = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="7.5" cy="15.5" r="5.5"/><path d="m21 2-9.6 9.6"/><path d="m15.5 7.5 3 3L22 7l-3-3"/></svg>';
        const arrowSvg = '<svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><polyline points="9 18 15 12 9 6"/></svg>';
        const curHost = (location.hostname || '').trim();
        for (const c of list.slice(0, 4)) {
          const btn = document.createElement('button');
          btn.type = 'button';
          btn.className = 'it';
          btn.dataset.nbTip = en ? `Sign in as ${c.username}` : `Điền tài khoản ${c.username}`;
          _setHtml(btn, `<span class="av"></span><span class="meta"><span class="u"></span><span class="s">••••••••</span></span><span class="go">${arrowSvg}</span>`);
          const av = btn.querySelector('.av');
          if (curHost && curHost !== '127.0.0.1' && curHost !== 'localhost') {
            const img = document.createElement('img');
            img.width = 14; img.height = 14; img.alt = '';
            img.style.cssText = 'border-radius:3px;display:block;';
            img.src = `https://www.google.com/s2/favicons?domain=${encodeURIComponent(curHost)}&sz=32`;
            img.onerror = () => { _setHtml(av, keySvg); };
            av.appendChild(img);
          } else {
            _setHtml(av, keySvg);
          }
          btn.querySelector('.u').textContent = c.username;
          btn.onmousedown = (ev) => {
            ev.preventDefault();
            const scope = el.form || document;
            const pwEl = tp === 'password' ? el : scope.querySelector('input[type="password"]');
            const allInps = Array.from(scope.querySelectorAll('input')).filter(x => ['text','email','tel'].includes((x.type||'text').toLowerCase()));
            const userEl = tp === 'password' ? (allInps.find(x => x.offsetParent !== null) || allInps[0]) : el;
            if (userEl && c.username) setNativeVal(userEl, c.username);
            if (pwEl && c.password) setNativeVal(pwEl, c.password);
            cleanup();
          };
          box.appendChild(btn);
        }
        shadow.appendChild(st);
        shadow.appendChild(box);
        (document.documentElement || document.body).appendChild(host);
        const onKey = (ev) => { if (ev.key === 'Escape') cleanup(); };
        const kill = () => cleanup();
        const cleanup = () => {
          document.removeEventListener('mousedown', kill, true);
          document.removeEventListener('keydown', onKey, true);
          el.removeEventListener('input', kill);
          if (host.isConnected) host.remove();
        };
        document.addEventListener('keydown', onKey, true);
        el.addEventListener('input', kill);
        setTimeout(() => { document.addEventListener('mousedown', kill, true); }, 50);
      }, true);
    },

    showUndoCloseToast(cfg) {
      const old = document.getElementById('__nb_undo_toast_host');
      if (old) {
        if (typeof old.__nbCleanup === 'function') old.__nbCleanup();
        else old.remove();
      }
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;
      const en = (cfg && cfg.lang ? cfg.lang : window.__nb_lang) === 'en';
      const title = String((cfg && cfg.title) || '').trim();
      const shortTitle = title.length > 34 ? title.slice(0, 34) + '…' : (title || (en ? 'Tab' : 'Tab'));
      const host = document.createElement('div');
      host.id = '__nb_undo_toast_host';
      host.style.cssText = 'position:fixed;left:50%;bottom:22px;transform:translateX(-50%);z-index:2147483647;pointer-events:auto;';
      const shadow = host.attachShadow({ mode: 'open' });
      const style = document.createElement('style');
      style.textContent = `
        :host { ${_glassPalette(cfg && cfg.theme)} font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }
        .pill {
          display:inline-flex; align-items:center; gap:10px; max-width:min(460px, calc(100vw - 32px));
          padding:8px 10px 8px 14px; border-radius:12px;
          background:var(--bg); color:var(--ink); border:1px solid var(--bd);
          backdrop-filter:blur(18px) saturate(1.3); box-shadow:var(--sh);
          font-size:12.5px; line-height:1.35;
          animation:nbUndoIn 140ms cubic-bezier(0.16,1,0.3,1);
        }
        @keyframes nbUndoIn { from { opacity:0; transform:translateY(8px) scale(0.98); } to { opacity:1; transform:none; } }
        .msg { overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:var(--ink); }
        .btn-undo {
          border:none; border-radius:8px; padding:5px 11px; flex-shrink:0;
          background:var(--cta); color:var(--cta-ink); font-family:inherit;
          font-size:12px; font-weight:600; cursor:pointer;
        }
        .btn-undo:hover { opacity:0.9; }
        .btn-x {
          border:none; background:transparent; color:var(--muted); width:24px; height:24px;
          border-radius:6px; cursor:pointer; display:inline-flex; align-items:center; justify-content:center;
          flex-shrink:0; font-size:14px; line-height:1;
        }
        .btn-x:hover { background:var(--hov); color:var(--ink); }
      `;
      const pill = document.createElement('div');
      pill.className = 'pill';
      const msg = document.createElement('span');
      msg.className = 'msg';
      msg.textContent = en ? `Closed "${shortTitle}"` : `Đã đóng "${shortTitle}"`;
      const undoBtn = document.createElement('button');
      undoBtn.type = 'button';
      undoBtn.className = 'btn-undo';
      undoBtn.textContent = en ? 'Undo' : 'Hoàn tác';
      const xBtn = document.createElement('button');
      xBtn.type = 'button';
      xBtn.className = 'btn-x';
      xBtn.setAttribute('aria-label', en ? 'Dismiss' : 'Đóng');
      xBtn.textContent = '×';
      pill.appendChild(msg);
      pill.appendChild(undoBtn);
      pill.appendChild(xBtn);

      let timer = null;
      const cleanup = () => {
        clearTimeout(timer);
        if (host.isConnected) host.remove();
      };
      const armTimer = () => {
        clearTimeout(timer);
        timer = setTimeout(cleanup, 4800);
      };
      host.__nbCleanup = cleanup;
      pill.addEventListener('mouseenter', () => clearTimeout(timer));
      pill.addEventListener('mouseleave', armTimer);
      undoBtn.onclick = () => {
        post({ cmd: 'reopen_closed_tab', index: 0 });
        cleanup();
      };
      xBtn.onclick = cleanup;
      shadow.appendChild(style);
      shadow.appendChild(pill);
      rootHost.appendChild(host);
      armTimer();
    },

    setPeekBackdrop(active) {
      const old = document.getElementById('__nb_peek_backdrop');
      if (!active) {
        if (old) {
          if (typeof old.__nbCleanup === 'function') old.__nbCleanup();
          else old.remove();
        }
        return;
      }
      if (old) return;
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;
      const el = document.createElement('div');
      el.id = '__nb_peek_backdrop';
      el.style.cssText =
        'position:fixed;inset:0;z-index:2147483640;background:rgba(10,16,20,0.46);' +
        'backdrop-filter:blur(4px);cursor:pointer;pointer-events:auto;';
      const onKey = (ev) => {
        if (ev.key === 'Escape') {
          ev.preventDefault();
          post({ cmd: 'peek_close' });
          cleanup();
        }
      };
      const cleanup = () => {
        document.removeEventListener('keydown', onKey, true);
        if (el.isConnected) el.remove();
      };
      el.__nbCleanup = cleanup;
      el.addEventListener('mousedown', (ev) => {
        ev.preventDefault();
        ev.stopPropagation();
        post({ cmd: 'peek_close' });
        cleanup();
      });
      document.addEventListener('keydown', onKey, true);
      rootHost.appendChild(el);
    },

    onQuickTranslateResult(reqId, ok, translated, langPair, errMsg) {
      if (typeof window.__nbHandleTranslateResult === 'function') {
        try { window.__nbHandleTranslateResult(reqId, ok, translated, langPair, errMsg); } catch (_) {}
      }
    },

    togglePageTranslate(cfg) {
      const state = window.__nbPageTrState || (window.__nbPageTrState = {
        active: false,
        saved: [],
        batches: Object.create(null),
        seq: 0,
        doneCnt: 0,
        totalCnt: 0,
        en: false,
        theme: 'system'
      });

      const removePill = () => {
        const old = document.getElementById('__nb_page_tr_pill');
        if (old) old.remove();
      };

      const restoreAll = () => {
        for (const entry of state.saved) {
          try {
            if (entry.node && entry.node.isConnected) entry.node.nodeValue = entry.orig;
          } catch (_) {}
        }
        state.saved = [];
        state.batches = Object.create(null);
        state.active = false;
        state.doneCnt = 0;
        state.totalCnt = 0;
        removePill();
        post({ cmd: 'tab_tool_state', kind: 'translate', active: false });
      };

      if (state.active) {
        restoreAll();
        return false;
      }

      const root = document.body;
      if (!root) return false;
      const en = (cfg && cfg.lang ? cfg.lang : window.__nb_lang) === 'en';
      const theme = (cfg && cfg.theme) || window.__nb_theme || 'system';
      state.en = en;
      state.theme = theme;

      const skipTags = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'CODE', 'PRE', 'KBD', 'SAMP', 'SVG', 'MATH', 'TEXTAREA', 'INPUT', 'SELECT', 'OPTION', 'IFRAME']);
      const collected = [];
      const vwH = window.innerHeight || 800;
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
        acceptNode(node) {
          const p = node.parentElement;
          if (!p) return NodeFilter.FILTER_REJECT;
          let cur = p;
          while (cur && cur !== root) {
            if (skipTags.has(cur.tagName)) return NodeFilter.FILTER_REJECT;
            if (cur.id && cur.id.startsWith('__nb_')) return NodeFilter.FILTER_REJECT;
            if (cur.isContentEditable || cur.getAttribute('translate') === 'no' || cur.classList.contains('notranslate')) {
              return NodeFilter.FILTER_REJECT;
            }
            cur = cur.parentElement;
          }
          const raw = node.nodeValue || '';
          const trimmed = raw.trim();
          if (trimmed.length < 2 || trimmed.length > 900) return NodeFilter.FILTER_REJECT;
          if (!/\p{L}/u.test(trimmed)) return NodeFilter.FILTER_REJECT;
          try {
            const cs = getComputedStyle(p);
            if (cs.display === 'none' || cs.visibility === 'hidden' || cs.opacity === '0') return NodeFilter.FILTER_REJECT;
          } catch (_) {}
          return NodeFilter.FILTER_ACCEPT;
        }
      });

      let n = walker.nextNode();
      while (n && collected.length < 220) {
        let top = 99999;
        try {
          const r = n.parentElement.getBoundingClientRect();
          if (r.width > 0 || r.height > 0) top = r.top;
        } catch (_) {}
        const raw = n.nodeValue || '';
        const lead = (raw.match(/^\s*/) || [''])[0];
        const trail = (raw.match(/\s*$/) || [''])[0];
        const core = raw.trim();
        collected.push({ node: n, orig: raw, lead, trail, core, inView: top >= -100 && top <= vwH * 1.4, top });
        n = walker.nextNode();
      }

      if (!collected.length) {
        if (this.showToast) {
          this.showToast(en ? 'No translatable text found on this page' : 'Không tìm thấy văn bản để dịch trên trang này');
        }
        return false;
      }

      // Prioritize visible viewport text first so the user sees instant results
      collected.sort((a, b) => (a.inView === b.inView ? a.top - b.top : (a.inView ? -1 : 1)));
      const targets = collected.slice(0, 140);
      state.saved = targets;
      state.batches = Object.create(null);
      state.active = true;
      state.doneCnt = 0;

      // Render floating frosted status pill with 1-click Restore Original
      removePill();
      const host = document.createElement('div');
      host.id = '__nb_page_tr_pill';
      host.style.cssText = 'position:fixed;top:12px;right:16px;z-index:2147483645;pointer-events:auto;';
      const sh = host.attachShadow({ mode: 'closed' });
      const stEl = document.createElement('style');
      stEl.textContent = `
        :host { ${_glassPalette(theme)} font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }
        .pill {
          display:inline-flex; align-items:center; gap:8px; height:34px; padding:0 8px 0 12px;
          border-radius:999px; background:var(--bg); border:1px solid var(--bd);
          backdrop-filter:blur(22px) saturate(1.4); box-shadow:var(--sh); color:var(--ink);
          font-size:12.5px; font-weight:500; animation:trIn 150ms cubic-bezier(0.22,1,0.36,1);
        }
        @keyframes trIn { from { opacity:0; transform:translateY(-6px) scale(0.96); } to { opacity:1; transform:none; } }
        .dot { width:7px; height:7px; border-radius:50%; background:#10b981; box-shadow:0 0 8px rgba(16,185,129,0.75); flex-shrink:0; }
        .btn {
          height:24px; padding:0 9px; border-radius:999px; border:1px solid var(--bd);
          background:rgba(128,160,170,0.14); color:var(--ink); font-family:inherit;
          font-size:12px; font-weight:600; cursor:pointer;
        }
        .btn:hover { background:rgba(128,160,170,0.26); }
        .x {
          width:24px; height:24px; border-radius:999px; border:none; background:transparent;
          color:var(--muted); cursor:pointer; display:inline-flex; align-items:center; justify-content:center;
        }
        .x:hover { background:rgba(128,160,170,0.2); color:var(--ink); }
      `;
      const pill = document.createElement('div');
      pill.className = 'pill';
      _setHtml(pill, `<span class="dot"></span><span id="trLbl">${en ? 'Translating page...' : 'Đang dịch trang...'}</span><button type="button" class="btn" id="trOrigBtn">${en ? 'Original' : 'Bản gốc'}</button><button type="button" class="x" id="trCloseBtn" aria-label="${en ? 'Close' : 'Đóng'}">✕</button>`);
      pill.querySelector('#trOrigBtn').onclick = restoreAll;
      pill.querySelector('#trCloseBtn').onclick = () => removePill();
      sh.appendChild(stEl);
      sh.appendChild(pill);
      (document.documentElement || root).appendChild(host);
      state.pillLbl = pill.querySelector('#trLbl');

      // Chunk into ~2000 char batches for snappy streaming translation
      const batches = [];
      let cur = [];
      let curLen = 0;
      for (const item of targets) {
        if (cur.length >= 22 || (cur.length > 0 && curLen + item.core.length > 2000)) {
          batches.push(cur);
          cur = [];
          curLen = 0;
        }
        cur.push(item);
        curLen += item.core.length;
      }
      if (cur.length) batches.push(cur);

      state.totalCnt = batches.length;
      const targetLang = en ? 'en' : 'vi';
      post({ cmd: 'tab_tool_state', kind: 'translate', active: true });
      for (const bItems of batches) {
        const bid = 'trb_' + (++state.seq) + '_' + Date.now();
        state.batches[bid] = bItems;
        post({
          cmd: 'translate_dom_batch',
          batch_id: bid,
          target_lang: targetLang,
          segments: bItems.map((x) => x.core)
        });
      }
      return true;
    },

    onPageTranslateBatch(batchId, ok, translatedSegments, langPair) {
      const state = window.__nbPageTrState;
      if (!state || !state.active) return;
      const items = state.batches[batchId];
      delete state.batches[batchId];
      if (ok && Array.isArray(items) && Array.isArray(translatedSegments)) {
        const n = Math.min(items.length, translatedSegments.length);
        for (let i = 0; i < n; i++) {
          const t = String(translatedSegments[i] || '').trim();
          if (t && items[i].node && items[i].node.isConnected) {
            items[i].node.nodeValue = items[i].lead + t + items[i].trail;
          }
        }
      }
      state.doneCnt++;
      if (state.pillLbl) {
        if (state.doneCnt >= state.totalCnt) {
          state.pillLbl.textContent = state.en
            ? (langPair ? `Translated (${langPair})` : 'Translated to English')
            : (langPair ? `Đã dịch (${langPair})` : 'Đã dịch sang Tiếng Việt');
        } else {
          const pct = Math.min(99, Math.round((state.doneCnt / Math.max(1, state.totalCnt)) * 100));
          state.pillLbl.textContent = state.en ? `Translating... ${pct}%` : `Đang dịch... ${pct}%`;
        }
      }
    },

    onCwsInstallResult(id, ok, errMsg) {
      const key = String(id || '').trim().toLowerCase();
      if (ok && /^[a-p]{32}$/.test(key)) {
        _cwsInstalled.add(key);
      }
      const waiters = _cwsWaiters[key];
      delete _cwsWaiters[key];
      if (Array.isArray(waiters)) {
        for (const fn of waiters) {
          try { fn(!!ok, String(errMsg || '')); } catch (_) {}
        }
      }
    }
  };

  _installCwsWebstoreShim();
  document.addEventListener('DOMContentLoaded', _installCwsWebstoreShim, { once: true });

  // Global frosted-glass right-click context menu, Ctrl/Middle-click background tabs, Shift+Click Link Peek, mouse Back/Forward, and scroll state tracking
  let _lastPaneFocusTs = 0;
  function _notifyPaneFocus() {
    const now = Date.now();
    if (now - _lastPaneFocusTs > 140) {
      _lastPaneFocusTs = now;
      post({ cmd: 'pane_focus' });
    }
  }
  window.addEventListener('focus', _notifyPaneFocus, true);
  document.addEventListener('mousedown', () => {
    window.__nb && window.__nb.hideChromeTip && window.__nb.hideChromeTip();
    _notifyPaneFocus();
  }, true);
  let _nbScrollTimer = null;
  document.addEventListener('scroll', () => {
    window.__nb && window.__nb.hideChromeTip && window.__nb.hideChromeTip();
    clearTimeout(_nbScrollTimer);
    _nbScrollTimer = setTimeout(() => {
      post({ cmd: 'scroll_pos', y: Math.round(window.scrollY || 0) });
    }, 650);
  }, { passive: true, capture: true });
  document.addEventListener('enterpictureinpicture', () => {
    post({ cmd: 'tab_tool_state', kind: 'pip', active: true });
  }, true);
  document.addEventListener('leavepictureinpicture', () => {
    post({ cmd: 'tab_tool_state', kind: 'pip', active: false });
  }, true);

  document.addEventListener('click', (e) => {
    if (e.button !== 0) return;
    const a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
    if (!a || !a.href || !/^(https?|file):/i.test(a.href)) return;
    if (e.altKey && !e.ctrlKey && !e.shiftKey && !e.metaKey) {
      e.preventDefault();
      e.stopPropagation();
      post({ cmd: 'open_link_split', url: a.href });
      return;
    }
    if (e.altKey) return;
    if (e.shiftKey && !e.ctrlKey && !e.metaKey) {
      e.preventDefault();
      e.stopPropagation();
      const title = (a.innerText || a.textContent || a.getAttribute('title') || a.getAttribute('data-nb-tip') || '').replace(/\s+/g, ' ').trim().slice(0, 80);
      post({ cmd: 'open_link_peek', url: a.href, title });
      return;
    }
    if (e.ctrlKey || e.metaKey) {
      e.preventDefault();
      e.stopPropagation();
      post({ cmd: 'open_bg_tab', url: a.href, switch: !!e.shiftKey });
    }
  }, true);
  document.addEventListener('auxclick', (e) => {
    if (e.button !== 1) return;
    const a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
    if (!a || !a.href) return;
    if (/^(https?|file):/i.test(a.href)) {
      e.preventDefault();
      e.stopPropagation();
      post({ cmd: 'open_bg_tab', url: a.href, switch: !!e.shiftKey });
    }
  }, true);
  window.addEventListener('mouseup', (e) => {
    if (e.button === 3) {
      e.preventDefault();
      post({ cmd: 'nav_mouse', dir: 'back' });
    } else if (e.button === 4) {
      e.preventDefault();
      post({ cmd: 'nav_mouse', dir: 'forward' });
    }
  }, true);
  document.addEventListener('contextmenu', (e) => {
    const t = e.target;
    if (t && t.id && String(t.id).startsWith('__nb_')) return;
    e.preventDefault();
    const en = window.__nb_lang === 'en';
    const sel = window.getSelection ? window.getSelection().toString().trim() : '';
    const linkEl = t && t.closest ? t.closest('a[href]') : null;
    const imgEl = t && t.closest ? t.closest('img[src]') : null;
    const editEl = t && t.closest ? t.closest('input:not([type="button"]):not([type="submit"]):not([type="checkbox"]):not([type="radio"]), textarea, [contenteditable=""], [contenteditable="true"]') : null;
    _lastEditable = editEl || null;

    const items = [];
    if (editEl) {
      if (sel) {
        items.push({ id: 'cut', label: en ? 'Cut' : 'Cắt', shortcut: 'Ctrl+X', icon: 'cut' });
        items.push({ id: 'copy_sel', label: en ? 'Copy' : 'Sao chép', shortcut: 'Ctrl+C', icon: 'copy' });
      }
      items.push({ id: 'paste', label: en ? 'Paste' : 'Dán', shortcut: 'Ctrl+V', icon: 'paste' });
      items.push({ id: 'select_all', label: en ? 'Select all' : 'Chọn tất cả', shortcut: 'Ctrl+A', icon: 'copy' });
      items.push({ sep: true });
    } else if (sel) {
      const preview = sel.length > 20 ? sel.slice(0, 20) + '…' : sel;
      items.push({ id: 'copy_sel', label: en ? 'Copy' : 'Sao chép', shortcut: 'Ctrl+C', icon: 'copy' });
      items.push({ id: 'search_text', label: en ? `Search web for "${preview}"` : `Tìm "${preview}"`, icon: 'search' });
      items.push({ id: 'translate_text', label: en ? 'Translate selection' : 'Dịch đoạn đang chọn', icon: 'translate' });
      items.push({ sep: true });
    }
    if (linkEl && linkEl.href) {
      items.push({ id: 'open_tab', label: en ? 'Open link in new tab' : 'Mở liên kết trong tab mới', icon: 'tab' });
      items.push({ id: 'open_split', label: en ? 'Open link in Split View' : 'Mở trong Chia đôi màn hình', shortcut: 'Alt+Click', icon: 'window' });
      items.push({ id: 'link_peek', label: en ? 'Quick Peek link' : 'Xem nhanh liên kết', shortcut: 'Shift+Click', icon: 'reader' });
      items.push({ id: 'open_incog', label: en ? 'Open link in incognito' : 'Mở liên kết trong tab ẩn danh', icon: 'shield' });
      items.push({ id: 'copy_link', label: en ? 'Copy link address' : 'Sao chép địa chỉ liên kết', icon: 'link' });
      items.push({ sep: true });
    }
    if (imgEl && imgEl.src) {
      items.push({ id: 'open_img', label: en ? 'Open image in new tab' : 'Mở hình ảnh trong tab mới', icon: 'image' });
      items.push({ id: 'copy_img_url', label: en ? 'Copy image address' : 'Sao chép địa chỉ ảnh', icon: 'link' });
      items.push({ id: 'save_img', label: en ? 'Save image as...' : 'Lưu hình ảnh thành...', icon: 'download' });
      items.push({ sep: true });
    }
    items.push({ id: 'back', label: en ? 'Back' : 'Quay lại', shortcut: 'Alt+←', icon: 'back' });
    items.push({ id: 'forward', label: en ? 'Forward' : 'Tiến tới', shortcut: 'Alt+→', icon: 'forward' });
    items.push({ id: 'reload', label: en ? 'Reload' : 'Tải lại trang', shortcut: 'Ctrl+R', icon: 'reload' });
    items.push({ sep: true });
    items.push({ id: 'reader', label: en ? 'Reader mode' : 'Chế độ đọc sạch', shortcut: 'Alt+R', icon: 'reader' });
    items.push({ id: 'translate_page', label: en ? 'Translate full page' : 'Dịch nhanh toàn trang', icon: 'globe' });
    items.push({ id: 'capture', label: en ? 'Screenshot / Crop page' : 'Chụp / Cắt ảnh trang', shortcut: 'Ctrl+Shift+S', icon: 'camera' });
    items.push({ id: 'pdf', label: en ? 'Save page as PDF' : 'Lưu trang dạng PDF', icon: 'scroll' });
    items.push({ sep: true });
    items.push({ id: 'inspect', label: en ? 'Inspect element' : 'Kiểm tra phần tử (DevTools)', shortcut: 'F12', icon: 'inspect' });

    window.__nb.showMenu({
      menu_id: 'page_ctx',
      theme: window.__nb_theme || 'system',
      x: Math.round(e.clientX),
      y: Math.round(e.clientY),
      items,
      extra: {
        url: linkEl ? linkEl.href : '',
        img: imgEl ? imgEl.src : '',
        text: sel
      }
    });
  }, true);

  // Floating Text-Selection Mini-Bar (STRICTLY 3 actions: Dịch nhanh · Copy · Tìm kiếm)
  (function initSelectionMiniBar() {
    let _selTimer = null;
    let _activeReqId = '';
    let _activeCard = null;
    let _activeText = '';

    function removeSelBar() {
      clearTimeout(_selTimer);
      _activeReqId = '';
      _activeCard = null;
      const old = document.getElementById('__nb_sel_bar_host');
      if (old) old.remove();
    }

    function isEditableNode(node) {
      let el = node && node.nodeType === 1 ? node : (node && node.parentElement);
      while (el && el !== document.documentElement) {
        const tag = el.tagName;
        if (tag === 'INPUT' || tag === 'TEXTAREA' || el.isContentEditable) return true;
        el = el.parentElement;
      }
      return false;
    }

    window.__nbHandleTranslateResult = (reqId, ok, translated, langPair, errMsg) => {
      if (!reqId || reqId !== _activeReqId || !_activeCard) return;
      const resBox = _activeCard.querySelector('.tr-box');
      if (!resBox) return;
      const en = window.__nb_lang === 'en';
      while (resBox.firstChild) resBox.removeChild(resBox.firstChild);
      if (ok && translated) {
        const meta = document.createElement('div');
        meta.className = 'tr-meta';
        const badge = document.createElement('span');
        badge.className = 'tr-badge';
        badge.textContent = String(langPair || 'AUTO → VI');
        const cpBtn = document.createElement('button');
        cpBtn.type = 'button';
        cpBtn.className = 'tr-cp';
        cpBtn.textContent = en ? 'Copy' : 'Sao chép';
        cpBtn.onclick = () => {
          post({ cmd: 'copy_text', text: String(translated), toast: en ? 'Copied translation' : 'Đã sao chép bản dịch' });
          cpBtn.textContent = en ? 'Copied' : 'Đã chép';
          setTimeout(() => { cpBtn.textContent = en ? 'Copy' : 'Sao chép'; }, 1200);
        };
        meta.appendChild(badge);
        meta.appendChild(cpBtn);
        const body = document.createElement('div');
        body.className = 'tr-body';
        body.textContent = String(translated);
        resBox.appendChild(meta);
        resBox.appendChild(body);
      } else {
        const err = document.createElement('div');
        err.className = 'tr-err';
        err.textContent = String(errMsg || (en ? 'Translation failed' : 'Không thể dịch đoạn này'));
        resBox.appendChild(err);
      }
    };

    function showSelBar() {
      if (window.__nb_selection_bar === false) { removeSelBar(); return; }
      const sel = window.getSelection ? window.getSelection() : null;
      if (!sel || sel.isCollapsed || sel.rangeCount === 0) { removeSelBar(); return; }
      if (isEditableNode(sel.anchorNode) || isEditableNode(sel.focusNode)) { removeSelBar(); return; }
      const text = sel.toString().replace(/\s+/g, ' ').trim();
      if (text.length < 2 || text.length > 600) { removeSelBar(); return; }
      let rect;
      try {
        rect = sel.getRangeAt(0).getBoundingClientRect();
      } catch (_) { return; }
      if (!rect || (rect.width < 2 && rect.height < 2)) { removeSelBar(); return; }

      removeSelBar();
      _activeText = text;
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;
      const en = window.__nb_lang === 'en';
      const host = document.createElement('div');
      host.id = '__nb_sel_bar_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483646;pointer-events:none;';
      const shadow = host.attachShadow({ mode: 'open' });
      const style = document.createElement('style');
      style.textContent = `
        :host { ${_glassPalette(window.__nb_theme || 'system')} font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }
        .wrap {
          position:fixed; pointer-events:auto;
          display:flex; flex-direction:column; align-items:stretch;
          background:var(--bg); border:1px solid var(--bd); border-radius:11px;
          backdrop-filter:blur(18px) saturate(1.35); box-shadow:var(--sh); color:var(--ink);
          animation:nbSelIn 110ms cubic-bezier(0.16,1,0.3,1);
          max-width:min(360px, calc(100vw - 20px));
        }
        @keyframes nbSelIn { from { opacity:0; transform:translateY(4px) scale(0.98); } to { opacity:1; transform:none; } }
        .row { display:inline-flex; align-items:center; gap:2px; padding:4px; }
        .btn {
          border:none; background:transparent; color:var(--ink); border-radius:8px;
          padding:6px 10px; font-family:inherit; font-size:12px; font-weight:500;
          display:inline-flex; align-items:center; gap:5px; cursor:pointer; white-space:nowrap;
          transition:background-color 80ms ease-out;
        }
        .btn:hover { background:var(--hov); color:var(--hov-ink); }
        .sep { width:1px; height:16px; background:var(--sep); margin:0 1px; flex-shrink:0; }
        .tr-box {
          display:none; border-top:1px solid var(--sep); padding:9px 11px 10px;
          font-size:12.5px; line-height:1.5; max-height:200px; overflow-y:auto;
        }
        .tr-box.open { display:block; }
        .tr-meta { display:flex; align-items:center; justify-content:space-between; gap:8px; margin-bottom:5px; }
        .tr-badge { font-size:10.5px; font-weight:600; color:var(--muted); letter-spacing:0.04em; text-transform:uppercase; }
        .tr-cp {
          border:1px solid var(--bd); background:transparent; color:var(--ink); border-radius:6px;
          padding:2px 8px; font-family:inherit; font-size:11px; font-weight:500; cursor:pointer;
        }
        .tr-cp:hover { background:var(--hov); }
        .tr-body { color:var(--ink); white-space:pre-wrap; word-break:break-word; user-select:text; }
        .tr-loading { color:var(--muted); font-size:12px; }
        .tr-err { color:var(--danger); font-size:12px; }
      `;
      const card = document.createElement('div');
      card.className = 'wrap';
      const row = document.createElement('div');
      row.className = 'row';

      const makeBtn = (id, svgHtml, label) => {
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'btn';
        b.dataset.act = id;
        const ic = document.createElement('span');
        ic.style.cssText = 'display:inline-flex;align-items:center;opacity:0.9;';
        _setHtml(ic, svgHtml);
        const sp = document.createElement('span');
        sp.textContent = label;
        b.appendChild(ic);
        b.appendChild(sp);
        return b;
      };

      const trSvg = '<svg width="13.5" height="13.5" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 4.25h6.5M5.75 2.75v1.5M7.5 4.25c-.45 2.4-2.1 4.4-4.5 5.4"/><path d="M4.3 6.4c.8 1.25 2 2.35 3.4 3.05"/><path d="M8.75 13.25l2.45-6.25 2.45 6.25M9.6 11.25h3.2"/></svg>';
      const cpSvg = '<svg width="13.5" height="13.5" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><rect x="5.5" y="5.5" width="7.75" height="8" rx="1.6"/><path d="M10.5 5.5V3.9a1.4 1.4 0 0 0-1.4-1.4H4.1a1.4 1.4 0 0 0-1.4 1.4v5.2a1.4 1.4 0 0 0 1.4 1.4h1.4"/></svg>';
      const srSvg = '<svg width="13.5" height="13.5" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.45" stroke-linecap="round"><circle cx="7.2" cy="7.2" r="4.4"/><line x1="10.6" y1="10.6" x2="13.75" y2="13.75"/></svg>';

      const btnTr = makeBtn('translate', trSvg, en ? 'Translate' : 'Dịch nhanh');
      const btnCp = makeBtn('copy', cpSvg, en ? 'Copy' : 'Copy');
      const btnSr = makeBtn('search', srSvg, en ? 'Search' : 'Tìm kiếm');

      const sep1 = document.createElement('span'); sep1.className = 'sep';
      const sep2 = document.createElement('span'); sep2.className = 'sep';
      row.appendChild(btnTr);
      row.appendChild(sep1);
      row.appendChild(btnCp);
      row.appendChild(sep2);
      row.appendChild(btnSr);

      const trBox = document.createElement('div');
      trBox.className = 'tr-box';
      card.appendChild(row);
      card.appendChild(trBox);
      shadow.appendChild(style);
      shadow.appendChild(card);
      rootHost.appendChild(host);
      _activeCard = card;

      // Prevent mousedown inside pill from collapsing the text selection
      card.addEventListener('mousedown', (ev) => {
        if (ev.target && ev.target.closest && ev.target.closest('.tr-body')) return;
        ev.preventDefault();
        ev.stopPropagation();
      });

      const cw = Math.max(246, card.offsetWidth || 260);
      const ch = card.offsetHeight || 38;
      const cx = Math.max(10, Math.min(window.innerWidth - cw - 10, Math.round(rect.left + rect.width / 2 - cw / 2)));
      const aboveTop = Math.round(rect.top - ch - 10);
      const cy = aboveTop >= 8 ? aboveTop : Math.min(window.innerHeight - ch - 10, Math.round(rect.bottom + 10));
      card.style.left = cx + 'px';
      card.style.top = cy + 'px';

      btnTr.onclick = () => {
        const reqId = 'tr_' + Date.now() + '_' + Math.random().toString(36).slice(2, 7);
        _activeReqId = reqId;
        trBox.classList.add('open');
        while (trBox.firstChild) trBox.removeChild(trBox.firstChild);
        const ld = document.createElement('div');
        ld.className = 'tr-loading';
        ld.textContent = en ? 'Translating…' : 'Đang dịch…';
        trBox.appendChild(ld);
        post({ cmd: 'quick_translate_selection', req_id: reqId, text: _activeText });
      };

      btnCp.onclick = () => {
        try { navigator.clipboard && navigator.clipboard.writeText(_activeText).catch(() => {}); } catch (_) {}
        post({ cmd: 'copy_text', text: _activeText, toast: en ? 'Copied to clipboard' : 'Đã sao chép' });
        removeSelBar();
      };

      btnSr.onclick = () => {
        post({ cmd: 'search_selection', text: _activeText });
        removeSelBar();
      };
    }

    document.addEventListener('mouseup', (e) => {
      if (e.button !== 0) return;
      if (e.target && e.target.id === '__nb_sel_bar_host') return;
      clearTimeout(_selTimer);
      _selTimer = setTimeout(showSelBar, 90);
    }, true);
    document.addEventListener('keyup', (e) => {
      if (e.key === 'Escape') { removeSelBar(); return; }
      if (e.shiftKey || e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
        clearTimeout(_selTimer);
        _selTimer = setTimeout(showSelBar, 140);
      }
    }, true);
    document.addEventListener('mousedown', (e) => {
      if (e.target && e.target.id === '__nb_sel_bar_host') return;
      removeSelBar();
    }, true);
    document.addEventListener('scroll', removeSelBar, { passive: true, capture: true });
  })();

  // Cốc Cốc-style Universal Hover Video Download Button (works on YouTube, TikTok, Facebook, HTML5, and relays iframe videos)
  (function initUniversalVideoDownloadButton() {
    let _host = null;
    let _pill = null;
    let _menu = null;
    let _curVideo = null;
    let _hideTimer = null;
    let _hoveringPill = false;
    let _lastScanTs = 0;

    function destroyPill() {
      clearTimeout(_hideTimer);
      clearTimeout(_feedbackTimer);
      _curVideo = null;
      _curMeta = null;
      _hoveringPill = false;
      if (_menu) _menu.classList.remove('open');
      if (_host && _host.isConnected) _host.remove();
      _host = null;
      _pill = null;
      _menu = null;
      _dlLblEl = null;
    }

    function extractVideoSrc(video) {
      if (!video) return '';
      const direct = video.currentSrc || video.getAttribute('src') || video.src || '';
      if (direct && /^https?:/i.test(direct)) return direct;
      try {
        const srcs = video.querySelectorAll('source[src]');
        for (const s of srcs) {
          const u = s.src || s.getAttribute('src') || '';
          if (u && /^https?:/i.test(u)) return u;
        }
      } catch (_) {}
      return direct;
    }

    let _curMeta = null;
    let _dlLblEl = null;
    let _feedbackTimer = 0;

    function isSpecificMediaPermalink(href) {
      if (!href || !/^https?:/i.test(href)) return false;
      try {
        const u = new URL(href, location.href);
        const h = u.hostname.toLowerCase();
        const p = u.pathname || '';
        if (h === 'youtu.be' || h.endsWith('.youtu.be')) {
          return p.length > 1 && !p.startsWith('/channel');
        }
        if (h === 'youtube.com' || h.endsWith('.youtube.com')) {
          if (p === '/watch' && u.searchParams.get('v')) return true;
          if (/^\/(shorts|embed|live)\/[^/?#]+/.test(p)) return true;
          return false;
        }
        if (h === 'tiktok.com' || h.endsWith('.tiktok.com')) {
          return /\/@[^/]+\/video\/\d+/.test(p) || /\/video\/\d+/.test(p) || /^\/t\/[A-Za-z0-9]+/.test(p) || h === 'vm.tiktok.com';
        }
        if (h === 'facebook.com' || h.endsWith('.facebook.com') || h === 'fb.watch') {
          if (h === 'fb.watch' && p.length > 1) return true;
          if (/\/reel\/\d+/.test(p) || /\/videos\/\d+/.test(p) || /\/share\/[vr]\//.test(p)) return true;
          if (p.startsWith('/watch') && u.searchParams.get('v')) return true;
          if (/\/posts\//.test(p) && u.searchParams.get('v')) return true;
          return false;
        }
        if (h === 'instagram.com' || h.endsWith('.instagram.com')) {
          return /^\/(reel|reels|p|tv)\/[^/?#]+/.test(p);
        }
        if (h === 'x.com' || h.endsWith('.x.com') || h === 'twitter.com' || h.endsWith('.twitter.com')) {
          return /\/status\/\d+/.test(p);
        }
        if (h === 'reddit.com' || h.endsWith('.reddit.com')) {
          return /\/comments\/[^/?#]+/.test(p);
        }
        if (h === 'bilibili.com' || h.endsWith('.bilibili.com')) {
          return /\/video\/(BV|av)[A-Za-z0-9]+/i.test(p);
        }
        if (h === 'vimeo.com' || h.endsWith('.vimeo.com')) {
          return /^\/\d+/.test(p);
        }
        return false;
      } catch (_) {
        return false;
      }
    }

    function _extractCardTitle(container, matchedAnchor) {
      try {
        if (container && container.querySelector) {
          const titleSel = '#video-title, [id*="video-title"], h3 a, h3, [data-e2e*="desc"], [data-e2e*="title"]';
          const el = container.querySelector(titleSel);
          const txt = el && (el.getAttribute('title') || el.textContent || '').replace(/\s+/g, ' ').trim();
          if (txt && txt.length >= 2) return txt.slice(0, 120);
        }
        if (matchedAnchor) {
          const aTxt = (
            matchedAnchor.getAttribute('title') ||
            matchedAnchor.getAttribute('aria-label') ||
            matchedAnchor.textContent ||
            ''
          ).replace(/\s+/g, ' ').trim();
          if (aTxt && aTxt.length >= 2 && !/^https?:/i.test(aTxt)) return aTxt.slice(0, 120);
        }
      } catch (_) {}
      return '';
    }

    function _findCardPermalinkFromEl(startEl, videoRect) {
      let node = startEl;
      let depth = 0;
      const cardSel =
        'ytd-rich-item-renderer, ytd-video-renderer, ytd-compact-video-renderer, ' +
        'ytd-grid-video-renderer, ytd-reel-item-renderer, ytm-shorts-lockup-view-model, ' +
        'ytd-video-preview, [data-e2e*="user-post-item"], [data-e2e*="recommend-list-item"], ' +
        '[data-e2e*="search_video-item"], [role="article"], article, figure';
      while (node && depth < 16) {
        if (node.tagName === 'A' && node.href && isSpecificMediaPermalink(node.href)) {
          return { url: node.href, title: _extractCardTitle(node.parentElement, node) };
        }
        let shouldScanLinks = false;
        try {
          if (node.matches && node.matches(cardSel)) {
            shouldScanLinks = true;
          } else if (depth >= 2 && videoRect && node.getBoundingClientRect) {
            const nr = node.getBoundingClientRect();
            if (
              nr.width >= videoRect.width * 0.85 &&
              nr.width <= videoRect.width * 2.6 + 120 &&
              nr.height >= videoRect.height * 0.85 &&
              nr.height <= videoRect.height * 2.8 + 160
            ) {
              shouldScanLinks = true;
            }
          }
        } catch (_) {}
        if (shouldScanLinks && node.querySelectorAll) {
          try {
            const links = node.querySelectorAll('a[href]');
            for (const a of links) {
              const href = a.href || '';
              if (isSpecificMediaPermalink(href)) {
                return { url: href, title: _extractCardTitle(node, a) };
              }
            }
          } catch (_) {}
        }
        const parent = node.parentElement;
        if (parent) {
          node = parent;
        } else {
          const root = node.getRootNode && node.getRootNode();
          node = root && root.host ? root.host : null;
        }
        depth++;
      }
      return null;
    }

    function resolveSpecificVideoMeta(video) {
      const videoSrc = extractVideoSrc(video);
      const curHref = location.href;
      const fallbackTitle = (document.title || location.hostname || 'video').slice(0, 120);
      if (isSpecificMediaPermalink(curHref)) {
        return { pageUrl: curHref, topUrl: curHref, videoSrc, title: fallbackTitle };
      }
      let vr = null;
      try {
        if (video && video.isConnected && video.getBoundingClientRect) {
          vr = video.getBoundingClientRect();
        }
      } catch (_) {}

      const foundDirect = video ? _findCardPermalinkFromEl(video, vr) : null;
      if (foundDirect && foundDirect.url) {
        return {
          pageUrl: foundDirect.url,
          topUrl: curHref,
          videoSrc,
          title: foundDirect.title || fallbackTitle,
        };
      }

      // Probe elements underneath floating preview players (e.g. YouTube Home ytd-video-preview)
      if (vr && vr.width > 20 && vr.height > 20 && typeof document.elementsFromPoint === 'function') {
        const probes = [
          [Math.round(vr.left + vr.width * 0.5), Math.round(vr.top + vr.height * 0.5)],
          [Math.round(vr.left + vr.width * 0.25), Math.round(Math.min(window.innerHeight - 4, vr.bottom - 10))],
        ];
        const visited = new Set();
        for (const [px, py] of probes) {
          if (px < 0 || py < 0 || px > window.innerWidth || py > window.innerHeight) continue;
          let hits = [];
          try { hits = document.elementsFromPoint(px, py) || []; } catch (_) {}
          for (const el of hits) {
            if (!el || visited.has(el) || el.id === '__nb_video_dl_host') continue;
            visited.add(el);
            const found = _findCardPermalinkFromEl(el, vr);
            if (found && found.url) {
              return {
                pageUrl: found.url,
                topUrl: curHref,
                videoSrc,
                title: found.title || fallbackTitle,
              };
            }
          }
        }
      }

      return { pageUrl: curHref, topUrl: curHref, videoSrc, title: fallbackTitle };
    }

    function isYouTubeAdActive(video) {
      try {
        const p = video && video.closest ? video.closest('.html5-video-player') : null;
        return !!(p && (p.classList.contains('ad-showing') || p.classList.contains('ad-interrupting')));
      } catch (_) { return false; }
    }

    function _qualifiesVideoRect(r) {
      return r.width >= 105 && r.height >= 80 && (r.width * r.height) >= 11000;
    }

    // Cheap candidate list: live <video> collection + videos inside shadow roots (cached). Walking every element of the page (old _queryAllDeep) on each mouse move cost ~7 ms per
    // scan on big pages, 18x a second. A full deep scan still runs, but at most every 4 s and when idle.
    let _deepVids = [];
    let _deepVidsTs = 0;
    function _refreshDeepVideos() {
      _deepVidsTs = Date.now();
      const run = () => { _deepVids = _queryAllDeep('video', document, [], 24).filter((v) => v.getRootNode() !== document); };
      if (window.requestIdleCallback) requestIdleCallback(run, { timeout: 1500 }); else setTimeout(run, 200);
    }
    function _videoCandidates(cx, cy) {
      const out = new Set();
      const live = document.getElementsByTagName('video');
      for (let i = 0; i < live.length && i < 24; i++) out.add(live[i]);
      if (Date.now() - _deepVidsTs > 4000) _refreshDeepVideos();
      for (const v of _deepVids) out.add(v);
      return out;
    }
    function findVideoAtPoint(cx, cy) {
      const vids = _videoCandidates(cx, cy);
      let best = null;
      let bestArea = 0;
      for (const v of vids) {
        if (!v || !v.isConnected) continue;
        const r = v.getBoundingClientRect();
        if (!_qualifiesVideoRect(r)) continue;
        if (r.bottom < 0 || r.top > window.innerHeight || r.right < 0 || r.left > window.innerWidth) continue;
        if (cx >= r.left && cx <= r.right && cy >= r.top && cy <= r.bottom) {
          const area = r.width * r.height;
          if (area > bestArea) {
            bestArea = area;
            best = v;
          }
        }
      }
      return best;
    }

    function positionPill(video) {
      if (!_pill) return;
      if (!video || !video.isConnected) {
        if (!_hoveringPill) destroyPill();
        return;
      }
      const r = video.getBoundingClientRect();
      if (!_qualifiesVideoRect(r) || r.bottom < 20 || r.top > window.innerHeight - 20) {
        if (!_hoveringPill) destroyPill();
        return;
      }
      const pw = _pill.offsetWidth || 132;
      const left = Math.max(8, Math.min(window.innerWidth - pw - 8, Math.round(r.left + r.width / 2 - pw / 2)));
      const top = Math.max(8, Math.min(window.innerHeight - 44, Math.round(r.top + 10)));
      _pill.style.left = left + 'px';
      _pill.style.top = top + 'px';
    }

    function triggerDownload(format) {
      const v = _curVideo;
      const liveMeta = v && v.isConnected ? resolveSpecificVideoMeta(v) : null;
      const snap = _curMeta || {};
      const pickUrl =
        (liveMeta && isSpecificMediaPermalink(liveMeta.pageUrl) && liveMeta.pageUrl) ||
        (snap.pageUrl && isSpecificMediaPermalink(snap.pageUrl) && snap.pageUrl) ||
        (liveMeta && liveMeta.pageUrl) ||
        snap.pageUrl ||
        location.href;
      const pickSrc =
        (liveMeta && liveMeta.videoSrc && /^https?:/i.test(liveMeta.videoSrc) && liveMeta.videoSrc) ||
        (snap.videoSrc && /^https?:/i.test(snap.videoSrc) && snap.videoSrc) ||
        (liveMeta && liveMeta.videoSrc) ||
        snap.videoSrc ||
        extractVideoSrc(v);
      const pickTitle = (
        (liveMeta && liveMeta.title && liveMeta.title !== location.hostname && liveMeta.title) ||
        snap.title ||
        document.title ||
        location.hostname ||
        'video'
      ).slice(0, 120);

      post({
        cmd: 'download_video',
        video_src: pickSrc || '',
        page_url: pickUrl,
        top_url: (liveMeta && liveMeta.topUrl) || snap.topUrl || location.href,
        title: pickTitle,
        format: format || 'mp4',
        user_agent: navigator.userAgent || ''
      });
      if (_menu) _menu.classList.remove('open');
      if (_dlLblEl) {
        const en = window.__nb_lang === 'en';
        clearTimeout(_feedbackTimer);
        _dlLblEl.textContent = en ? '✓ Starting...' : '✓ Đang tải...';
        _feedbackTimer = setTimeout(() => {
          if (_dlLblEl) _dlLblEl.textContent = en ? 'Download' : 'Tải video';
        }, 1600);
      }
    }

    function ensurePill() {
      if (_host && _host.isConnected) return;
      const rootHost = document.documentElement || document.body;
      if (!rootHost) return;
      const en = window.__nb_lang === 'en';
      const host = document.createElement('div');
      host.id = '__nb_video_dl_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483645;pointer-events:none;';
      const shadow = host.attachShadow({ mode: 'open' });
      const style = document.createElement('style');
      style.textContent = `
        :host { font-family:"Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif; }
        .wrap {
          position:fixed; pointer-events:auto;
          display:inline-flex; flex-direction:column; align-items:flex-start; gap:4px;
          animation:nbVdlIn 130ms cubic-bezier(0.16,1,0.3,1);
        }
        @keyframes nbVdlIn { from { opacity:0; transform:translateY(-4px) scale(0.97); } to { opacity:1; transform:none; } }
        .bar {
          display:inline-flex; align-items:center; border-radius:999px; overflow:hidden;
          background:rgba(16, 26, 31, 0.90); color:#eef5f7;
          border:1px solid rgba(220, 238, 242, 0.22);
          backdrop-filter:blur(14px) saturate(1.3);
          box-shadow:0 8px 24px -6px rgba(0, 0, 0, 0.58);
        }
        .main-btn, .caret-btn {
          border:none; background:transparent; color:#eef5f7; font-family:inherit;
          font-size:12px; font-weight:600; cursor:pointer; display:inline-flex;
          align-items:center; justify-content:center; gap:6px; height:32px;
          transition:background-color 90ms ease-out;
        }
        .main-btn { padding:0 11px 0 12px; }
        .caret-btn { width:28px; border-left:1px solid rgba(220, 238, 242, 0.16); }
        .main-btn:hover, .caret-btn:hover { background:rgba(220, 238, 242, 0.14); color:#ffffff; }
        .menu {
          display:none; min-width:190px; padding:4px; border-radius:11px;
          background:rgba(16, 26, 31, 0.96); color:#eef5f7;
          border:1px solid rgba(220, 238, 242, 0.18);
          backdrop-filter:blur(18px); box-shadow:0 14px 32px -6px rgba(0, 0, 0, 0.68);
          flex-direction:column; gap:2px;
        }
        .menu.open { display:flex; }
        .mi {
          border:none; background:transparent; color:#eef5f7; border-radius:8px;
          padding:7px 10px; font-family:inherit; font-size:12px; font-weight:500;
          display:flex; align-items:center; justify-content:space-between; gap:10px;
          cursor:pointer; text-align:left;
        }
        .mi:hover { background:rgba(220, 238, 242, 0.12); color:#ffffff; }
        .tag { font-size:10.5px; font-weight:600; color:#9eb8c2; }
      `;
      const wrap = document.createElement('div');
      wrap.className = 'wrap';
      const bar = document.createElement('div');
      bar.className = 'bar';

      const mainBtn = document.createElement('button');
      mainBtn.type = 'button';
      mainBtn.className = 'main-btn';
      mainBtn.dataset.act = 'mp4';
      const dlIc = document.createElement('span');
      dlIc.style.cssText = 'display:inline-flex;align-items:center;';
      _setHtml(dlIc, '<svg width="13.5" height="13.5" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M8 2.5v7.25"/><path d="M5.25 7.25 8 10l2.75-2.75"/><path d="M3 12.75h10"/></svg>');
      const dlLbl = document.createElement('span');
      dlLbl.textContent = en ? 'Download' : 'Tải video';
      _dlLblEl = dlLbl;
      mainBtn.appendChild(dlIc);
      mainBtn.appendChild(dlLbl);

      const caretBtn = document.createElement('button');
      caretBtn.type = 'button';
      caretBtn.className = 'caret-btn';
      caretBtn.setAttribute('aria-label', en ? 'Format options' : 'Chọn định dạng');
      _setHtml(caretBtn, '<svg width="11" height="11" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M4.25 6.25 8 10l3.75-3.75"/></svg>');

      bar.appendChild(mainBtn);
      bar.appendChild(caretBtn);

      const menu = document.createElement('div');
      menu.className = 'menu';
      const mkItem = (fmt, name, tag) => {
        const b = document.createElement('button');
        b.type = 'button';
        b.className = 'mi';
        b.dataset.fmt = fmt;
        const n = document.createElement('span'); n.textContent = name;
        const tg = document.createElement('span'); tg.className = 'tag'; tg.textContent = tag;
        b.appendChild(n); b.appendChild(tg);
        b.onclick = (ev) => { ev.preventDefault(); ev.stopPropagation(); triggerDownload(fmt); };
        return b;
      };
      menu.appendChild(mkItem('mp4', en ? 'Download Video' : 'Tải Video HD', 'MP4'));
      menu.appendChild(mkItem('mp3', en ? 'Download Audio' : 'Chỉ tải âm thanh', 'MP3'));

      wrap.appendChild(bar);
      wrap.appendChild(menu);

      const stopHostEvt = (ev) => { ev.stopPropagation(); };
      wrap.addEventListener('pointerdown', stopHostEvt);
      wrap.addEventListener('mousedown', stopHostEvt);
      wrap.addEventListener('pointerup', stopHostEvt);
      wrap.addEventListener('mouseup', stopHostEvt);
      wrap.addEventListener('click', stopHostEvt);
      mainBtn.onclick = (ev) => { ev.preventDefault(); ev.stopPropagation(); triggerDownload('mp4'); };
      caretBtn.onclick = (ev) => { ev.preventDefault(); ev.stopPropagation(); menu.classList.toggle('open'); };
      wrap.addEventListener('mouseenter', () => { _hoveringPill = true; clearTimeout(_hideTimer); });
      wrap.addEventListener('mouseleave', () => {
        _hoveringPill = false;
        clearTimeout(_hideTimer);
        _hideTimer = setTimeout(() => { if (!_hoveringPill) destroyPill(); }, 1800);
      });

      shadow.appendChild(style);
      shadow.appendChild(wrap);
      rootHost.appendChild(host);
      _host = host;
      _pill = wrap;
      _menu = menu;
    }

    function armAutoHide() {
      clearTimeout(_hideTimer);
      _hideTimer = setTimeout(() => {
        if (!_hoveringPill) destroyPill();
      }, 2200);
    }

    document.addEventListener('pointermove', (e) => {
      if (window.__nb_video_dl_btn === false) { if (_host) destroyPill(); return; }
      if (_hoveringPill) return;
      const now = Date.now();
      if (now - _lastScanTs < 55) return;
      _lastScanTs = now;
      const hit = findVideoAtPoint(e.clientX, e.clientY);
      if (hit && !isYouTubeAdActive(hit)) {
        const prevVideo = _curVideo;
        _curVideo = hit;
        const nextMeta = resolveSpecificVideoMeta(hit);
        if (hit !== prevVideo || !_curMeta) {
          _curMeta = nextMeta;
        } else {
          _curMeta = {
            pageUrl: isSpecificMediaPermalink(nextMeta.pageUrl) ? nextMeta.pageUrl : (_curMeta.pageUrl || nextMeta.pageUrl),
            topUrl: nextMeta.topUrl || _curMeta.topUrl,
            videoSrc: (/^https?:/i.test(nextMeta.videoSrc || '') ? nextMeta.videoSrc : (_curMeta.videoSrc || nextMeta.videoSrc)),
            title: (nextMeta.title && nextMeta.title !== location.hostname) ? nextMeta.title : (_curMeta.title || nextMeta.title),
          };
        }
        ensurePill();
        positionPill(hit);
        armAutoHide();
      } else if (_host && !_hoveringPill) {
        clearTimeout(_hideTimer);
        _hideTimer = setTimeout(() => { if (!_hoveringPill) destroyPill(); }, 450);
      }
    }, { passive: true, capture: true });

    window.addEventListener('scroll', () => { if (_curVideo && _pill) positionPill(_curVideo); }, { passive: true, capture: true });
    window.addEventListener('resize', () => { if (_curVideo && _pill) positionPill(_curVideo); }, { passive: true });
    document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && _host) destroyPill(); }, true);

    // Relay video download triggers from embedded iframe players (injected via SUBFRAME_VIDEO_HOOK_JS)
    window.addEventListener('message', (ev) => {
      const d = ev && ev.data;
      if (!d || d.__nb_subframe_video_dl !== true) return;
      post({
        cmd: 'download_video',
        video_src: String(d.video_src || ''),
        page_url: String(d.frame_url || location.href),
        top_url: location.href,
        title: String(d.title || document.title || location.hostname || 'video').slice(0, 120),
        format: String(d.format || 'mp4'),
        user_agent: navigator.userAgent || ''
      });
    });
  })();

  // Global Opera Air Glass Pill Tooltip Engine (for Shadow overlays + native web-page [title] replacement)
  let _nbFloatTipHost = null;
  function _hideFloatingGlassTip() {
    if (_nbFloatTipHost) {
      try { _nbFloatTipHost.remove(); } catch (_) {}
      _nbFloatTipHost = null;
    }
  }
  function _showFloatingGlassTip(rect, text, themeHint, ptrX, ptrY) {
    const clean = String(text || '').replace(/\s+/g, ' ').trim();
    if (!clean) { _hideFloatingGlassTip(); return; }
    const rootHost = document.documentElement || document.body;
    if (!rootHost) return;
    const isLight = themeHint
      ? _isLightMode(themeHint)
      : (document.documentElement.dataset.theme === 'light'
          || document.body?.classList?.contains('theme-light')
          || (window.__nb_theme ? _isLightMode(window.__nb_theme) : false));
    let host = _nbFloatTipHost;
    let shadow;
    if (!host || !host.isConnected) {
      host = document.createElement('div');
      host.id = '__nb_float_tip_host';
      host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:none;';
      shadow = host.attachShadow({ mode: 'open' });
      host._nbShadow = shadow;
      rootHost.appendChild(host);
      _nbFloatTipHost = host;
    } else {
      shadow = host._nbShadow;
    }
    const bg = isLight ? '#ffffff' : '#172126';
    const bd = isLight ? 'rgba(24,38,42,0.12)' : 'rgba(214,234,238,0.16)';
    const ink = isLight ? '#182226' : '#eef5f7';
    const sh = isLight
      ? '0 10px 24px rgba(24,38,42,0.14)'
      : '0 12px 28px rgba(0,0,0,0.52),inset 0 1px 0 rgba(255,255,255,0.06)';
    _setHtml(shadow, `
      <style>
        .tip {
          position:fixed;top:0;left:0;display:inline-flex;align-items:center;
          padding:5px 11px;border-radius:10px;background:${bg};border:1px solid ${bd};
          color:${ink};font:600 12.5px/1.25 "Be Vietnam Pro","Segoe UI Variable","Segoe UI",system-ui,sans-serif;
          box-shadow:${sh};white-space:nowrap;max-width:min(340px,calc(100vw - 16px));
          overflow:hidden;text-overflow:ellipsis;
        }
      </style>
      <div class="tip"></div>
    `);
    const tipEl = shadow.querySelector('.tip');
    tipEl.textContent = clean.length > 96 ? clean.slice(0, 95).trimEnd() + '…' : clean;
    const tw = tipEl.offsetWidth || 100;
    const th = tipEl.offsetHeight || 28;
    const vw = window.innerWidth || 1280;
    const vh = window.innerHeight || 720;
    const usePtr = !rect || rect.width > 340 || rect.height > 200 || (rect.width === 0 && rect.height === 0);
    const anchorX = usePtr ? (ptrX || vw / 2) : (rect.left + rect.width / 2);
    const anchorTop = usePtr ? (ptrY || 24) : rect.top;
    const anchorBot = usePtr ? ((ptrY || 24) + 18) : rect.bottom;
    const left = Math.max(8, Math.min(Math.round(anchorX - tw / 2), vw - tw - 8));
    const below = Math.round(anchorBot + 8);
    const top = (below + th <= vh - 8) ? below : Math.max(8, Math.round(anchorTop - th - 8));
    tipEl.style.left = left + 'px';
    tipEl.style.top = top + 'px';
  }
  function _bindShadowGlassTips(shadow, themeHint) {
    if (!shadow) return;
    let curEl = null;
    let timer = 0;
    const clear = () => {
      if (timer) { clearTimeout(timer); timer = 0; }
      curEl = null;
      _hideFloatingGlassTip();
    };
    shadow.addEventListener('pointerover', (e) => {
      const t = e.target && e.target.closest ? e.target.closest('[data-nb-tip]') : null;
      if (t === curEl) return;
      if (timer) { clearTimeout(timer); timer = 0; }
      if (!t || t.disabled) { clear(); return; }
      curEl = t;
      timer = setTimeout(() => {
        timer = 0;
        if (curEl === t && t.isConnected) {
          _showFloatingGlassTip(t.getBoundingClientRect(), t.getAttribute('data-nb-tip'), themeHint, e.clientX, e.clientY);
        }
      }, 16);
    }, true);
    shadow.addEventListener('pointerout', (e) => {
      if (!curEl) return;
      const rel = e.relatedTarget;
      if (!rel || !curEl.contains(rel)) clear();
    }, true);
    shadow.addEventListener('pointerdown', clear, true);
  }

  (() => {
    const SKIP_TAGS = new Set(['HTML', 'BODY', 'HEAD', 'IFRAME', 'FRAME', 'OBJECT', 'EMBED', 'SCRIPT', 'STYLE']);
    let curEl = null;
    let timer = 0;
    const clear = () => {
      if (timer) { clearTimeout(timer); timer = 0; }
      curEl = null;
      _hideFloatingGlassTip();
    };
    const findTipTarget = (node) => {
      let el = node && node.nodeType === 1 ? node : (node && node.parentElement);
      while (el && el.nodeType === 1) {
        if (SKIP_TAGS.has(el.tagName)) return null;
        if (el.hasAttribute('title')) {
          const raw = (el.getAttribute('title') || '').trim();
          if (raw) {
            if (!el.hasAttribute('aria-label') && !el.hasAttribute('aria-labelledby') && !(el.textContent || '').trim()) {
              el.setAttribute('aria-label', raw);
            }
            el.setAttribute('data-nb-tip', raw);
            el.removeAttribute('title');
            return { el, text: raw };
          }
          el.removeAttribute('title');
        }
        const nbTip = (el.getAttribute('data-nb-tip') || '').trim();
        if (nbTip) return { el, text: nbTip };
        if (!window.__nbOwnGlassTip) {
          const dt = (el.getAttribute('data-tip') || '').trim();
          if (dt) return { el, text: dt };
        }
        el = el.parentElement;
      }
      return null;
    };
    document.addEventListener('pointerover', (e) => {
      if (e.buttons !== 0) { clear(); return; }
      const hit = findTipTarget(e.target);
      if (!hit) { if (curEl) clear(); return; }
      if (hit.el === curEl) return;
      if (timer) { clearTimeout(timer); timer = 0; }
      curEl = hit.el;
      const px = e.clientX;
      const py = e.clientY;
      timer = setTimeout(() => {
        timer = 0;
        if (curEl !== hit.el || !hit.el.isConnected) return;
        _showFloatingGlassTip(hit.el.getBoundingClientRect(), hit.text, null, px, py);
      }, 16);
    }, { capture: true, passive: true });
    document.addEventListener('pointerout', (e) => {
      if (!curEl) return;
      const rel = e.relatedTarget;
      if (!rel || !curEl.contains(rel)) clear();
    }, { capture: true, passive: true });
    document.addEventListener('pointerdown', clear, { capture: true, passive: true });
    window.addEventListener('wheel', clear, { passive: true });
    window.addEventListener('scroll', clear, { capture: true, passive: true });
    window.addEventListener('keydown', clear, { capture: true, passive: true });
    window.addEventListener('blur', clear);
  })();

  // =========================================================================
  // TURBO NETWORK BOOST ENGINE (Weak-Network Accelerator: 65ms Hover Preconnect,
  // Speculation Rules Prefetch & Adaptive Viewport Bandwidth Prioritization)
  // =========================================================================
  (() => {
    const stats = (window.__nbBoostStats = { preconnected: 0, prefetched: 0, prioritized: 0 });
    const preconnectedOrigins = new Set([location.origin]);
    const prefetchedUrls = new Set();
    let hoverTimer = 0;
    let hoverAnchor = null;

    function isBoostOn() {
      return window.__nb_network_boost !== false;
    }

    function isWeakNetwork() {
      const c = navigator.connection || navigator.mozConnection || navigator.webkitConnection;
      if (!c) return false;
      if (c.saveData) return true;
      if (typeof c.effectiveType === 'string' && /^(slow-2g|2g|3g)$/i.test(c.effectiveType)) return true;
      if (typeof c.rtt === 'number' && c.rtt > 220) return true;
      if (typeof c.downlink === 'number' && c.downlink > 0 && c.downlink < 3.5) return true;
      return false;
    }

    function warmOrigin(origin, host) {
      if (!document.head || preconnectedOrigins.has(origin) || preconnectedOrigins.size >= 16) return;
      preconnectedOrigins.add(origin);
      try {
        const dp = document.createElement('link');
        dp.rel = 'dns-prefetch';
        dp.href = '//' + host;
        document.head.appendChild(dp);
        const pc = document.createElement('link');
        pc.rel = 'preconnect';
        pc.href = origin;
        pc.crossOrigin = '';
        document.head.appendChild(pc);
        stats.preconnected++;
      } catch (_) {}
    }

    function warmSameOriginUrl(href) {
      if (!document.head || prefetchedUrls.has(href) || prefetchedUrls.size >= 4) return;
      const c = navigator.connection || navigator.mozConnection || navigator.webkitConnection;
      if (c && c.saveData) return;
      if (/\/(logout|signout|sign-out|log-out|delete|remove|api\/)/i.test(href)) return;
      prefetchedUrls.add(href);
      try {
        if (HTMLScriptElement && typeof HTMLScriptElement.supports === 'function' && HTMLScriptElement.supports('speculationrules')) {
          const old = document.getElementById('__nb_spec_rules');
          if (old) old.remove();
          const sc = document.createElement('script');
          sc.id = '__nb_spec_rules';
          sc.type = 'speculationrules';
          sc.textContent = JSON.stringify({
            prefetch: [{ source: 'list', urls: Array.from(prefetchedUrls), eagerness: 'moderate' }],
          });
          document.head.appendChild(sc);
        } else {
          const lk = document.createElement('link');
          lk.rel = 'prefetch';
          lk.as = 'document';
          lk.href = href;
          document.head.appendChild(lk);
        }
        stats.prefetched++;
      } catch (_) {}
    }

    function scheduleWarm(anchor, immediate) {
      if (!isBoostOn() || !anchor || !anchor.href) return;
      let u;
      try {
        u = new URL(anchor.href, location.href);
      } catch (_) {
        return;
      }
      if (u.protocol !== 'http:' && u.protocol !== 'https:') return;
      if (u.hostname === '127.0.0.1' || u.hostname === 'localhost') return;
      if (u.href === location.href || (u.origin === location.origin && u.pathname === location.pathname && u.search === location.search)) return;

      const run = () => {
        hoverTimer = 0;
        if (!isBoostOn()) return;
        if (u.origin !== location.origin) {
          warmOrigin(u.origin, u.host);
        } else {
          warmSameOriginUrl(u.href);
        }
      };
      if (immediate) {
        run();
      } else {
        if (hoverTimer) clearTimeout(hoverTimer);
        hoverAnchor = anchor;
        hoverTimer = setTimeout(() => {
          if (hoverAnchor === anchor) run();
        }, 65);
      }
    }

    document.addEventListener('pointerover', (e) => {
      if (!isBoostOn()) return;
      const a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
      if (!a || a === hoverAnchor) return;
      scheduleWarm(a, false);
    }, { capture: true, passive: true });
    document.addEventListener('pointerout', (e) => {
      if (!hoverAnchor) return;
      const rel = e.relatedTarget;
      if (!rel || !hoverAnchor.contains(rel)) {
        if (hoverTimer) { clearTimeout(hoverTimer); hoverTimer = 0; }
        hoverAnchor = null;
      }
    }, { capture: true, passive: true });
    document.addEventListener('touchstart', (e) => {
      if (!isBoostOn()) return;
      const a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
      if (a) scheduleWarm(a, true);
    }, { capture: true, passive: true });
    document.addEventListener('focusin', (e) => {
      if (!isBoostOn()) return;
      const a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
      if (a) scheduleWarm(a, false);
    }, { capture: true, passive: true });

    let prioTimer = 0;
    function prioritizeViewportMedia() {
      prioTimer = 0;
      if (!isBoostOn() || !document.body) return;
      const vh = window.innerHeight || 900;
      const weak = isWeakNetwork();
      const imgs = document.querySelectorAll('img:not([data-nb-prio])');
      let heroMarked = false;
      for (let i = 0; i < imgs.length && i < 120; i++) {
        const img = imgs[i];
        img.setAttribute('data-nb-prio', '1');
        const r = img.getBoundingClientRect();
        if (r.top > vh * 1.35) {
          if (!img.hasAttribute('loading')) img.setAttribute('loading', 'lazy');
          if (!img.hasAttribute('decoding')) img.setAttribute('decoding', 'async');
          if (!img.hasAttribute('fetchpriority')) img.setAttribute('fetchpriority', 'low');
          stats.prioritized++;
        } else if (!heroMarked && r.width >= 260 && r.height >= 160 && r.bottom > 0 && r.top < vh) {
          if (!img.hasAttribute('fetchpriority')) img.setAttribute('fetchpriority', 'high');
          heroMarked = true;
          stats.prioritized++;
        }
      }
      const iframes = document.querySelectorAll('iframe:not([loading])');
      for (let i = 0; i < iframes.length && i < 30; i++) {
        const fr = iframes[i];
        const r = fr.getBoundingClientRect();
        if (r.top > vh * 1.45) {
          fr.setAttribute('loading', 'lazy');
          stats.prioritized++;
        }
      }
      if (weak) {
        const vids = document.querySelectorAll('video:not([data-nb-weak])');
        for (let i = 0; i < vids.length && i < 20; i++) {
          const v = vids[i];
          v.setAttribute('data-nb-weak', '1');
          const r = v.getBoundingClientRect();
          if (v.paused && !v.autoplay && r.top > vh * 1.25 && v.preload !== 'none') {
            v.preload = 'metadata';
            stats.prioritized++;
          }
        }
      }
    }

    const schedulePrio = () => {
      if (prioTimer || !isBoostOn()) return;
      prioTimer = setTimeout(prioritizeViewportMedia, 140);
    };
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', schedulePrio, { once: true });
    } else {
      schedulePrio();
    }
    window.addEventListener('load', schedulePrio, { once: true });
  })();

  // Authentic Desktop Browser Feel: Bottom-Left Link Hover Status Pill + Ctrl+Wheel Zoom
  (() => {
    if (window.top !== window) return;
    const isNbInternalUi = () => {
      try {
        if (window.__nbOwnGlassTip) return true;
        if (document.getElementById('ntCustomizeBtn') || document.getElementById('railTabs') || document.getElementById('cmdBar')) return true;
        const h = location.hostname;
        if (h === '127.0.0.1' || h === 'localhost') {
          const r = (location.pathname || '').replace(/^\/+|\/+$/g, '');
          if (['newtab', 'incognito', 'settings', 'sync', 'history', 'downloads', 'bookmarks', 'performance', 'extensions', 'error', 'capture'].includes(r)) {
            return true;
          }
        }
      } catch (_) {}
      return false;
    };

    let statusEl = null;
    let activeAnchor = null;
    let hideTimer = 0;

    const ensureStatusEl = () => {
      if (statusEl && statusEl.isConnected) return statusEl;
      statusEl = document.getElementById('__nb_link_status');
      if (statusEl) return statusEl;
      statusEl = document.createElement('div');
      statusEl.id = '__nb_link_status';
      statusEl.setAttribute('aria-hidden', 'true');
      statusEl.style.cssText = [
        'position:fixed',
        'left:8px',
        'bottom:8px',
        'z-index:2147483645',
        'pointer-events:none',
        'max-width:min(56vw,560px)',
        'height:24px',
        'line-height:24px',
        'padding:0 10px',
        'border-radius:7px',
        'font-family:"Segoe UI Variable Text","Segoe UI",system-ui,sans-serif',
        'font-size:12px',
        'font-weight:500',
        'letter-spacing:0.005em',
        'white-space:nowrap',
        'overflow:hidden',
        'text-overflow:ellipsis',
        'opacity:0',
        'transform:translate3d(0,4px,0)',
        'transition:opacity 110ms ease-out,transform 110ms ease-out',
        'backdrop-filter:blur(14px)',
        '-webkit-backdrop-filter:blur(14px)',
        'box-sizing:border-box',
      ].join(';');
      (document.documentElement || document.body).appendChild(statusEl);
      return statusEl;
    };

    const styleStatusForTheme = (el) => {
      let light = false;
      try {
        if (document.documentElement && document.documentElement.dataset && document.documentElement.dataset.theme === 'light') {
          light = true;
        } else if (document.documentElement && document.documentElement.dataset && document.documentElement.dataset.theme === 'dark') {
          light = false;
        } else if (window.matchMedia) {
          light = window.matchMedia('(prefers-color-scheme: light)').matches;
        }
      } catch (_) {}
      if (light) {
        el.style.background = 'rgba(255,255,255,0.94)';
        el.style.color = '#1b2326';
        el.style.border = '1px solid rgba(24,38,42,0.14)';
        el.style.boxShadow = '0 6px 18px rgba(24,38,42,0.14)';
      } else {
        el.style.background = 'rgba(20,29,34,0.92)';
        el.style.color = '#ebf3f6';
        el.style.border = '1px solid rgba(220,238,242,0.16)';
        el.style.boxShadow = '0 6px 18px rgba(0,0,0,0.34)';
      }
    };

    const formatHoverHref = (a) => {
      const rawAttr = (a.getAttribute('href') || '').trim();
      if (!rawAttr || rawAttr === '#' || /^javascript:/i.test(rawAttr)) return '';
      const href = String(a.href || rawAttr).trim();
      if (!href || /^javascript:/i.test(href)) return '';
      if (/^https:\/\//i.test(href)) {
        const stripped = href.slice(8);
        return stripped.endsWith('/') && stripped.indexOf('/') === stripped.length - 1 ? stripped.slice(0, -1) : stripped;
      }
      if (/^http:\/\//i.test(href)) {
        return href.endsWith('/') && href.indexOf('/', 7) === href.length - 1 ? href.slice(0, -1) : href;
      }
      return href;
    };

    const hideStatus = () => {
      clearTimeout(hideTimer);
      activeAnchor = null;
      if (!statusEl) return;
      statusEl.style.opacity = '0';
      statusEl.style.transform = 'translate3d(0,4px,0)';
      statusEl.dataset.visible = '0';
    };

    const showStatus = (a, clientX, clientY) => {
      if (isNbInternalUi()) return;
      const label = formatHoverHref(a);
      if (!label) { hideStatus(); return; }
      clearTimeout(hideTimer);
      const el = ensureStatusEl();
      styleStatusForTheme(el);
      el.textContent = label;
      el.dataset.href = a.href || label;
      el.dataset.visible = '1';
      const vw = window.innerWidth || 1280;
      const vh = window.innerHeight || 720;
      const inBottomLeft = typeof clientX === 'number' && typeof clientY === 'number'
        && clientX < Math.min(vw * 0.56, 580)
        && clientY > vh - 64;
      if (inBottomLeft) {
        el.style.left = 'auto';
        el.style.right = '8px';
      } else {
        el.style.left = '8px';
        el.style.right = 'auto';
      }
      el.style.opacity = '1';
      el.style.transform = 'translate3d(0,0,0)';
    };

    document.addEventListener('pointerover', (e) => {
      const a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
      if (!a) return;
      activeAnchor = a;
      showStatus(a, e.clientX, e.clientY);
    }, { capture: true, passive: true });

    document.addEventListener('pointerout', (e) => {
      if (!activeAnchor) return;
      const toA = e.relatedTarget && e.relatedTarget.closest ? e.relatedTarget.closest('a[href]') : null;
      if (toA === activeAnchor) return;
      if (toA) {
        activeAnchor = toA;
        showStatus(toA, e.clientX, e.clientY);
        return;
      }
      hideTimer = setTimeout(hideStatus, 40);
    }, { capture: true, passive: true });

    document.addEventListener('focusin', (e) => {
      const a = e.target && e.target.closest ? e.target.closest('a[href]') : null;
      if (!a) return;
      activeAnchor = a;
      showStatus(a, null, null);
    }, { capture: true, passive: true });

    document.addEventListener('focusout', () => { if (activeAnchor) hideStatus(); }, { capture: true, passive: true });
    document.addEventListener('pointerdown', hideStatus, { capture: true, passive: true });
    window.addEventListener('blur', hideStatus, { passive: true });
    document.addEventListener('visibilitychange', () => { if (document.hidden) hideStatus(); }, { passive: true });

    // Ctrl + Mouse Wheel Zoom synced with NanoBrowse toolbar zoom badge
    let lastWheelZoomTs = 0;
    window.addEventListener('wheel', (e) => {
      if (!e.ctrlKey || e.altKey || !e.deltaY) {
        if (activeAnchor) hideStatus();
        return;
      }
      e.preventDefault();
      const now = Date.now();
      if (now - lastWheelZoomTs < 45) return;
      lastWheelZoomTs = now;
      post({ cmd: 'wheel_zoom', dir: e.deltaY < 0 ? 1 : -1 });
    }, { capture: true, passive: false });
  })();
})();
