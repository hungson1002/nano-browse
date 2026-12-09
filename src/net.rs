use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, ResponseExt};
use url::Url;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetConfig {
    pub max_body_bytes: usize,
    pub block_media_and_trackers: bool,
    pub user_agent: String,
    pub timeout_secs: u64,
}

impl Default for NetConfig {
    fn default() -> Self {
        Self {
            max_body_bytes: 2 * 1024 * 1024, // 2 MiB hard response cap
            block_media_and_trackers: true,
            user_agent: "NanoBrowse/0.1 (AI-Agent; +https://localhost)".to_string(),
            timeout_secs: 20,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FetchResponse {
    pub url: String,
    pub status: u16,
    pub content_type: String,
    pub body: String,
    pub bytes_read: usize,
    pub elapsed_ms: u128,
    pub headers: HashMap<String, String>,
    pub truncated: bool,
}

const BLOCKED_EXTENSIONS: &[&str] = &[
    ".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".ico", ".bmp", ".tiff", ".mp4", ".webm",
    ".avi", ".mov", ".mkv", ".mp3", ".wav", ".ogg", ".flac", ".aac", ".woff", ".woff2", ".ttf",
    ".otf", ".eot", ".zip", ".tar", ".gz", ".7z", ".rar", ".exe", ".dmg", ".msi", ".iso", ".pdf",
    ".wasm",
];

const BLOCKED_TRACKER_HOSTS: &[&str] = &[
    "google-analytics.com",
    "googletagmanager.com",
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "connect.facebook.net",
    "facebook.net",
    "hotjar.com",
    "clarity.ms",
    "mixpanel.com",
    "segment.io",
    "segment.com",
    "amplitude.com",
    "sentry.io",
    "fullstory.com",
    "scorecardresearch.com",
    "quantserve.com",
    "criteo.com",
    "taboola.com",
    "outbrain.com",
];

/// Checks whether a URL should be blocked before opening any TCP/TLS socket.
pub fn should_block_url(url: &Url) -> Option<&'static str> {
    if let Some(host) = url.host_str() {
        let host_lower = host.to_ascii_lowercase();
        for blocked in BLOCKED_TRACKER_HOSTS {
            if host_lower == *blocked || host_lower.ends_with(&format!(".{blocked}")) {
                return Some("blocked tracker/analytics host");
            }
        }
    }

    let path_lower = url.path().to_ascii_lowercase();
    for ext in BLOCKED_EXTENSIONS {
        if path_lower.ends_with(ext) {
            return Some("blocked binary/media extension");
        }
    }
    None
}

/// Returns true only for text/HTML/JSON/XML/JS MIME types; rejects heavy binary blobs before reading body bytes.
pub fn is_allowed_text_content_type(ct: &str) -> bool {
    let mime = ct
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if mime.is_empty() {
        return true;
    }
    mime.starts_with("text/")
        || mime == "application/xhtml+xml"
        || mime == "application/json"
        || mime.ends_with("+json")
        || mime == "application/xml"
        || mime.ends_with("+xml")
        || mime == "application/javascript"
        || mime == "application/x-javascript"
        || mime == "application/ecmascript"
}

pub struct NetClient {
    agent: Agent,
    pub config: NetConfig,
    pub blocked_requests: u64,
    pub total_requests: u64,
    pub total_bytes_downloaded: u64,
}

impl NetClient {
    pub fn placeholder() -> Self {
        Self {
            agent: Agent::new_with_defaults(),
            config: NetConfig::default(),
            blocked_requests: 0,
            total_requests: 0,
            total_bytes_downloaded: 0,
        }
    }

    pub fn new(config: NetConfig) -> Self {
        let agent = Self::build_agent(&config);
        Self {
            agent,
            config,
            blocked_requests: 0,
            total_requests: 0,
            total_bytes_downloaded: 0,
        }
    }

    fn build_agent(config: &NetConfig) -> Agent {
        Agent::config_builder()
            .tls_config(
                TlsConfig::builder()
                    .provider(TlsProvider::NativeTls)
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            )
            .http_status_as_error(false)
            .max_redirects(8)
            .save_redirect_history(true)
            .input_buffer_size(32 * 1024)
            .output_buffer_size(16 * 1024)
            .max_idle_connections(4)
            .max_idle_connections_per_host(2)
            .timeout_global(Some(Duration::from_secs(config.timeout_secs)))
            .timeout_connect(Some(Duration::from_secs(8.min(config.timeout_secs))))
            .user_agent(config.user_agent.clone())
            .build()
            .new_agent()
    }

    pub fn validate_and_parse_url(&self, raw: &str) -> Result<Url, String> {
        let url = Url::parse(raw).map_err(|e| format!("Invalid URL '{raw}': {e}"))?;
        match url.scheme() {
            "http" | "https" => Ok(url),
            other => Err(format!("Unsupported URL scheme '{other}' (only http/https supported)")),
        }
    }

    fn check_url_policy(&mut self, url: &Url) -> Result<(), String> {
        if self.config.block_media_and_trackers {
            if let Some(reason) = should_block_url(url) {
                self.blocked_requests += 1;
                return Err(format!("Blocked request to {url}: {reason}"));
            }
        }
        Ok(())
    }

    fn read_response(
        &mut self,
        mut resp: ureq::http::Response<ureq::Body>,
        limit_bytes: usize,
        started: Instant,
    ) -> Result<FetchResponse, String> {
        let status = resp.status().as_u16();
        let final_url = resp.get_uri().to_string();
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();

        if !is_allowed_text_content_type(&content_type) {
            return Err(format!(
                "Aborted non-text response ({content_type}) from {final_url} before reading body"
            ));
        }

        let mut headers = HashMap::new();
        for (k, v) in resp.headers().iter() {
            if let Ok(val) = v.to_str() {
                headers.insert(k.as_str().to_ascii_lowercase(), val.to_string());
            }
        }

        // Read up to limit_bytes + 1 using Read trait so oversized responses can be flagged cleanly without OOM.
        let body_result = resp
            .body_mut()
            .with_config()
            .limit(limit_bytes as u64)
            .read_to_string();

        let (body, truncated) = match body_result {
            Ok(text) => (text, false),
            Err(ureq::Error::BodyExceedsLimit(_)) => {
                // Re-try? Body was already partially consumed when limit exceeded; return explicit error or empty notice.
                return Err(format!(
                    "Response from {final_url} exceeded max_body_bytes cap ({limit_bytes} bytes)"
                ));
            }
            Err(e) => return Err(format!("Failed reading response body from {final_url}: {e}")),
        };

        let bytes_read = body.len();
        self.total_requests += 1;
        self.total_bytes_downloaded += bytes_read as u64;

        Ok(FetchResponse {
            url: final_url,
            status,
            content_type,
            body,
            bytes_read,
            elapsed_ms: started.elapsed().as_millis(),
            headers,
            truncated,
        })
    }

    pub fn get(&mut self, raw_url: &str) -> Result<FetchResponse, String> {
        self.get_with_limit(raw_url, self.config.max_body_bytes)
    }

    pub fn get_with_limit(&mut self, raw_url: &str, limit_bytes: usize) -> Result<FetchResponse, String> {
        let url = self.validate_and_parse_url(raw_url)?;
        self.check_url_policy(&url)?;
        let started = Instant::now();

        let resp = self
            .agent
            .get(url.as_str())
            .header(
                "Accept",
                "text/html,application/xhtml+xml,application/json,text/plain;q=0.9,*/*;q=0.8",
            )
            .call()
            .map_err(|e| format!("GET {url} failed: {e}"))?;

        self.read_response(resp, limit_bytes, started)
    }

    pub fn post_form(
        &mut self,
        raw_url: &str,
        fields: &[(String, String)],
    ) -> Result<FetchResponse, String> {
        let url = self.validate_and_parse_url(raw_url)?;
        self.check_url_policy(&url)?;
        let started = Instant::now();

        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in fields {
            ser.append_pair(k, v);
        }
        let encoded = ser.finish();

        let resp = self
            .agent
            .post(url.as_str())
            .header("Content-Type", "application/x-www-form-urlencoded")
            .header(
                "Accept",
                "text/html,application/xhtml+xml,application/json,text/plain;q=0.9,*/*;q=0.8",
            )
            .send(encoded.as_bytes())
            .map_err(|e| format!("POST {url} failed: {e}"))?;

        let limit = self.config.max_body_bytes;
        self.read_response(resp, limit, started)
    }

    pub fn request_raw(
        &mut self,
        method: &str,
        raw_url: &str,
        headers: &[(String, String)],
        body: Option<&str>,
        limit_bytes: usize,
    ) -> Result<FetchResponse, String> {
        let url = self.validate_and_parse_url(raw_url)?;
        self.check_url_policy(&url)?;
        let started = Instant::now();

        let method_upper = method.trim().to_ascii_uppercase();
        let resp = match method_upper.as_str() {
            "GET" | "HEAD" | "DELETE" | "OPTIONS" => {
                let mut req = match method_upper.as_str() {
                    "HEAD" => self.agent.head(url.as_str()),
                    "DELETE" => self.agent.delete(url.as_str()),
                    "OPTIONS" => self.agent.options(url.as_str()),
                    _ => self.agent.get(url.as_str()),
                };
                for (k, v) in headers {
                    req = req.header(k.as_str(), v.as_str());
                }
                req.call()
                    .map_err(|e| format!("{method_upper} {url} failed: {e}"))?
            }
            "POST" | "PUT" | "PATCH" => {
                let mut req = match method_upper.as_str() {
                    "PUT" => self.agent.put(url.as_str()),
                    "PATCH" => self.agent.patch(url.as_str()),
                    _ => self.agent.post(url.as_str()),
                };
                for (k, v) in headers {
                    req = req.header(k.as_str(), v.as_str());
                }
                req.send(body.unwrap_or("").as_bytes())
                    .map_err(|e| format!("{method_upper} {url} failed: {e}"))?
            }
            other => return Err(format!("Unsupported HTTP method: {other}")),
        };

        self.read_response(resp, limit_bytes, started)
    }

    pub fn cookies_summary(&self) -> Vec<(String, String)> {
        let jar = self.agent.cookie_jar_lock();
        jar.iter()
            .map(|c| (c.name().to_string(), c.value().to_string()))
            .collect()
    }

    pub fn clear_cookies(&self) {
        let mut jar = self.agent.cookie_jar_lock();
        jar.clear();
    }
}
