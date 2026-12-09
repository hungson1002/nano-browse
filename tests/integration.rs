use serde_json::json;

use nano_browse::bench;
use nano_browse::engine::{BrowserEngine, EngineConfig};
use nano_browse::mcp::handle_mcp_message;
use nano_browse::net::{is_allowed_text_content_type, should_block_url};
use nano_browse::snapshot::SnapshotMode;
use url::Url;

#[test]
fn url_and_mime_filters_block_heavy_assets() {
    assert!(should_block_url(&Url::parse("https://cdn.example.com/hero.png").unwrap()).is_some());
    assert!(should_block_url(&Url::parse("https://www.googletagmanager.com/gtm.js").unwrap()).is_some());
    assert!(should_block_url(&Url::parse("https://example.com/articles/rust").unwrap()).is_none());

    assert!(is_allowed_text_content_type("text/html; charset=utf-8"));
    assert!(is_allowed_text_content_type("application/json"));
    assert!(!is_allowed_text_content_type("image/webp"));
    assert!(!is_allowed_text_content_type("video/mp4"));
    assert!(!is_allowed_text_content_type("application/pdf"));
}

#[test]
fn snapshot_assigns_deterministic_refs_and_skips_hidden() {
    let mut engine = BrowserEngine::new(EngineConfig::default());
    let html = r#"<!doctype html>
    <html>
      <head><title>Ref Test</title></head>
      <body>
        <div style="display:none"><button>Invisible</button></div>
        <input type="hidden" name="csrf" value="abc" />
        <h1>Welcome Agent</h1>
        <a href="/docs">Read Docs</a>
        <input type="text" name="query" placeholder="Search..." />
        <input type="checkbox" name="agree" />
        <button type="submit">Go</button>
      </body>
    </html>"#;

    let rep = engine
        .load_html(None, "https://example.com/start", html, false)
        .unwrap();

    assert_eq!(rep.snapshot.title, "Ref Test");
    assert_eq!(rep.snapshot.interactive_count, 4);
    assert_eq!(rep.snapshot.elements[0].ref_id, "@e1");
    assert_eq!(rep.snapshot.elements[0].role, "link");
    assert_eq!(
        rep.snapshot.elements[0].href.as_deref(),
        Some("https://example.com/docs")
    );
    assert_eq!(rep.snapshot.elements[1].ref_id, "@e2");
    assert_eq!(rep.snapshot.elements[1].role, "textbox");
    assert_eq!(rep.snapshot.elements[2].ref_id, "@e3");
    assert_eq!(rep.snapshot.elements[2].role, "checkbox");
    assert_eq!(rep.snapshot.elements[3].ref_id, "@e4");
    assert_eq!(rep.snapshot.elements[3].role, "button");
    assert!(!rep.snapshot.text.contains("Invisible"));
    assert!(!rep.snapshot.text.contains("csrf"));

    // Click checkbox @e3 -> checked becomes true
    let click_rep = engine.click(None, "@e3").unwrap();
    assert_eq!(click_rep.snapshot.elements[2].checked, Some(true));

    // Interactive-only snapshot drops heading text
    let inter = engine
        .snapshot(None, SnapshotMode::Interactive, None)
        .unwrap();
    assert!(!inter.text.contains("# Welcome Agent"));
}

#[test]
fn quickjs_live_dom_mutation_and_sandboxes() {
    let mut cfg = EngineConfig::default();
    cfg.js.timeout_ms = 250; // Fast watchdog for unit test
    let mut engine = BrowserEngine::new(cfg);

    let html = r#"<!doctype html>
    <html><head><title>JS Test</title></head>
    <body>
      <div id="app">initial</div>
      <script>
        const app = document.getElementById('app');
        app.textContent = 'updated';
        const item = document.createElement('span');
        item.setAttribute('id', 'child');
        item.textContent = '42';
        app.appendChild(item);
        localStorage.setItem('k', 'v1');
      </script>
    </body></html>"#;

    let rep = engine
        .load_html(None, "https://example.com/js", html, true)
        .unwrap();
    assert!(rep.js_error.is_none(), "unexpected JS error: {:?}", rep.js_error);

    let ev = engine
        .eval_js(
            None,
            "document.getElementById('child').textContent + ':' + localStorage.getItem('k')",
        )
        .unwrap();
    assert_eq!(ev.value.as_str(), Some("42:v1"));

    // Verify 4 MiB memory limit blocks unbounded allocation safely
    let mem_boom = engine
        .eval_js(None, "const a = []; for (let i = 0; i < 200000; i++) a.push('x'.repeat(64)); a.length")
        .unwrap();
    assert!(
        mem_boom.error.is_some(),
        "expected memory limit error, got {:?}",
        mem_boom
    );

    // Verify infinite loop is interrupted by watchdog
    let hang = engine.eval_js(None, "while (true) {}").unwrap();
    assert!(
        hang.error.is_some(),
        "expected interrupt watchdog error, got {:?}",
        hang
    );
}

#[test]
fn markdown_and_structured_extract_work() {
    let mut engine = BrowserEngine::new(EngineConfig::default());
    let html = r#"<!doctype html>
    <html><head><title>Articles</title></head>
    <body>
      <nav><a href="/">Home</a></nav>
      <main>
        <h1>Top News</h1>
        <article class="post"><a class="title" href="/p/1">First Post</a><span class="pts">100</span></article>
        <article class="post"><a class="title" href="/p/2">Second Post</a><span class="pts">250</span></article>
      </main>
    </body></html>"#;

    engine
        .load_html(None, "https://news.example.com/", html, false)
        .unwrap();

    let md = engine.markdown(None, true, 5000).unwrap();
    assert!(md.contains("Top News"));
    assert!(md.contains("First Post"));
    assert!(!md.contains("Home"));

    let rows = engine
        .extract(
            None,
            "article.post",
            &[
                ("title".into(), ".title".into()),
                ("url".into(), ".title@href".into()),
                ("points".into(), ".pts".into()),
            ],
            10,
        )
        .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["title"], json!("First Post"));
    assert_eq!(rows[0]["url"], json!("/p/1"));
    assert_eq!(rows[1]["points"], json!("250"));
}

#[test]
fn mcp_jsonrpc_lifecycle() {
    let mut engine = BrowserEngine::new(EngineConfig::default());

    let init = handle_mcp_message(
        &mut engine,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        }),
    )
    .unwrap();
    assert_eq!(init["result"]["serverInfo"]["name"], json!("nano-browse"));

    let list = handle_mcp_message(
        &mut engine,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
    )
    .unwrap();
    let tools = list["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "browse_open"));
    assert!(tools.iter().any(|t| t["name"] == "browse_memory"));
    assert!(tools.iter().any(|t| t["name"] == "browse_screenshot"));

    let mem_call = handle_mcp_message(
        &mut engine,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "browse_memory", "arguments": { "compact": false, "headless": true } }
        }),
    )
    .unwrap();
    assert_eq!(mem_call["result"]["isError"], json!(false));
    assert!(mem_call["result"]["structuredContent"]["tabs_open"] == json!(1));
}

use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nano_browse::server;
use nano_browse::storage::{
    BrowserSettings, BrowserStore, SavedTab, apply_webview_local_state, decode_base64,
    png_dimensions,
};

#[test]
fn end_to_end_benchmark_passes() {
    let rep = bench::run_benchmark().unwrap();
    assert!(rep.passed);
    assert!(rep.steps.len() >= 6);
}

#[test]
fn capture_session_and_bookmark_import_work() {
    let tmp = std::env::temp_dir().join(format!(
        "nano_browse_cap_test_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let store = BrowserStore::new_in_dir(tmp.clone());

    // 1x1 transparent PNG base64
    let b64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";
    let bytes = decode_base64(b64).unwrap();
    assert_eq!(png_dimensions(&bytes), (1, 1));

    // HTML bookmark import
    let html = r#"<DL><DT><A HREF="https://crates.io">Crates</A><DT><A HREF="https://docs.rs">Docs.rs</A></DL>"#;
    assert_eq!(store.import_bookmarks_html(html), 2);
    assert_eq!(store.import_bookmarks_html(html), 0); // deduplicated

    // Session save & restore
    store.save_session(
        &[
            SavedTab { url: "https://example.com".into(), title: "Ex".into(), pinned: true, group: String::new(), group_color: String::new(), workspace: "personal".into() },
            SavedTab { url: "https://rust-lang.org".into(), title: "Rust".into(), pinned: false, group: String::new(), group_color: String::new(), workspace: "personal".into() },
        ],
        1,
    );
    let sess = store.load_session().unwrap();
    assert_eq!(sess.tabs.len(), 2);
    assert_eq!(sess.active_idx, 1);
    assert!(sess.tabs[0].pinned);
    assert!(!sess.tabs[1].pinned);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn settings_and_doh_local_state_defaults() {
    let tmp = std::env::temp_dir().join(format!(
        "nano_browse_test_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let store = BrowserStore::new_in_dir(tmp.clone());
    let s = store.settings();
    assert!(s.doh_enabled, "DoH must be enabled by default");
    assert_eq!(s.doh_provider, "cloudflare");
    assert_eq!(s.layout_mode, "spatial");
    assert_eq!(
        s.resolved_doh_template(),
        "https://cloudflare-dns.com/dns-query"
    );
    assert!(s.build_browser_args().contains("--built-in-dns-client-enabled"));

    let prof = tmp.join("webview_profile");
    apply_webview_local_state(&prof, &s);
    let raw = std::fs::read_to_string(prof.join("EBWebView").join("Local State")).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed["dns_over_https"]["mode"], json!("secure"));
    assert_eq!(
        parsed["dns_over_https"]["templates"],
        json!("https://cloudflare-dns.com/dns-query")
    );
    assert_eq!(parsed["async_dns"]["enabled"], json!(true));

    // Toggle bookmark & record history
    assert!(!store.is_bookmarked("https://rust-lang.org"));
    assert!(store.toggle_bookmark("Rust", "https://rust-lang.org"));
    assert!(store.is_bookmarked("https://rust-lang.org"));
    store.record_history("Rust", "https://rust-lang.org");
    assert_eq!(store.history().len(), 1);
    store.record_history("Ignored Internal", "http://127.0.0.1:9333/settings");
    assert_eq!(store.history().len(), 1);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn http_hub_serves_settings_and_browser_state() {
    let tmp = std::env::temp_dir().join(format!(
        "nano_browse_hub_test_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let store = Arc::new(BrowserStore::new_in_dir(tmp.clone()));
    let engine = Arc::new(Mutex::new(BrowserEngine::new(EngineConfig::default())));
    let stop = Arc::new(AtomicBool::new(false));
    let seq = Arc::new(AtomicU64::new(0));

    let (port, handle) = server::spawn_background_daemon_with_store(
        19440,
        engine,
        store,
        None,
        None,
        Arc::clone(&stop),
        seq,
    )
    .expect("spawn test daemon");

    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(4)))
        .build()
        .new_agent();

    let html = agent
        .get(&format!("http://127.0.0.1:{port}/settings"))
        .call()
        .unwrap()
        .body_mut()
        .read_to_string()
        .unwrap();
    assert!(html.contains("DNS-over-HTTPS"));

    let err_html = agent
        .get(&format!("http://127.0.0.1:{port}/error?url=https://bad.invalid&err=13&http=0"))
        .call()
        .unwrap()
        .body_mut()
        .read_to_string()
        .unwrap();
    assert!(err_html.contains("NanoBrowse"));
    assert!(err_html.contains("ERR_NAME_NOT_RESOLVED"));
    assert!(!err_html.contains("Microsoft Edge"));

    let st_raw = agent
        .get(&format!("http://127.0.0.1:{port}/v1/browser/state"))
        .call()
        .unwrap()
        .body_mut()
        .read_to_string()
        .unwrap();
    let st_json: serde_json::Value = serde_json::from_str(&st_raw).unwrap();
    assert_eq!(st_json["settings"]["doh_enabled"], json!(true));
    assert_eq!(st_json["settings"]["layout_mode"], json!("spatial"));
    assert_eq!(
        st_json["resolved_doh_template"],
        json!("https://cloudflare-dns.com/dns-query")
    );

    let patch_raw = agent
        .post(&format!("http://127.0.0.1:{port}/v1/browser/settings"))
        .send_json(json!({ "layout_mode": "compact_rail" }))
        .unwrap()
        .body_mut()
        .read_to_string()
        .unwrap();
    let patch_json: serde_json::Value = serde_json::from_str(&patch_raw).unwrap();
    assert_eq!(patch_json["settings"]["layout_mode"], json!("compact_rail"));

    // Verify short URL normalization and smart brand title derivation on bookmark save
    assert_eq!(
        nano_browse::storage::normalize_user_url("tiktok.com"),
        "https://tiktok.com"
    );
    assert_eq!(
        nano_browse::storage::normalize_user_url("localhost:3000"),
        "http://localhost:3000"
    );
    let bm_raw = agent
        .post(&format!("http://127.0.0.1:{port}/v1/browser/bookmarks"))
        .send_json(json!({ "title": "", "url": "tiktok.com", "folder": "" }))
        .unwrap()
        .body_mut()
        .read_to_string()
        .unwrap();
    let bm_json: serde_json::Value = serde_json::from_str(&bm_raw).unwrap();
    assert_eq!(bm_json["item"]["url"], json!("https://tiktok.com"));
    assert_eq!(bm_json["item"]["title"], json!("TikTok"));

    let sug_raw = agent
        .get(&format!("http://127.0.0.1:{port}/v1/browser/suggest?q="))
        .call()
        .unwrap()
        .body_mut()
        .read_to_string()
        .unwrap();
    let sug_json: serde_json::Value = serde_json::from_str(&sug_raw).unwrap();
    assert_eq!(sug_json["query"], json!(""));
    assert_eq!(sug_json["suggestions"], json!([]));

    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = handle.join();
    let _ = BrowserSettings::default();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn theme_language_sync_bundle_and_external_discovery() {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp1 = std::env::temp_dir().join(format!("nano_browse_sync_src_{ts}"));
    let tmp2 = std::env::temp_dir().join(format!("nano_browse_sync_dst_{ts}"));

    let src = BrowserStore::new_in_dir(tmp1.clone());
    let mut s = src.settings();
    assert_eq!(s.theme_mode, "system");
    assert_eq!(s.language, "vi");
    assert_eq!(s.tab_snooze_minutes, 0);
    assert!(s.auto_sync);

    s.theme_mode = "light".to_string();
    s.language = "en".to_string();
    s.auto_sync = false;
    src.update_settings(s);
    src.create_bookmark_folder("DevWork");
    assert!(src.toggle_bookmark("Rust Lang", "https://www.rust-lang.org/"));
    src.record_history("Rust Book", "https://doc.rust-lang.org/book/");
    src.save_session(
        &[SavedTab {
            url: "https://www.rust-lang.org/".into(),
            title: "Rust".into(),
            pinned: false,
            group: String::new(),
            group_color: String::new(),
            workspace: "personal".into(),
        }],
        0,
    );

    let bundle = src.export_sync_bundle();
    assert_eq!(bundle["version"], json!(3));
    assert!(bundle["bookmark_folders"].as_array().unwrap().iter().any(|x| x == "DevWork"));
    assert_eq!(bundle["history"].as_array().unwrap().len(), 1);

    let dst = BrowserStore::new_in_dir(tmp2.clone());
    let (bm_added, tabs_cnt) = dst.import_sync_bundle(&bundle).expect("import sync bundle");
    assert_eq!(bm_added, 1);
    assert_eq!(tabs_cnt, 1);
    let dst_s = dst.settings();
    assert_eq!(dst_s.theme_mode, "light");
    assert_eq!(dst_s.language, "en");
    assert!(!dst_s.auto_sync);
    assert!(dst.is_bookmarked("https://www.rust-lang.org/"));
    assert!(dst.bookmark_folders().iter().any(|f| f == "DevWork"));
    assert_eq!(dst.history().len(), 1);

    // Cross-browser profile discovery must run safely on host Windows PC
    let profiles = dst.discover_external_profiles();
    for p in &profiles {
        assert!(!p.browser.is_empty());
        assert!(!p.path.is_empty());
    }

    let _ = std::fs::remove_dir_all(&tmp1);
    let _ = std::fs::remove_dir_all(&tmp2);
}

#[test]
fn bookmark_tree_import_folders_and_dpapi_vault_work() {
    use nano_browse::storage::{collect_chromium_bookmarks_tree, dpapi_decrypt, dpapi_encrypt};

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp = std::env::temp_dir().join(format!("nano_browse_tree_{ts}"));
    let store = BrowserStore::new_in_dir(tmp.clone());

    let opera_json = json!({
        "roots": {
            "bookmark_bar": {
                "type": "folder",
                "name": "Thanh dấu trang",
                "children": [
                    { "type": "url", "name": "Top Bar Link", "url": "https://topbar.example.com" },
                    {
                        "type": "folder",
                        "name": "Công Cụ",
                        "children": [
                            { "type": "url", "name": "Rust Docs", "url": "https://docs.rs" },
                            {
                                "type": "folder",
                                "name": "AI",
                                "children": [
                                    { "type": "url", "name": "OpenAI", "url": "https://openai.com" }
                                ]
                            }
                        ]
                    }
                ]
            },
            "custom_root": {
                "userRoot": {
                    "type": "folder",
                    "name": "Bookmark khác",
                    "children": [
                        { "type": "url", "name": "Other Item", "url": "https://other.example.com" }
                    ]
                },
                "trash": {
                    "type": "folder",
                    "name": "Thùng rác",
                    "children": [
                        { "type": "url", "name": "Deleted Item", "url": "https://deleted.example.com" }
                    ]
                }
            }
        }
    });

    let entries = collect_chromium_bookmarks_tree(&opera_json);
    assert!(entries.iter().any(|(_, u, f)| u == "https://topbar.example.com" && f.is_empty()));
    assert!(entries.iter().any(|(_, u, f)| u == "https://docs.rs" && f == "Công Cụ"));
    assert!(entries.iter().any(|(_, u, f)| u == "https://openai.com" && f == "Công Cụ / AI"));
    assert!(entries.iter().any(|(_, u, f)| u == "https://other.example.com" && f == "Bookmark khác"));
    assert!(!entries.iter().any(|(_, u, _)| u == "https://deleted.example.com"));

    // Existing flat bookmark gets organized cleanly when re-synced
    store.add_bookmark("Docs Old", "https://docs.rs", "Default");
    let (added, updated) = store.upsert_imported_bookmarks(entries, true);
    assert_eq!(added, 3);
    assert_eq!(updated, 1);

    store.rename_bookmark_folder("Công Cụ", "Tools");
    let bms = store.bookmarks();
    assert!(bms.iter().any(|b| b.url == "https://docs.rs" && b.folder == "Tools"));
    assert!(bms.iter().any(|b| b.url == "https://openai.com" && b.folder == "Tools / AI"));

    // Windows DPAPI round-trip
    #[cfg(target_os = "windows")]
    {
        let enc = dpapi_encrypt(b"hunter2-secret").expect("dpapi encrypt");
        let dec = dpapi_decrypt(&enc).expect("dpapi decrypt");
        assert_eq!(dec, b"hunter2-secret");
    }

    assert!(BrowserSettings::default().autofill_enabled);
    store.reset_synced_data_to_default();
    let bms_after_reset = store.bookmarks();
    assert_eq!(bms_after_reset.len(), 4);
    assert!(bms_after_reset.iter().all(|b| b.folder.is_empty()));
    assert!(!bms_after_reset.iter().any(|b| b.url.contains("vnexpress") || b.url.contains("wikipedia")));
    assert!(store.bookmark_folders().is_empty());

    // Legacy 6-item seeded profile migration check on reload
    let legacy_tmp = std::env::temp_dir().join(format!("nano_browse_legacy_{ts}"));
    std::fs::create_dir_all(&legacy_tmp).unwrap();
    std::fs::write(
        legacy_tmp.join("bookmarks.json"),
        serde_json::to_string_pretty(&json!([
            { "id": "bm_1", "title": "Google", "url": "https://www.google.com", "folder": "Công cụ", "created_ms": 1 },
            { "id": "bm_2", "title": "YouTube", "url": "https://www.youtube.com", "folder": "Giải trí", "created_ms": 1 },
            { "id": "bm_3", "title": "GitHub", "url": "https://github.com", "folder": "Công cụ", "created_ms": 1 },
            { "id": "bm_4", "title": "VnExpress", "url": "https://vnexpress.net", "folder": "Tin tức", "created_ms": 1 },
            { "id": "bm_5", "title": "ChatGPT", "url": "https://chatgpt.com", "folder": "AI", "created_ms": 1 },
            { "id": "bm_6", "title": "Wikipedia", "url": "https://vi.wikipedia.org", "folder": "Học tập", "created_ms": 1 }
        ])).unwrap(),
    ).unwrap();
    std::fs::write(
        legacy_tmp.join("bookmark_folders.json"),
        r#"["Công cụ","Giải trí","Tin tức","AI","Học tập"]"#,
    ).unwrap();
    let migrated_store = BrowserStore::new_in_dir(legacy_tmp.clone());
    assert_eq!(migrated_store.bookmarks().len(), 4);
    assert!(migrated_store.bookmarks().iter().all(|b| b.folder.is_empty()));
    assert!(migrated_store.bookmark_folders().is_empty());
    let _ = std::fs::remove_dir_all(&legacy_tmp);

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn tunnel_tls_record_split_and_doh_endpoints_work() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::AtomicBool;
    use std::sync::Arc;
    use std::time::{SystemTime, UNIX_EPOCH};

    use nano_browse::storage::{BrowserSettings, BrowserStore};
    use nano_browse::tunnel::{fragment_tls_client_hello, spawn_smart_tunnel};

    let def = BrowserSettings::default();
    assert!(def.anti_dpi);
    let eps = def.doh_ip_endpoints();
    assert_eq!(eps.first().map(String::as_str), Some("https://1.1.1.1/dns-query"));

    // Build synthetic RFC 8446 TLS 1.3 ClientHello containing `www.bbc.com`
    let mut hello_body = vec![0x01, 0x00, 0x00, 0x20, 0x03, 0x03];
    hello_body.extend_from_slice(&[0x42u8; 20]);
    hello_body.extend_from_slice(b"\x00\x0bwww.bbc.com\x00\x17\x00\x1d");
    let mut rec = vec![0x16, 0x03, 0x01];
    rec.extend_from_slice(&(hello_body.len() as u16).to_be_bytes());
    rec.extend_from_slice(&hello_body);

    let (p1, p2) = fragment_tls_client_hello(&rec, "www.bbc.com").expect("should split TLS ClientHello");
    assert_eq!(&p1[0..3], &[0x16, 0x03, 0x01]);
    assert_eq!(&p2[0..3], &[0x16, 0x03, 0x01]);
    let l1 = u16::from_be_bytes([p1[3], p1[4]]) as usize;
    let l2 = u16::from_be_bytes([p2[3], p2[4]]) as usize;
    assert_eq!(l1 + l2, hello_body.len());
    let mut reassembled = Vec::new();
    reassembled.extend_from_slice(&p1[5..]);
    reassembled.extend_from_slice(&p2[5..]);
    assert_eq!(reassembled, hello_body);

    // Local echo server + tunnel CONNECT relay check (splitting 1 record into 2 adds 1 extra 5-byte TLS header)
    let split_total_len = rec.len() + 5;
    let target_srv = TcpListener::bind("127.0.0.1:0").unwrap();
    let target_port = target_srv.local_addr().unwrap().port();
    let srv_handle = std::thread::spawn(move || {
        if let Ok((mut s, _)) = target_srv.accept() {
            let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(3)));
            let mut buf = [0u8; 256];
            let mut total = Vec::new();
            while total.len() < split_total_len {
                match s.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => total.extend_from_slice(&buf[..n]),
                }
            }
            let _ = s.write_all(&total);
        }
    });

    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let tmp = std::env::temp_dir().join(format!("nano_browse_tunnel_{ts}"));
    let store = Arc::new(BrowserStore::new_in_dir(tmp.clone()));
    let stop = Arc::new(AtomicBool::new(false));
    let (tun_port, tun_handle) = spawn_smart_tunnel(store, Arc::clone(&stop)).expect("spawn tunnel");

    let mut cli = std::net::TcpStream::connect(("127.0.0.1", tun_port)).unwrap();
    cli.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
    let req = format!("CONNECT 127.0.0.1:{target_port} HTTP/1.1\r\nHost: 127.0.0.1:{target_port}\r\n\r\n");
    cli.write_all(req.as_bytes()).unwrap();
    let mut head_resp = [0u8; 128];
    let n = cli.read(&mut head_resp).unwrap();
    assert!(String::from_utf8_lossy(&head_resp[..n]).contains("200 Connection Established"));

    // Send synthetic ClientHello through tunnel; tunnel splits across SNI (fallback midpoint) and relays cleanly
    cli.write_all(&rec).unwrap();
    let mut echoed = vec![0u8; split_total_len];
    cli.read_exact(&mut echoed).unwrap();
    assert_eq!(&echoed[0..3], &[0x16, 0x03, 0x01]);
    let el1 = u16::from_be_bytes([echoed[3], echoed[4]]) as usize;
    let header2_start = 5 + el1;
    assert_eq!(&echoed[header2_start..header2_start + 3], &[0x16, 0x03, 0x01]);
    let mut reconstructed_via_tunnel = Vec::new();
    reconstructed_via_tunnel.extend_from_slice(&echoed[5..header2_start]);
    reconstructed_via_tunnel.extend_from_slice(&echoed[header2_start + 5..]);
    assert_eq!(reconstructed_via_tunnel, hello_body);

    drop(cli);
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = srv_handle.join();
    let _ = tun_handle.join();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn wallpaper_range_streaming_notes_allowlist_and_agent_spec() {
    use nano_browse::server;
    use nano_browse::storage::BrowserStore;
    use std::io::Read;
    use std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    };
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let tmp = std::env::temp_dir().join(format!("nano_browse_wp_{ts}"));
    let store = Arc::new(BrowserStore::new_in_dir(tmp.clone()));
    let engine = Arc::new(Mutex::new(BrowserEngine::new(EngineConfig::default())));
    let stop = Arc::new(AtomicBool::new(false));
    let seq = Arc::new(AtomicU64::new(0));

    let (port, handle) = server::spawn_background_daemon_with_store(
        19460,
        engine,
        Arc::clone(&store),
        None,
        None,
        Arc::clone(&stop),
        seq,
    )
    .expect("spawn wp test daemon");

    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(4)))
        .http_status_as_error(false)
        .build()
        .new_agent();

    // 1. Upload synthetic video wallpaper and verify 200 + 206 Range streaming
    let payload: Vec<u8> = (0u8..=255).collect();
    let mut up_resp = agent
        .post(&format!("http://127.0.0.1:{port}/v1/browser/wallpaper/upload?ext=mp4"))
        .header("Content-Type", "video/mp4")
        .send(&payload[..])
        .unwrap();
    assert_eq!(up_resp.status().as_u16(), 200);
    let up_json: serde_json::Value =
        serde_json::from_str(&up_resp.body_mut().read_to_string().unwrap()).unwrap();
    assert_eq!(up_json["settings"]["wallpaper_mode"], "video");
    assert_eq!(up_json["settings"]["wallpaper_mime"], "video/mp4");

    let mut full_resp = agent
        .get(&format!("http://127.0.0.1:{port}/v1/browser/wallpaper/media"))
        .call()
        .unwrap();
    assert_eq!(full_resp.status().as_u16(), 200);
    let mut got_full = Vec::new();
    full_resp.body_mut().as_reader().read_to_end(&mut got_full).unwrap();
    assert_eq!(got_full, payload);

    let mut range_resp = agent
        .get(&format!("http://127.0.0.1:{port}/v1/browser/wallpaper/media"))
        .header("Range", "bytes=0-31")
        .call()
        .unwrap();
    assert_eq!(range_resp.status().as_u16(), 206);
    assert_eq!(
        range_resp
            .headers()
            .get("Content-Range")
            .and_then(|v| v.to_str().ok()),
        Some("bytes 0-31/256")
    );
    let mut got_range = Vec::new();
    range_resp.body_mut().as_reader().read_to_end(&mut got_range).unwrap();
    assert_eq!(got_range, payload[0..32]);

    // 2. Reset wallpaper clears file & returns 404 on media route
    let reset_resp = agent
        .post(&format!("http://127.0.0.1:{port}/v1/browser/wallpaper/reset"))
        .header("Content-Type", "application/json")
        .send(b"{}")
        .unwrap();
    assert_eq!(reset_resp.status().as_u16(), 200);
    let after_reset = agent
        .get(&format!("http://127.0.0.1:{port}/v1/browser/wallpaper/media"))
        .call()
        .unwrap();
    assert_eq!(after_reset.status().as_u16(), 404);

    // 3. Quick Notes CRUD
    let mut n_resp = agent
        .post(&format!("http://127.0.0.1:{port}/v1/browser/notes"))
        .header("Content-Type", "application/json")
        .send(
            json!({ "title": "Spec Note", "content": "Check CDP port", "url": "https://example.com" })
                .to_string()
                .as_bytes(),
        )
        .unwrap();
    assert_eq!(n_resp.status().as_u16(), 200);
    let n_json: serde_json::Value =
        serde_json::from_str(&n_resp.body_mut().read_to_string().unwrap()).unwrap();
    let note_id = n_json["note"]["id"].as_str().unwrap().to_string();
    assert_eq!(store.notes().len(), 1);
    let del_resp = agent
        .delete(&format!("http://127.0.0.1:{port}/v1/browser/notes?id={note_id}"))
        .call()
        .unwrap();
    assert_eq!(del_resp.status().as_u16(), 200);
    assert!(store.notes().is_empty());

    // 4. Per-site Shield allowlist toggle & subdomain matching
    let al_resp = agent
        .post(&format!("http://127.0.0.1:{port}/v1/browser/shield/allowlist"))
        .header("Content-Type", "application/json")
        .send(b"{\"host\":\"example.com\"}")
        .unwrap();
    assert_eq!(al_resp.status().as_u16(), 200);
    assert!(store.is_host_allowlisted("sub.example.com"));
    let _ = agent
        .post(&format!("http://127.0.0.1:{port}/v1/browser/shield/allowlist"))
        .header("Content-Type", "application/json")
        .send(b"{\"host\":\"example.com\"}")
        .unwrap();
    assert!(!store.is_host_allowlisted("sub.example.com"));

    // 5. Agent Spec & CLI args check
    let mut spec_resp = agent
        .get(&format!("http://127.0.0.1:{port}/v1/agent/spec"))
        .call()
        .unwrap();
    assert_eq!(spec_resp.status().as_u16(), 200);
    let spec: serde_json::Value =
        serde_json::from_str(&spec_resp.body_mut().read_to_string().unwrap()).unwrap();
    assert_eq!(spec["protocol_version"], "2.0");
    let acts = spec["actions"].as_array().unwrap();
    for req_act in ["hover", "type", "press_key", "scroll", "select", "wait_for", "extract", "console_logs", "network_log"] {
        assert!(acts.iter().any(|x| x == req_act), "missing action {req_act}");
    }

    let args = store
        .settings()
        .build_browser_args_with_tunnel(Some(8899), Some(9225));
    assert!(args.contains("--remote-debugging-port=9225"));
    assert!(args.contains("--remote-allow-origins=*"));
    assert!(args.contains("--proxy-server=127.0.0.1:8899"));

    stop.store(true, Ordering::Relaxed);
    let _ = handle.join();
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn strip_tracking_params_and_mcp_chrome_tools() {
    use nano_browse::storage::strip_tracking_params;

    let dirty = "https://shop.example.com/item?id=42&utm_source=newsletter&fbclid=IwAR0&gclid=xyz&keep=yes#reviews";
    let clean = strip_tracking_params(dirty);
    assert_eq!(clean, "https://shop.example.com/item?id=42&keep=yes#reviews");

    let mut engine = BrowserEngine::new(EngineConfig::default());
    let tools_resp = handle_mcp_message(
        &mut engine,
        &json!({ "jsonrpc": "2.0", "id": 10, "method": "tools/list" }),
    )
    .unwrap();
    let tools = tools_resp["result"]["tools"].as_array().unwrap();
    for expected in [
        "browse_hover",
        "browse_type",
        "browse_press_key",
        "browse_scroll",
        "browse_select",
        "browse_wait_for",
        "browse_forward",
        "browse_reload",
        "browse_console",
        "browse_network",
    ] {
        assert!(
            tools.iter().any(|t| t["name"] == expected),
            "missing MCP tool {expected}"
        );
    }
    let shot = tools.iter().find(|t| t["name"] == "browse_screenshot").unwrap();
    assert!(shot["inputSchema"]["properties"].get("annotate").is_some());
}

#[test]
fn e2ee_vault_and_notes_sync_roundtrip() {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp1 = std::env::temp_dir().join(format!("nb_e2ee_pc1_{ts}"));
    let tmp2 = std::env::temp_dir().join(format!("nb_e2ee_pc2_{ts}"));

    let pc1 = BrowserStore::new_in_dir(tmp1.clone());
    pc1.upsert_saved_login("https://github.com/login", "alice@example.com", "SuperSecret!99")
        .expect("save login");
    pc1.upsert_note(Some("n1"), "Recovery Codes", "alpha-beta-gamma", "https://github.com");
    pc1.set_e2ee_passphrase("MasterVaultPass!2026")
        .expect("set passphrase");

    let bundle = pc1.export_sync_bundle();
    assert_eq!(bundle["version"], json!(3));
    assert!(bundle["e2ee_vault"].is_object());
    assert!(bundle["notes"].as_array().unwrap().is_empty());
    let bundle_raw = serde_json::to_string(&bundle).unwrap();
    assert!(!bundle_raw.contains("SuperSecret!99"));
    assert!(!bundle_raw.contains("alpha-beta-gamma"));

    let pc2 = BrowserStore::new_in_dir(tmp2.clone());
    pc2.import_sync_bundle(&bundle).expect("import e2ee bundle");
    let st_locked = pc2.sync_status();
    assert!(st_locked.e2ee_locked);
    assert!(pc2.saved_logins_view().is_empty());
    assert!(pc2.notes().is_empty());

    assert!(pc2.set_e2ee_passphrase("WrongPass123").is_err());
    assert!(pc2.sync_status().e2ee_locked);

    let (unlocked_logins, unlocked_notes) = pc2
        .set_e2ee_passphrase("MasterVaultPass!2026")
        .expect("unlock with correct passphrase");
    assert_eq!(unlocked_logins, 1);
    assert_eq!(unlocked_notes, 1);
    assert!(!pc2.sync_status().e2ee_locked);
    assert!(pc2.sync_status().e2ee_enabled);

    let creds = pc2.credentials_for_url("https://github.com/login");
    assert_eq!(creds.len(), 1);
    assert_eq!(creds[0].0, "alice@example.com");
    assert_eq!(creds[0].1, "SuperSecret!99");
    assert_eq!(pc2.notes()[0].content, "alpha-beta-gamma");

    let _ = std::fs::remove_dir_all(&tmp1);
    let _ = std::fs::remove_dir_all(&tmp2);
}

#[test]
fn crx3_and_zip_extension_unpack_and_manifest_parsing() {
    use nano_browse::storage::extract_crx_public_key_b64;

    fn pb_varint(mut v: u64, out: &mut Vec<u8>) {
        loop {
            let mut b = (v & 0x7f) as u8;
            v >>= 7;
            if v != 0 {
                b |= 0x80;
            }
            out.push(b);
            if v == 0 {
                break;
            }
        }
    }
    fn pb_bytes(field_num: u64, data: &[u8], out: &mut Vec<u8>) {
        pb_varint((field_num << 3) | 2, out);
        pb_varint(data.len() as u64, out);
        out.extend_from_slice(data);
    }

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("nb_ext_pack_{ts}"));
    let src_dir = root.join("src_ext");
    let loc_dir = src_dir.join("_locales").join("en");
    let ico_dir = src_dir.join("icons");
    let store_dir = root.join("store");
    std::fs::create_dir_all(&loc_dir).unwrap();
    std::fs::create_dir_all(&ico_dir).unwrap();
    std::fs::write(
        src_dir.join("manifest.json"),
        serde_json::to_vec_pretty(&json!({
            "manifest_version": 3,
            "name": "__MSG_extName__",
            "version": "1.4.2",
            "default_locale": "en",
            "description": "__MSG_extDesc__",
            "icons": { "32": "icons/ext32.png" },
            "action": { "default_popup": "/popup.html" },
            "options_ui": { "page": "options.html" }
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        loc_dir.join("messages.json"),
        serde_json::to_vec(&json!({
            "extName": { "message": "NanoHelper Ext" },
            "extDesc": { "message": "Localized test extension" }
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(src_dir.join("popup.html"), b"<html><body>Popup</body></html>").unwrap();
    std::fs::write(ico_dir.join("ext32.png"), b"\x89PNG\r\n\x1a\n").unwrap();

    let zip_path = root.join("ext.zip");
    let tar_status = std::process::Command::new("tar.exe")
        .args([
            "-a",
            "-cf",
            &zip_path.to_string_lossy(),
            "-C",
            &src_dir.to_string_lossy(),
            ".",
        ])
        .status()
        .expect("run tar.exe");
    assert!(tar_status.success());
    let zip_bytes = std::fs::read(&zip_path).unwrap();

    // Build authentic multi-proof CRX3 header matching real Chrome Web Store structure:
    // Proof 1 (field 2 RSA): Google publisher key
    // Proof 2 (field 2 RSA): Developer key `b"abc"` (base64 "YWJj") -> matches field 10000 crx_id
    // Proof 3 (field 3 ECDSA): Secondary ECDSA key
    let mut proof1 = Vec::new();
    pb_bytes(1, b"google-publisher-spki-key-1", &mut proof1);
    pb_bytes(2, b"sig1", &mut proof1);

    let mut proof2 = Vec::new();
    pb_bytes(1, b"abc", &mut proof2);
    pb_bytes(2, b"sig2", &mut proof2);

    let mut proof3 = Vec::new();
    pb_bytes(1, b"ecdsa-secondary-spki-key-3", &mut proof3);
    pb_bytes(2, b"sig3", &mut proof3);

    // NIST FIPS 180-4 SHA-256("abc")[..16]
    let abc_crx_id: [u8; 16] = [
        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22,
        0x23,
    ];
    let mut signed_hdr = Vec::new();
    pb_bytes(1, &abc_crx_id, &mut signed_hdr);

    let mut crx_hdr = Vec::new();
    pb_bytes(2, &proof1, &mut crx_hdr);
    pb_bytes(2, &proof2, &mut crx_hdr);
    pb_bytes(3, &proof3, &mut crx_hdr);
    pb_bytes(10000, &signed_hdr, &mut crx_hdr);

    let crx_path = root.join("ext.crx");
    let mut crx_bytes = Vec::new();
    crx_bytes.extend_from_slice(b"Cr24");
    crx_bytes.extend_from_slice(&3u32.to_le_bytes());
    crx_bytes.extend_from_slice(&(crx_hdr.len() as u32).to_le_bytes());
    crx_bytes.extend_from_slice(&crx_hdr);
    crx_bytes.extend_from_slice(&zip_bytes);
    std::fs::write(&crx_path, &crx_bytes).unwrap();

    assert_eq!(extract_crx_public_key_b64(&crx_bytes).as_deref(), Some("YWJj"));

    let store = BrowserStore::new_in_dir(store_dir);
    let mut meta = store
        .stage_extension_source(&crx_path)
        .expect("stage crx3 extension");
    assert_eq!(meta.name, "NanoHelper Ext");
    assert_eq!(meta.description, "Localized test extension");
    assert_eq!(meta.version, "1.4.2");
    assert_eq!(meta.manifest_version, 3);
    assert_eq!(meta.popup_path, "popup.html");
    assert_eq!(meta.options_path, "options.html");
    assert_eq!(meta.icon_rel_path, "icons/ext32.png");
    assert!(meta.pinned);

    let manifest_path = std::path::Path::new(&meta.path).join("manifest.json");
    assert!(manifest_path.is_file());
    let staged_manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&manifest_path).unwrap()).unwrap();
    assert_eq!(staged_manifest["key"].as_str(), Some("YWJj"));

    meta.id = "lkhigjlfpjbbbgjifbgececcmkbbkkbb".to_string();
    let ext_id = meta.id.clone();
    store.upsert_extension(meta);
    let (icon_file, icon_mime) = store
        .resolve_extension_icon_file(&ext_id)
        .expect("resolve extension icon file");
    assert!(icon_file.is_file());
    assert_eq!(icon_mime, "image/png");
    assert!(icon_file.ends_with(std::path::Path::new("icons").join("ext32.png")));

    assert!(store.set_extension_pinned(&ext_id, false));
    assert_eq!(store.extensions()[0].pinned, false);
    assert!(store.set_extension_pinned(&ext_id, true));
    assert_eq!(store.extensions()[0].pinned, true);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn semver_update_comparison() {
    use nano_browse::storage::compare_semver;
    use std::cmp::Ordering;

    assert_eq!(compare_semver("0.1.0", "v0.2.0"), Ordering::Less);
    assert_eq!(compare_semver("0.2.0", "0.2.0"), Ordering::Equal);
    assert_eq!(compare_semver("1.0.0", "0.9.9"), Ordering::Greater);
    assert_eq!(compare_semver("0.1.0", "v0.1.1-beta"), Ordering::Less);
}

#[test]
fn webstore_crx_rewrite_and_live_progress_download() {
    use nano_browse::storage::{
        BrowserStore, DownloadEntry, build_webstore_crx_download_url,
        download_url_to_path_with_progress, rewrite_webstore_crx_url,
    };
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    let built_url = build_webstore_crx_download_url("cfhdojbkjhnklbpkdaibdccddilifddb")
        .expect("build CWS url from ext id");
    assert!(built_url.starts_with("https://clients2.google.com/service/update2/crx?"));
    assert!(built_url.contains("cfhdojbkjhnklbpkdaibdccddilifddb"));
    assert!(built_url.contains("crx2"));
    assert!(build_webstore_crx_download_url("not-an-id").is_none());

    let dead_url = "https://permanently-removed.invalid/?response=redirect&os=win&arch=x64&prod=chromiumcrx&prodchannel=&prodversion=158.0.4370.61&lang=en-US&acceptformat=crx3,puff&x=id%3Dcfhdojbkjhnklbpkdaibdccddilifddb%26installsource%3Dondemand%26uc";
    let (rewritten, ext_id) = rewrite_webstore_crx_url(dead_url).expect("rewrite CWS url");
    assert_eq!(ext_id.as_deref(), Some("cfhdojbkjhnklbpkdaibdccddilifddb"));
    assert!(rewritten.starts_with("https://clients2.google.com/service/update2/crx?"));
    assert!(!rewritten.contains("puff"));
    assert!(rewritten.contains("crx2"));
    assert!(rewritten.contains("cfhdojbkjhnklbpkdaibdccddilifddb"));
    assert!(rewrite_webstore_crx_url("https://example.com/file.zip").is_none());

    let root = std::env::temp_dir().join(format!(
        "nb_dl_stream_test_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    ));
    let store_dir = root.join("store");
    let _ = std::fs::create_dir_all(&store_dir);

    let seed = vec![
        DownloadEntry {
            id: "dl_broken".into(),
            file_name: "cfhdojbkjhnklbpkdaibdccddilifddb_41143.crx".into(),
            url: dead_url.into(),
            path: "C:\\tmp\\cfh.crx".into(),
            total_bytes: 0,
            received_bytes: 0,
            state: "interrupted".into(),
            started_ms: 1,
        },
        DownloadEntry {
            id: "dl_broken_paused".into(),
            file_name: "cfhdojbkjhnklbpkdaibdccddilifddb_21822.crx".into(),
            url: dead_url.into(),
            path: "C:\\tmp\\cfh2.crx".into(),
            total_bytes: 0,
            received_bytes: 0,
            state: "paused".into(),
            started_ms: 1,
        },
        DownloadEntry {
            id: "dl_ok".into(),
            file_name: "hello.zip".into(),
            url: "https://example.com/hello.zip".into(),
            path: "C:\\tmp\\hello.zip".into(),
            total_bytes: 1234,
            received_bytes: 1234,
            state: "completed".into(),
            started_ms: 2,
        },
    ];
    std::fs::write(
        store_dir.join("downloads.json"),
        serde_json::to_string_pretty(&seed).unwrap(),
    )
    .unwrap();

    let store = BrowserStore::new_in_dir(store_dir);
    let kept = store.downloads();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, "dl_ok");

    store.upsert_download(DownloadEntry {
        id: "dl_paused_cws".into(),
        file_name: "cfhdojbkjhnklbpkdaibdccddilifddb_99.crx".into(),
        url: built_url,
        path: "C:\\tmp\\cfh99.crx".into(),
        total_bytes: 0,
        received_bytes: 0,
        state: "paused".into(),
        started_ms: 3,
    });
    store.remove_broken_webstore_downloads("cfhdojbkjhnklbpkdaibdccddilifddb");
    assert_eq!(store.downloads().len(), 1);

    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind test HTTP server");
    let port = listener.local_addr().unwrap().port();
    let total_len = 256 * 1024usize;
    let payload: Vec<u8> = (0..total_len).map(|i| (i % 251) as u8).collect();
    let payload_srv = payload.clone();
    let srv = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut req_buf = [0u8; 1024];
            let _ = stream.read(&mut req_buf);
            let hdr = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n",
                payload_srv.len()
            );
            let _ = stream.write_all(hdr.as_bytes());
            for chunk in payload_srv.chunks(32 * 1024) {
                let _ = stream.write_all(chunk);
                let _ = stream.flush();
                thread::sleep(Duration::from_millis(60));
            }
        }
    });

    let snapshots: Arc<Mutex<Vec<(String, i64, i64)>>> = Arc::new(Mutex::new(Vec::new()));
    let snapshots_cb = Arc::clone(&snapshots);
    let store_ref = &store;
    let dest_file = root.join("downloads").join("ext.crx");
    let res = download_url_to_path_with_progress(
        store_ref,
        "dl_stream_1",
        "ext.crx",
        &format!("http://127.0.0.1:{port}/ext.crx"),
        &dest_file,
        None,
        true,
        || {
            if let Some(d) = store_ref.downloads().into_iter().find(|x| x.id == "dl_stream_1") {
                snapshots_cb
                    .lock()
                    .unwrap()
                    .push((d.state, d.received_bytes, d.total_bytes));
            }
        },
    )
    .expect("download stream completed");
    let _ = srv.join();

    assert_eq!(res.state, "completed");
    assert_eq!(res.received_bytes, total_len as i64);
    assert_eq!(res.total_bytes, total_len as i64);
    assert_eq!(std::fs::read(&dest_file).unwrap(), payload);

    let snaps = snapshots.lock().unwrap();
    assert!(
        snaps
            .iter()
            .any(|(st, rx, tot)| st == "in_progress" && *rx > 0 && *rx < *tot),
        "expected intermediate in_progress updates, got {:?}",
        *snaps
    );
    assert_eq!(snaps.last().unwrap().0, "completed");

    let _ = std::fs::remove_dir_all(&root);
}
