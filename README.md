<p align="center">
  <img src="assets/nano-browse-icon.png" alt="NanoBrowse Logo" width="96" height="96" />
</p>

<h1 align="center">NanoBrowse</h1>

<p align="center">
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2024%20Edition-orange?logo=rust" alt="Rust 2024" /></a>
  <a href="https://github.com/hungson1002/nano-browse/releases"><img src="https://img.shields.io/badge/Platform-Windows%2011%20x64-0078D4?logo=windows" alt="Windows 11 x64" /></a>
  <a href="https://github.com/hungson1002/nano-browse/releases"><img src="https://img.shields.io/badge/Release-v0.1.0-38bdf8" alt="Release v0.1.0" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-22c55e.svg" alt="License: MIT" /></a>
</p>

**A frameless, high-craft Windows 11 desktop browser with built-in Anti-DPI bypass, 2-layer AdBlock Shield, and an ultra-low-RAM Rust headless/MCP engine for AI agents.**

NanoBrowse combines two engines inside one standalone Rust binary (`~8.9 MB`):
1. **Desktop Visual Browser (`tao` + `wry` WebView2):** Frameless glass UI with 3 instant tab layouts, live Home customizer, floating Web Panels, Workspaces, universal Anti-DPI TLS fragmentation + DoH, Turbo Network Boost, hover video downloader, and 120Hz motion.
2. **Ultra-Low-RAM Headless AI Engine (`ureq` Schannel + `html5ever` + ephemeral `rquickjs`):** `6.80 MB` cold RSS (`10.28 MB` across 5 tabs) exposed via CLI (`nano-browse-cli`), a 22-tool MCP stdio server (`nano-browse mcp`), and an HTTP Micro-Daemon (`nano-browse serve`).

---

## Screenshots

### Frameless Spatial Capsule Mode (Dark)
![NanoBrowse Glacial Dusk Spatial Mode](docs/screenshots/hero-dark-spatial.png)

### Live Home Customizer Drawer (`Tuỳ chỉnh Trang chủ`)
Switch between 3 tab layouts, 7 atmospheric presets or local image/video wallpapers, glass dim/blur sliders, theme & accent colors, and Home widgets with instant 0ms preview.
![NanoBrowse Live Home Customizer](docs/screenshots/home-customizer-aurora.png)

### Classic Horizontal Tabs Mode (Chrome / Edge Feel)
![NanoBrowse Classic Horizontal Tabs](docs/screenshots/classic-horizontal-tabs.png)

### Frost Air Light Theme — Expanded Sidebar & Workspaces
![NanoBrowse Expanded Sidebar Light Theme](docs/screenshots/light-expanded-sidebar.png)

### Settings, DNS-over-HTTPS & Universal Anti-DPI Hub
![NanoBrowse Settings & Anti-DPI Hub](docs/screenshots/settings-network-hub.png)

---

## Key Desktop Browser Features

* **3 Instant Tab Layouts & 120Hz Motion:** Switch live between **Spatial Floating Capsule** (`spatial`), **Expanded Frosted Sidebar** (`compact_rail`), and **Classic Horizontal Pill Tabs** (`top_classic`) with gliding active-tab indicators, smooth FLIP drag-to-reorder, and 0.5s hold-to-close on compact rail tabs.
* **Live Home Customizer (`Tuỳ chỉnh`):** Slide-over frosted drawer directly on the New Tab page with 7 built-in presets (`Obsidian`, `Aurora`, `Midnight`, `Ember`, `Forest`, `Cyber`, `Minimal`), local image/video wallpaper picker, URL wallpaper support, real-time dim/blur sliders, accent color picker, and optional recent-sites strip.
* **Universal Anti-DPI Bypass & Turbo Network Boost:**
  * 3-record PQ-safe TLS ClientHello fragmentation tunnel (`src/tunnel.rs`) + Singleflight DNS-over-HTTPS (Cloudflare `1.1.1.1`, Google `8.8.8.8`, AdGuard, Quad9, or custom RFC 8484 endpoint).
  * Inverted `/proxy.pac` fast-lane routing keeps YouTube, Google, TikTok, Facebook, GitHub, ChatGPT, and local domains on direct HTTP/3 QUIC while routing ISP-throttled/blocked sites automatically through the local bypass tunnel.
  * 65ms hover `preconnect` / `dns-prefetch`, viewport media priority hints, and weak-network preload throttling.
* **2-Layer Ad & Tracker Shield (`src/adblock.rs` + `src/content_bridge.js`):**
  * Native WebView2 COM `WebResourceRequested` interceptor blocking ad/analytics networks with instant `204` responses.
  * Cosmetic cleanup + automatic YouTube ad skipping, with per-site allowlist support.
* **Built-In Productivity Tools:**
  * **Hover Video Downloader:** Floating Cốc Cốc-style `MP4` / `MP3` download pill on `<video>` elements across sites, supporting WebView2 HttpOnly cookie forwarding and `yt-dlp` integration for streaming platforms (TikTok, YouTube, etc.).
  * **3-Action Selection Mini-Bar:** Highlight text on any page for quick **Translate · Copy · Search**.
  * **Floating Overlay Web Panels & Workspaces:** Slide-over panels (Google Translate, ChatGPT, YouTube Music, or custom web apps) with outer-edge live resize and zero main-page reflow, plus isolated Workspaces.
  * **Desktop Browser Polish:** Bottom-left link hover URL preview pill, `Ctrl + Mouse Wheel` zoom synced with the toolbar badge, Chrome-style clean/full address bar toggle, `Shift + Click` Link Peek modal, and hardware-isolated Incognito tabs (`Ctrl+Shift+N`).
* **Native Windows 11 Setup Wizard (`nano-browse-setup.exe`):** Per-user installation into `%LOCALAPPDATA%\Programs\NanoBrowse` with Desktop/Start Menu shortcuts and Windows Apps uninstaller registration — zero UAC admin prompt required.

---

## Installation

### Option A — Download Standalone Windows Installer (Recommended)
1. Download **`nano-browse-setup.exe`** from [GitHub Releases](https://github.com/hungson1002/nano-browse/releases).
2. Double-click `nano-browse-setup.exe` to install cleanly into `%LOCALAPPDATA%\Programs\NanoBrowse` (no Administrator privileges required).

### Option B — Build from Source (Windows x64)
Requires [Rust](https://rustup.rs/) (2024 edition) and the Microsoft Edge WebView2 Runtime (pre-installed on Windows 11).

```powershell
git clone https://github.com/hungson1002/nano-browse.git
cd nano-browse
cargo build --release
```

Run the desktop browser directly:
```powershell
.\target\release\nano-browse.exe
# or open directly on a specific URL:
.\target\release\nano-browse.exe gui --url https://github.com/hungson1002/nano-browse
```

---

## Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Ctrl+T` / `Ctrl+Shift+N` | New Tab / New Hardware-Isolated Incognito Tab |
| `Ctrl+W` / `Ctrl+Shift+T` | Close Tab (returns to Home when last tab closes) / Reopen Closed Tab |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Cycle through open web tabs |
| `Ctrl+1` .. `Ctrl+9` | Jump to tab 1–8 / last tab |
| `Ctrl+L` / `Alt+D` / `F6` | Focus & select Address Bar |
| `Alt+Left` / `Alt+Right` | Navigate Back / Forward |
| `Ctrl+R` / `F5` | Reload active tab |
| `Ctrl+F` | Find in page |
| `Ctrl++` / `Ctrl+-` / `Ctrl+0` / `Ctrl+Wheel` | Zoom In / Out / Reset 100% |
| `Shift+Click` (on link) | Open floating Link Peek preview |
| `Alt+S` / `Alt+R` | Toggle Split View / Reader Mode |
| `Ctrl+Shift+A` / `Ctrl+,` | Toggle AI Agent Drawer / Open Settings |
| `F11` / `F12` | Toggle Fullscreen / Open DevTools |
| `Ctrl+Shift+R` / `Ctrl+F5` / `Shift+F5` | Hard reload (bypass cache) |
| `Ctrl+P` / `Ctrl+U` | Print / View page source |
| `F3` / `Ctrl+G` (`Shift` = previous) | Find next match |
| `Ctrl+PageDown` / `Ctrl+PageUp` / `Ctrl+N` / `Alt+Home` | Next / previous tab / New tab / Home |
| `Ctrl+Enter` / `Alt+Enter` (address bar) | `name` → `www.name.com` / open in new tab |
| `Ctrl+Shift+W` / `Ctrl+Shift+Q` | Close window / Quit NanoBrowse completely |

**Address bar inline autocomplete:** typing `vne` completes to `vnexpress.net` (most visited match from history + bookmarks, added part selected); Enter goes there, Backspace removes it.

**Startup boost** (Settings → *Khởi động nhanh*, on by default): closing the window hides NanoBrowse instead of exiting, so the next launch shows it instantly. `Ctrl+Shift+Q` really quits. A spare blank tab is kept warm, so `Ctrl+T` opens in ~0.1 s.

---

## Headless AI Agent Engine, CLI & MCP Server

In addition to the visual browser, NanoBrowse includes an ultra-low-RAM headless engine (`ureq 3.6` + Windows Schannel + flat arena `html5ever`/`dom_query` + ephemeral sandboxed QuickJS `rquickjs 0.15` capped at a `4 MiB` heap and `1.5s` watchdog).

### Hidden Agent Mode — the real browser, fully driven by AI, no window

Every CLI command and MCP tool now auto-starts the full WebView2 browser **hidden in the background**
(`nano-browse.exe gui --hidden`) the first time it is needed — no window, no taskbar entry. Agents get the real
engine: modern SPAs, sessions/cookies kept in the normal NanoBrowse profile (log in once, agents reuse it), CDP
file upload of any size, screenshots, eval, tabs.

```powershell
nano-browse-cli open https://example.com          # starts the hidden browser if needed (~2 s cold)
nano-browse-cli upload "input[type=file]" "D:\video.mp4"   # any size, via CDP DOM.setFileInputFiles
nano-browse-cli window show                       # bring it up to log in / solve a captcha yourself
nano-browse-cli window hide                       # back to the background
nano-browse-cli quit                              # close the hidden browser
nano-browse-cli dialogs                           # alert/confirm/prompt seen so far (auto-answered while hidden)
nano-browse-cli dialogs accept --text "abc"       # how to answer next ones (dismiss = Cancel)
nano-browse-cli downloads                         # recent downloads (saved path, state, bytes)
nano-browse-cli --session agentA open <url>       # private tab per agent (created on first use, reused after)
nano-browse-cli sessions [close NAME]             # list / close agent sessions
nano-browse-cli upload "#dropzone" big.mp4        # works on drag-and-drop areas too (trusted drop)
nano-browse-cli --headless open https://...       # old lightweight QuickJS engine instead
```

MCP: all `browse_*` tools go to the hidden browser (pass `"headless": true` for QuickJS); `browse_upload` takes
absolute paths; `browse_window` = `status | show | hide | quit`; `browse_dialogs` and `browse_downloads` mirror the CLI.
Every MCP client gets its own private tab automatically (closed when it disconnects;
`NANOBROWSE_SESSION=<name>` fixes the name, `=off` shares the active tab). A hidden browser quits
itself after 10 idle minutes (`NANOBROWSE_IDLE_QUIT_MIN`, `0` = never) and the next call starts it
again in ~2 s. Hidden mode runs without the GPU process and without extensions (~270 MB instead of
~1.1 GB; `NANOBROWSE_HIDDEN_GPU=1` keeps the GPU). Opening NanoBrowse yourself while it runs hidden
shows that window, or restarts it as a normal window when no agent used it in the last minute.
Hover uses a trusted CDP mouse move (CSS `:hover` and hover menus react), each tab can have its own pending `open`
(agents may load tabs in parallel with `--tab tN`), and a killed browser is restarted on the next call. In hidden mode CDP is always on
(`nano-browse-cli cdp` prints the port) so Playwright/puppeteer can attach with `connectOverCDP`.
Set `NANOBROWSE_NO_AUTOLIVE=1` to disable auto-start. The smart anti-DPI tunnel now retries with an unfragmented ClientHello
for servers that stall on a split one (e.g. Heroku), instead of failing with `ERR_CONNECTION_FAILED`.

### Measured Memory Footprint (`nano-browse bench`, Windows x64 Release)

| Stage | Latency | Working Set (RSS) | Private Bytes | Details |
| :--- | ---: | ---: | ---: | :--- |
| **0. Cold Boot (idle)** | `0 ms` | `6.80 MB` | `1.09 MB` | Engine initialized |
| **1. Open `/login`** | `4 ms` | `8.19 MB` | `1.45 MB` | 3 `@eN` refs |
| **2. Login POST + 302 + Cookie + QuickJS** | `6 ms` | `9.31 MB` | `1.96 MB` | 28 `@eN` refs |
| **3. `onclick` + `eval_js` + `extract(25 rows)`** | `5 ms` | `9.55 MB` | `2.14 MB` | 25 structured records |
| **4. 5 Concurrent Tabs Open + JS** | `17 ms` | `9.89 MB` | `2.40 MB` | 5 tabs, 781 DOM nodes |
| **5. Compact History + OS WorkingSet Trim** | `1 ms` | `0.34 MB` | `2.40 MB` | History cleared, pages trimmed |

### CLI Usage (`nano-browse-cli.exe`)
```powershell
.\target\release\nano-browse-cli.exe open https://example.com
.\target\release\nano-browse-cli.exe snapshot --mode interactive
.\target\release\nano-browse-cli.exe fill @e1 "rust agent"
.\target\release\nano-browse-cli.exe click @e2
.\target\release\nano-browse-cli.exe markdown --main-only
.\target\release\nano-browse-cli.exe extract "article.post" -f title=".title" -f url=".title@href"
.\target\release\nano-browse-cli.exe memory
```

### MCP Server (`nano-browse mcp`)
Exposes browser automation & inspection tools over JSON-RPC 2.0 stdio (`browse_open`, `browse_snapshot`, `browse_click`, `browse_hover`, `browse_fill`, `browse_type`, `browse_press_key`, `browse_scroll`, `browse_select`, `browse_submit`, `browse_wait_for`, `browse_eval`, `browse_markdown`, `browse_extract`, `browse_screenshot`, `browse_back`, `browse_forward`, `browse_reload`, `browse_tabs`, `browse_console`, `browse_network`, `browse_memory`).

Example MCP client config:
```json
{
  "mcpServers": {
    "nano-browse": {
      "command": "C:\\Users\\<you>\\AppData\\Local\\Programs\\NanoBrowse\\nano-browse.exe",
      "args": ["mcp"]
    }
  }
}
```

### HTTP Micro-Daemon (`nano-browse serve`)
```powershell
.\target\release\nano-browse.exe serve --port 9333
```
* Inspector UI: `http://127.0.0.1:9333/`
* REST API: `/v1/health`, `/v1/memory`, `/v1/tabs`, `/v1/open`, `/v1/snapshot`, `/v1/click`, `/v1/fill`, `/v1/submit`, `/v1/eval`, `/v1/markdown`, `/v1/extract`, `/v1/compact`, `/v1/shutdown`

---

## Testing & Verification

```powershell
cargo test
.\target\release\nano-browse-cli.exe bench
```

---

## License

Released under the [MIT License](LICENSE).
