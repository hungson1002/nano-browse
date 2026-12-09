use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;
use tiny_http::{Header, Response, Server, StatusCode};

use crate::engine::{BrowserEngine, EngineConfig};
use crate::memory;

#[derive(Debug, Clone, Serialize)]
pub struct BenchStep {
    pub step: String,
    pub elapsed_ms: u128,
    pub working_set_mb: f64,
    pub private_mb: f64,
    pub details: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchReport {
    pub passed: bool,
    pub steps: Vec<BenchStep>,
    pub peak_working_set_mb: f64,
    pub final_working_set_mb: f64,
    pub final_private_mb: f64,
}

fn spawn_mock_site() -> (String, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let server = Server::http("127.0.0.1:0").expect("bind mock server");
    let addr = server.server_addr().to_ip().unwrap();
    let base_url = format!("http://127.0.0.1:{}", addr.port());
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    let handle = thread::spawn(move || {
        while !stop_flag.load(Ordering::Relaxed) {
            match server.recv_timeout(Duration::from_millis(50)) {
                Ok(Some(mut req)) => {
                    let url_path = req.url().to_string();
                    let method = req.method().as_str().to_string();
                    let has_session = req.headers().iter().any(|h| {
                        h.field.as_str().as_str().eq_ignore_ascii_case("cookie")
                            && h.value.as_str().contains("nb_sess=agent_ok")
                    });

                    if method == "GET" && url_path == "/login" {
                        let html = r#"<!doctype html><html><head><title>Agent Portal Login</title>
                        <style>body { font-family: sans-serif; }</style></head>
                        <body>
                          <h1>Sign In</h1>
                          <form action="/auth" method="POST">
                            <input type="text" name="user" placeholder="Username" />
                            <input type="password" name="pass" placeholder="Password" />
                            <button type="submit" name="btn" value="go">Login</button>
                          </form>
                          <img src="/logo.png" alt="Portal Logo" />
                        </body></html>"#;
                        let h = Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap();
                        let _ = req.respond(Response::from_string(html).with_header(h));
                    } else if method == "POST" && url_path == "/auth" {
                        let mut body = String::new();
                        let _ = req.as_reader().read_to_string(&mut body);
                        if body.contains("user=agent") && body.contains("pass=secret") {
                            let c = Header::from_bytes(&b"Set-Cookie"[..], &b"nb_sess=agent_ok; Path=/"[..]).unwrap();
                            let loc = Header::from_bytes(&b"Location"[..], &b"/dashboard"[..]).unwrap();
                            let _ = req.respond(
                                Response::from_string("")
                                    .with_status_code(StatusCode(302))
                                    .with_header(c)
                                    .with_header(loc),
                            );
                        } else {
                            let _ = req.respond(
                                Response::from_string("Invalid credentials").with_status_code(StatusCode(401)),
                            );
                        }
                    } else if method == "GET" && url_path == "/dashboard" {
                        if !has_session {
                            let _ = req.respond(
                                Response::from_string("Unauthorized").with_status_code(StatusCode(403)),
                            );
                            continue;
                        }
                        let mut rows = String::new();
                        for i in 1..=25 {
                            rows.push_str(&format!(
                                r#"<tr class="row"><td class="title"><a href="/item/{i}">Task #{i}</a></td><td class="status">ready</td></tr>"#
                            ));
                        }
                        let html = format!(
                            r#"<!doctype html><html><head><title>Dashboard</title></head>
                            <body>
                              <main>
                                <h1>Agent Dashboard</h1>
                                <div id="hydrated">loading...</div>
                                <button id="incBtn" onclick="const n = Number(document.getElementById('cnt').textContent) + 1; document.getElementById('cnt').textContent = String(n);">Increment</button>
                                <span id="cnt">0</span>
                                <form action="/search" method="GET">
                                  <input type="search" name="q" placeholder="Search items" />
                                  <button type="submit">Search</button>
                                </form>
                                <table>{rows}</table>
                                <svg width="500" height="500"><circle cx="50" cy="50" r="40"/></svg>
                              </main>
                              <script>
                                document.getElementById('hydrated').textContent = 'Hydrated by QuickJS';
                                localStorage.setItem('visited', 'yes');
                              </script>
                            </body></html>"#
                        );
                        let h = Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap();
                        let _ = req.respond(Response::from_string(html).with_header(h));
                    } else if method == "GET" && url_path.starts_with("/search") {
                        let html = format!(
                            r#"<!doctype html><html><head><title>Search Results</title></head>
                            <body><main><h1>Results for {url_path}</h1><p>Found 3 matching agent tasks.</p></main></body></html>"#
                        );
                        let h = Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap();
                        let _ = req.respond(Response::from_string(html).with_header(h));
                    } else {
                        let _ = req.respond(Response::from_string("Not found").with_status_code(StatusCode(404)));
                    }
                }
                Ok(None) => {}
                Err(_) => break,
            }
        }
    });

    (base_url, stop, handle)
}

fn record_step(steps: &mut Vec<BenchStep>, name: &str, started: Instant, details: String) {
    let mem = memory::read_process_memory();
    steps.push(BenchStep {
        step: name.to_string(),
        elapsed_ms: started.elapsed().as_millis(),
        working_set_mb: mem.working_set_mb,
        private_mb: mem.private_mb,
        details,
    });
}

/// Runs a full autonomous end-to-end agent simulation + 5-tab concurrency & OS RAM benchmark.
pub fn run_benchmark() -> Result<BenchReport, String> {
    let mut steps = Vec::new();
    let t0 = Instant::now();
    let mut engine = BrowserEngine::new(EngineConfig::default());
    record_step(&mut steps, "0. Cold Boot (idle)", t0, "Engine initialized".into());

    let (base_url, stop, server_handle) = spawn_mock_site();

    let result = (|| -> Result<(), String> {
        let t = Instant::now();
        let open_rep = engine.open_url(None, &format!("{base_url}/login"), None)?;
        assert_eq!(open_rep.snapshot.status, 200);
        assert!(open_rep.snapshot.text.contains("@e1"));
        record_step(
            &mut steps,
            "1. Open /login",
            t,
            format!("{} refs, {} bytes", open_rep.snapshot.interactive_count, open_rep.bytes_read),
        );

        let t = Instant::now();
        engine.fill(None, "@e1", "agent")?;
        engine.fill(None, "@e2", "secret")?;
        let post_rep = engine.click(None, "@e3")?;
        if !post_rep.snapshot.url.ends_with("/dashboard") {
            return Err(format!("Expected redirect to /dashboard, got {}", post_rep.snapshot.url));
        }
        let dash_md = engine.markdown(None, true, 5000)?;
        if !dash_md.contains("Hydrated by QuickJS") {
            return Err("Expected QuickJS inline <script> hydration on /dashboard".into());
        }
        record_step(
            &mut steps,
            "2. Login POST + 302 + Cookie + QuickJS Hydration",
            t,
            format!("{} refs, title={}", post_rep.snapshot.interactive_count, post_rep.snapshot.title),
        );

        let t = Instant::now();
        let click_rep = engine.click(None, "#incBtn")?;
        let ev = engine.eval_js(None, "document.getElementById('cnt').textContent")?;
        if ev.value.as_str() != Some("1") {
            return Err(format!("Expected #cnt == '1', got {:?}", ev.value));
        }
        let extracted = engine.extract(
            None,
            "tr.row",
            &[
                ("title".into(), ".title".into()),
                ("href".into(), ".title a@href".into()),
                ("status".into(), ".status".into()),
            ],
            50,
        )?;
        if extracted.len() != 25 {
            return Err(format!("Expected 25 extracted rows, got {}", extracted.len()));
        }
        record_step(
            &mut steps,
            "3. onclick + eval_js + extract(25 rows)",
            t,
            format!("rows={}, nav={}", extracted.len(), click_rep.navigated),
        );

        let t = Instant::now();
        let search_input = click_rep
            .snapshot
            .elements
            .iter()
            .find(|e| e.name.as_deref() == Some("q"))
            .map(|e| e.ref_id.clone())
            .ok_or_else(|| "Search input not found".to_string())?;
        engine.fill(None, &search_input, "rust-agent")?;
        let search_rep = engine.submit(None, Some("form"))?;
        if !search_rep.snapshot.url.contains("q=rust-agent") {
            return Err(format!("Expected search query URL, got {}", search_rep.snapshot.url));
        }
        record_step(
            &mut steps,
            "4. Search form GET submit",
            t,
            format!("url={}", search_rep.snapshot.url),
        );

        let t = Instant::now();
        for i in 2..=5 {
            let tid = engine.new_tab(true);
            engine.open_url(Some(&tid), &format!("{base_url}/dashboard"), None)?;
            if i == 5 {
                let _ = engine.eval_js(Some(&tid), "localStorage.getItem('visited')")?;
            }
        }
        let mem5 = engine.memory_report();
        record_step(
            &mut steps,
            "5. 5 Concurrent Tabs Open + JS",
            t,
            format!("tabs={}, dom_nodes={}", mem5.tabs_open, mem5.total_dom_nodes),
        );

        let t = Instant::now();
        let mem_compact = engine.compact(true);
        record_step(
            &mut steps,
            "6. Compact History + OS WorkingSet Trim",
            t,
            format!("tabs={}, history={}", mem_compact.tabs_open, mem_compact.total_history_entries),
        );

        Ok(())
    })();

    stop.store(true, Ordering::Relaxed);
    let _ = server_handle.join();

    result?;
    let final_mem = memory::read_process_memory();
    let peak_ws = steps
        .iter()
        .map(|s| s.working_set_mb)
        .fold(final_mem.peak_working_set_mb, f64::max);

    Ok(BenchReport {
        passed: true,
        steps,
        peak_working_set_mb: peak_ws,
        final_working_set_mb: final_mem.working_set_mb,
        final_private_mb: final_mem.private_mb,
    })
}

pub fn print_bench_report(rep: &BenchReport) {
    println!("nano-browse Benchmark & Self-Test (PASSED: {})", rep.passed);
    println!("{:-<92}", "");
    println!(
        "{:<44} | {:>7} | {:>9} | {:>9} | {}",
        "Step", "Time", "RSS (MB)", "Priv (MB)", "Details"
    );
    println!("{:-<92}", "");
    for s in &rep.steps {
        println!(
            "{:<44} | {:>5}ms | {:>9.2} | {:>9.2} | {}",
            s.step, s.elapsed_ms, s.working_set_mb, s.private_mb, s.details
        );
    }
    println!("{:-<92}", "");
    println!(
        "Peak RSS: {:.2} MB | Post-compact RSS: {:.2} MB | Private Bytes: {:.2} MB",
        rep.peak_working_set_mb, rep.final_working_set_mb, rep.final_private_mb
    );
}
