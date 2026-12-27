//! Pure-Rust local loopback browser sign-in flow for SoundCloud Native.
//!
//! Supports two 100% legitimate authentication flows without touching browser profile files
//! or bypassing any security controls:
//! 1. **Official SoundCloud OAuth 2.1 PKCE** (`https://secure.soundcloud.com/authorize` ->
//!    local `http://127.0.0.1:<port>/callback` -> `https://secure.soundcloud.com/oauth/token`)
//!    when official developer app credentials (`oauth_client_id` + `oauth_client_secret`) are
//!    configured.
//! 2. **Guided 1-Click Browser Sign-In** (`http://127.0.0.1:<port>/login`): opens a crisp
//!    local dark-glass page that launches official `https://soundcloud.com/signin`, lets the user
//!    authorize and return straight to SoundCloud Native with one click, validates CSRF `state`,
//!    delivers the cleaned `oauth_token` via channel, and brings the app window to the foreground.

#![allow(dead_code)]

use crate::api::SoundCloudClient;
use crate::config::Language;
use anyhow::{Context, Result};
use base64::Engine as _;
use crossbeam_channel::{Receiver, Sender, unbounded};
use rand::Rng as _;
use rust_glass::Waker;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::runtime::Handle;

const SESSION_TIMEOUT: Duration = Duration::from_secs(600);
const MAX_HTTP_REQUEST_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthMode {
    /// Official SoundCloud OAuth 2.1 PKCE flow (`secure.soundcloud.com/authorize`).
    OfficialOAuthPkce {
        oauth_client_id: String,
        oauth_client_secret: String,
        /// Optional fixed port matching the registered redirect URI (0 = ephemeral free port).
        callback_port: u16,
    },
    /// Human-friendly guided local browser sign-in page (`http://127.0.0.1:<port>/login`).
    GuidedBrowser,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserAuthEvent {
    /// Loopback server is listening and ready; browser opened (or can be reopened) at `launch_url`.
    Started {
        launch_url: String,
        callback_url: String,
        is_official_oauth: bool,
    },
    /// OAuth 2.1 authorization code received from SoundCloud; exchanging for access token.
    ExchangingCode,
    /// Sign-in succeeded and produced a clean `oauth_token` ready for `SoundCloudClient::set_oauth_token`.
    Succeeded {
        oauth_token: String,
        refresh_token: Option<String>,
    },
    /// User cancelled browser sign-in.
    Cancelled,
    /// Sign-in failed or timed out.
    Failed(String),
}

/// Active local loopback browser sign-in session.
///
/// Dropping `BrowserAuthSession` cleanly cancels and shuts down its loopback HTTP listener.
pub struct BrowserAuthSession {
    launch_url: String,
    callback_url: String,
    port: u16,
    state: String,
    is_official_oauth: bool,
    rx: Receiver<BrowserAuthEvent>,
    cancel_flag: Arc<AtomicBool>,
}

impl BrowserAuthSession {
    /// Starts a 1-click browser sign-in session and opens the user's default browser.
    ///
    /// Automatically uses official SoundCloud OAuth 2.1 PKCE if both `oauth_client_id` and
    /// `oauth_client_secret` are non-empty; otherwise launches the guided local loopback sign-in
    /// flow (`http://127.0.0.1:<port>/login`).
    pub fn start_browser_login(
        client: SoundCloudClient,
        rt: Handle,
        lang: Language,
        oauth_client_id: &str,
        oauth_client_secret: &str,
        waker: Option<Waker>,
    ) -> Result<Self> {
        let mode = if !oauth_client_id.trim().is_empty() && !oauth_client_secret.trim().is_empty() {
            AuthMode::OfficialOAuthPkce {
                oauth_client_id: oauth_client_id.trim().to_string(),
                oauth_client_secret: oauth_client_secret.trim().to_string(),
                callback_port: 0,
            }
        } else {
            AuthMode::GuidedBrowser
        };
        Self::start_with_mode(client, rt, lang, mode, waker, true)
    }

    /// Starts a browser sign-in session with an explicit `AuthMode` and optional browser auto-open
    /// (`open_browser = false` is useful for automated tests or custom launchers).
    pub fn start_with_mode(
        client: SoundCloudClient,
        rt: Handle,
        lang: Language,
        mode: AuthMode,
        waker: Option<Waker>,
        open_browser: bool,
    ) -> Result<Self> {
        let bind_port = match &mode {
            AuthMode::OfficialOAuthPkce { callback_port, .. } => *callback_port,
            AuthMode::GuidedBrowser => 0,
        };

        let listener = TcpListener::bind(("127.0.0.1", bind_port))
            .with_context(|| format!("Failed to bind local auth loopback port {}", bind_port))?;
        let port = listener.local_addr()?.port();
        listener
            .set_nonblocking(true)
            .context("Failed to configure non-blocking auth listener")?;

        let state = generate_random_state();
        let (tx, rx) = unbounded();
        let cancel_flag = Arc::new(AtomicBool::new(false));

        let (launch_url, callback_url, is_official_oauth, pkce_ctx) = match mode {
            AuthMode::OfficialOAuthPkce {
                oauth_client_id,
                oauth_client_secret,
                ..
            } => {
                let (verifier, challenge) = SoundCloudClient::generate_pkce_pair();
                let cb = format!("http://127.0.0.1:{}/callback", port);
                let auth_url = SoundCloudClient::build_official_oauth_url(
                    &oauth_client_id,
                    &cb,
                    &challenge,
                    &state,
                )?;
                (
                    auth_url,
                    cb,
                    true,
                    Some(PkceContext {
                        client_id: oauth_client_id,
                        client_secret: oauth_client_secret,
                        code_verifier: verifier,
                    }),
                )
            }
            AuthMode::GuidedBrowser => {
                let login = format!("http://127.0.0.1:{}/login?state={}", port, state);
                let cb = format!("http://127.0.0.1:{}/complete", port);
                (login, cb, false, None)
            }
        };

        let _ = tx.send(BrowserAuthEvent::Started {
            launch_url: launch_url.clone(),
            callback_url: callback_url.clone(),
            is_official_oauth,
        });
        wake(&waker);

        if open_browser {
            let _ = open::that(&launch_url);
        }

        let thread_state = state.clone();
        let thread_cb = callback_url.clone();
        let thread_cancel = cancel_flag.clone();
        std::thread::Builder::new()
            .name("sc-browser-auth".to_string())
            .spawn(move || {
                run_loopback_server(
                    listener,
                    thread_state,
                    thread_cb,
                    lang,
                    pkce_ctx,
                    client,
                    rt,
                    tx,
                    waker,
                    thread_cancel,
                );
            })
            .context("Failed to spawn browser auth loopback thread")?;

        Ok(Self {
            launch_url,
            callback_url,
            port,
            state,
            is_official_oauth,
            rx,
            cancel_flag,
        })
    }

    pub fn launch_url(&self) -> &str {
        &self.launch_url
    }

    pub fn callback_url(&self) -> &str {
        &self.callback_url
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn state(&self) -> &str {
        &self.state
    }

    pub fn is_official_oauth(&self) -> bool {
        self.is_official_oauth
    }

    /// Re-opens the sign-in page in the default system browser.
    pub fn open_in_browser(&self) -> Result<()> {
        open::that(&self.launch_url).context("Failed to open system browser for sign-in")
    }

    /// Non-blocking poll for the UI frame loop.
    pub fn try_recv(&self) -> Option<BrowserAuthEvent> {
        self.rx.try_recv().ok()
    }

    pub fn receiver(&self) -> &Receiver<BrowserAuthEvent> {
        &self.rx
    }

    /// Cancels the active sign-in session and terminates its loopback listener cleanly.
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
        // Wake any pending listener poll immediately
        let _ = TcpStream::connect_timeout(
            &format!("127.0.0.1:{}", self.port).parse().unwrap(),
            Duration::from_millis(80),
        );
    }
}

impl Drop for BrowserAuthSession {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Cleans pasted/submitted SoundCloud OAuth tokens (strips `OAuth `, `Bearer `, `oauth_token=`,
/// surrounding quotes, trailing semicolons, and whitespace).
pub fn clean_oauth_token(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("oauth_token=") {
        s = rest.trim();
    }
    if let Some(rest) = s.strip_prefix("OAuth ").or_else(|| s.strip_prefix("oauth ")) {
        s = rest.trim();
    } else if let Some(rest) = s
        .strip_prefix("Bearer ")
        .or_else(|| s.strip_prefix("bearer "))
    {
        s = rest.trim();
    }
    s = s.trim_matches(|c| c == '"' || c == '\'' || c == ';').trim();
    // If the user pasted a whole cookie line like `oauth_token=2-298...; sc_anonymous_id=...`,
    // keep only the token before the first semicolon or whitespace.
    if let Some((first, _)) = s.split_once(';') {
        s = first.trim();
    }
    s.chars().filter(|c| !c.is_control() && !c.is_whitespace()).collect()
}

/// Brings this desktop application's main window to the foreground after browser sign-in completes.
#[cfg(windows)]
pub fn bring_app_window_to_foreground() {
    type Hwnd = *mut std::ffi::c_void;
    type Bool = i32;
    type Dword = u32;
    type Lparam = isize;

    const SW_RESTORE: i32 = 9;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcessId() -> Dword;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumWindows(
            cb: unsafe extern "system" fn(Hwnd, Lparam) -> Bool,
            lparam: Lparam,
        ) -> Bool;
        fn GetWindowThreadProcessId(hwnd: Hwnd, lpdw_process_id: *mut Dword) -> Dword;
        fn IsWindowVisible(hwnd: Hwnd) -> Bool;
        fn IsIconic(hwnd: Hwnd) -> Bool;
        fn ShowWindow(hwnd: Hwnd, n_cmd_show: i32) -> Bool;
        fn SetForegroundWindow(hwnd: Hwnd) -> Bool;
        fn BringWindowToTop(hwnd: Hwnd) -> Bool;
    }

    struct SearchState {
        pid: Dword,
        found: Hwnd,
    }

    unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: Lparam) -> Bool {
        let st = unsafe { &mut *(lparam as *mut SearchState) };
        let mut win_pid: Dword = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut win_pid);
            if win_pid == st.pid && IsWindowVisible(hwnd) != 0 {
                st.found = hwnd;
                return 0; // stop enumeration
            }
        }
        1
    }

    unsafe {
        let mut st = SearchState {
            pid: GetCurrentProcessId(),
            found: std::ptr::null_mut(),
        };
        EnumWindows(enum_proc, (&mut st as *mut SearchState) as Lparam);
        if !st.found.is_null() {
            if IsIconic(st.found) != 0 {
                ShowWindow(st.found, SW_RESTORE);
            }
            BringWindowToTop(st.found);
            SetForegroundWindow(st.found);
        }
    }
}

#[cfg(not(windows))]
pub fn bring_app_window_to_foreground() {}

// =============================================================================
// Internal Loopback HTTP Server Implementation
// =============================================================================

struct PkceContext {
    client_id: String,
    client_secret: String,
    code_verifier: String,
}

#[allow(clippy::too_many_arguments)]
fn run_loopback_server(
    listener: TcpListener,
    expected_state: String,
    callback_url: String,
    lang: Language,
    pkce: Option<PkceContext>,
    client: SoundCloudClient,
    rt: Handle,
    tx: Sender<BrowserAuthEvent>,
    waker: Option<Waker>,
    cancel_flag: Arc<AtomicBool>,
) {
    let deadline = Instant::now() + SESSION_TIMEOUT;

    while !cancel_flag.load(Ordering::SeqCst) {
        if Instant::now() >= deadline {
            let _ = tx.send(BrowserAuthEvent::Failed(
                if lang == Language::Ru {
                    "Время ожидания входа через браузер истекло (10 мин)".to_string()
                } else {
                    "Browser sign-in timed out after 10 minutes".to_string()
                },
            ));
            wake(&waker);
            return;
        }

        match listener.accept() {
            Ok((mut stream, _)) => {
                if cancel_flag.load(Ordering::SeqCst) {
                    return;
                }
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

                let Some(req) = read_http_request(&mut stream) else {
                    continue;
                };

                let finished = handle_http_request(
                    &mut stream,
                    &req,
                    &expected_state,
                    &callback_url,
                    lang,
                    pkce.as_ref(),
                    &client,
                    &rt,
                    &tx,
                    &waker,
                );
                if finished {
                    return;
                }
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(45));
            }
            Err(e) => {
                let _ = tx.send(BrowserAuthEvent::Failed(format!(
                    "Local auth server error: {}",
                    e
                )));
                wake(&waker);
                return;
            }
        }
    }
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    body: String,
}

fn read_http_request(stream: &mut TcpStream) -> Option<ParsedHttpRequest> {
    let mut buf = Vec::with_capacity(2048);
    let mut chunk = [0u8; 1024];
    let mut header_end: Option<usize> = None;
    let mut content_length: usize = 0;

    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if header_end.is_none() {
                    if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
                        let end = pos + 4;
                        header_end = Some(end);
                        let headers_str = String::from_utf8_lossy(&buf[..pos]);
                        for line in headers_str.lines().skip(1) {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.trim().eq_ignore_ascii_case("content-length") {
                                    content_length = v.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                    }
                }
                if let Some(end) = header_end {
                    if buf.len() >= end + content_length {
                        break;
                    }
                }
                if buf.len() >= MAX_HTTP_REQUEST_BYTES {
                    break;
                }
            }
            Err(ref e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                break;
            }
            Err(_) => return None,
        }
    }

    let head_end = header_end?;
    let head = String::from_utf8_lossy(&buf[..head_end - 4]);
    let request_line = head.lines().next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_uppercase();
    let target = parts.next()?;

    let (path, query_str) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), q),
        None => (target.to_string(), ""),
    };
    let query = parse_form_urlencoded(query_str);
    let body_bytes = &buf[head_end..buf.len().min(head_end + content_length)];
    let body = String::from_utf8_lossy(body_bytes).to_string();

    Some(ParsedHttpRequest {
        method,
        path,
        query,
        body,
    })
}

#[allow(clippy::too_many_arguments)]
fn handle_http_request(
    stream: &mut TcpStream,
    req: &ParsedHttpRequest,
    expected_state: &str,
    callback_url: &str,
    lang: Language,
    pkce: Option<&PkceContext>,
    client: &SoundCloudClient,
    rt: &Handle,
    tx: &Sender<BrowserAuthEvent>,
    waker: &Option<Waker>,
) -> bool {
    match (req.method.as_str(), req.path.as_str()) {
        // Guided browser sign-in landing page
        ("GET", "/login") | ("GET", "/") => {
            let html = render_guided_login_html(lang, expected_state);
            write_http_html(stream, "200 OK", &html);
            false
        }

        // Official SoundCloud OAuth 2.1 PKCE callback
        ("GET", "/callback") => {
            let got_state = req.query.get("state").map(|s| s.as_str()).unwrap_or("");
            if got_state != expected_state {
                let html = render_result_html(
                    lang,
                    false,
                    if lang == Language::Ru {
                        "Неверный параметр безопасности (state). Повторите вход из приложения."
                    } else {
                        "Security state mismatch. Please restart sign-in from SoundCloud Native."
                    },
                );
                write_http_html(stream, "400 Bad Request", &html);
                let _ = tx.send(BrowserAuthEvent::Failed(
                    "OAuth state mismatch on callback".to_string(),
                ));
                wake(waker);
                return true;
            }

            if let Some(err) = req.query.get("error") {
                let desc = req
                    .query
                    .get("error_description")
                    .cloned()
                    .unwrap_or_else(|| err.clone());
                let html = render_result_html(lang, false, &desc);
                write_http_html(stream, "400 Bad Request", &html);
                let _ = tx.send(BrowserAuthEvent::Failed(desc));
                wake(waker);
                return true;
            }

            let Some(code) = req.query.get("code").filter(|c| !c.trim().is_empty()) else {
                let html = render_result_html(
                    lang,
                    false,
                    if lang == Language::Ru {
                        "SoundCloud не вернул код авторизации."
                    } else {
                        "Missing authorization code in callback."
                    },
                );
                write_http_html(stream, "400 Bad Request", &html);
                let _ = tx.send(BrowserAuthEvent::Failed(
                    "Missing authorization code".to_string(),
                ));
                wake(waker);
                return true;
            };

            let Some(pkce_ctx) = pkce else {
                write_http_html(
                    stream,
                    "400 Bad Request",
                    &render_result_html(lang, false, "PKCE context not active"),
                );
                return true;
            };

            let _ = tx.send(BrowserAuthEvent::ExchangingCode);
            wake(waker);

            let exchange_res = rt.block_on(client.exchange_official_oauth_code_full(
                &pkce_ctx.client_id,
                &pkce_ctx.client_secret,
                callback_url,
                &pkce_ctx.code_verifier,
                code,
            ));

            match exchange_res {
                Ok(tok) => {
                    let clean = clean_oauth_token(&tok.access_token);
                    let html = render_result_html(
                        lang,
                        true,
                        if lang == Language::Ru {
                            "Вход выполнен! Возвращаемся в SoundCloud Native..."
                        } else {
                            "Signed in! Returning to SoundCloud Native..."
                        },
                    );
                    write_http_html(stream, "200 OK", &html);
                    let _ = tx.send(BrowserAuthEvent::Succeeded {
                        oauth_token: clean,
                        refresh_token: tok.refresh_token,
                    });
                    wake(waker);
                    bring_app_window_to_foreground();
                    true
                }
                Err(e) => {
                    let msg = e.to_string();
                    let html = render_result_html(lang, false, &msg);
                    write_http_html(stream, "502 Bad Gateway", &html);
                    let _ = tx.send(BrowserAuthEvent::Failed(msg));
                    wake(waker);
                    true
                }
            }
        }

        // Guided browser completion (POST form/JSON or GET query)
        ("POST", "/complete") | ("GET", "/complete") => {
            let params = if req.method == "POST" {
                parse_body_params(&req.body)
            } else {
                req.query.clone()
            };

            let got_state = params
                .get("state")
                .or_else(|| req.query.get("state"))
                .map(|s| s.as_str())
                .unwrap_or("");
            if got_state != expected_state {
                let html = render_result_html(
                    lang,
                    false,
                    if lang == Language::Ru {
                        "Недействительная сессия входа. Нажмите «Войти через браузер» ещё раз."
                    } else {
                        "Invalid sign-in session state. Please click Sign in via Browser again."
                    },
                );
                write_http_html(stream, "403 Forbidden", &html);
                return false;
            }

            let raw_tok = params
                .get("oauth_token")
                .or_else(|| params.get("token"))
                .map(|s| s.as_str())
                .unwrap_or("");
            let cleaned = clean_oauth_token(raw_tok);
            if cleaned.len() < 8 {
                let html = render_guided_login_html_with_error(
                    lang,
                    expected_state,
                    if lang == Language::Ru {
                        "Токен выглядит пустым или слишком коротким. Скопируйте значение cookie oauth_token со страницы soundcloud.com."
                    } else {
                        "Token looks empty or too short. Copy the oauth_token cookie value from soundcloud.com."
                    },
                );
                write_http_html(stream, "400 Bad Request", &html);
                return false;
            }

            let html = render_result_html(
                lang,
                true,
                if lang == Language::Ru {
                    "Готово! Возвращаемся в SoundCloud Native. Эту вкладку можно закрыть."
                } else {
                    "Authorized! Returning to SoundCloud Native. You can close this tab."
                },
            );
            write_http_html(stream, "200 OK", &html);
            let _ = tx.send(BrowserAuthEvent::Succeeded {
                oauth_token: cleaned,
                refresh_token: None,
            });
            wake(waker);
            bring_app_window_to_foreground();
            true
        }

        // User clicked Cancel in browser
        ("POST", "/cancel") | ("GET", "/cancel") => {
            let html = render_result_html(
                lang,
                false,
                if lang == Language::Ru {
                    "Вход отменён. Вы можете закрыть эту вкладку."
                } else {
                    "Sign-in cancelled. You can close this tab."
                },
            );
            write_http_html(stream, "200 OK", &html);
            let _ = tx.send(BrowserAuthEvent::Cancelled);
            wake(waker);
            true
        }

        // Ignore browser favicon/health requests without terminating session
        ("GET", "/favicon.ico") => {
            let _ = stream.write_all(
                b"HTTP/1.1 204 No Content\r\nConnection: close\r\nContent-Length: 0\r\n\r\n",
            );
            false
        }

        _ => {
            let _ = stream.write_all(
                b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 9\r\n\r\nNot Found",
            );
            false
        }
    }
}

fn write_http_html(stream: &mut TcpStream, status: &str, html: &str) {
    let bytes = html.as_bytes();
    let header = format!(
        "HTTP/1.1 {}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        status,
        bytes.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(bytes);
    let _ = stream.flush();
}

fn parse_body_params(body: &str) -> HashMap<String, String> {
    let trimmed = body.trim();
    if trimmed.starts_with('{') {
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(trimmed) {
            return map
                .into_iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
                .collect();
        }
    }
    parse_form_urlencoded(trimmed)
}

fn parse_form_urlencoded(input: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for (k, v) in url::form_urlencoded::parse(input.as_bytes()) {
        map.insert(k.into_owned(), v.into_owned());
    }
    map
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn generate_random_state() -> String {
    let mut bytes = [0u8; 20];
    rand::rng().fill(&mut bytes);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn wake(waker: &Option<Waker>) {
    if let Some(w) = waker {
        w.wake();
    }
}

fn html_escape(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn render_guided_login_html(lang: Language, state: &str) -> String {
    render_guided_login_html_with_error(lang, state, "")
}

fn render_guided_login_html_with_error(lang: Language, state: &str, error_msg: &str) -> String {
    let is_ru = lang == Language::Ru;
    let title = if is_ru {
        "Вход в SoundCloud Native"
    } else {
        "Sign in to SoundCloud Native"
    };
    let subtitle = if is_ru {
        "Войдите на официальном soundcloud.com и вернитесь в приложение одним нажатием."
    } else {
        "Sign in on official soundcloud.com and return straight to SoundCloud Native."
    };
    let step1_title = if is_ru {
        "1. Войдите в аккаунт на официальном soundcloud.com"
    } else {
        "1. Sign in on official soundcloud.com"
    };
    let open_sc_btn = if is_ru {
        "Открыть soundcloud.com"
    } else {
        "Open soundcloud.com Sign-In"
    };
    let step2_title = if is_ru {
        "2. Вставьте oauth_token и завершите вход"
    } else {
        "2. Paste your oauth_token to finish"
    };
    let step2_hint = if is_ru {
        "На вкладке soundcloud.com нажмите F12 → Application (Приложение) → Cookies → https://soundcloud.com → скопируйте значение oauth_token."
    } else {
        "On the soundcloud.com tab, press F12 → Application → Cookies → https://soundcloud.com → copy the oauth_token value."
    };
    let submit_btn = if is_ru {
        "Авторизовать и вернуться в SoundCloud Native"
    } else {
        "Authorize & Return to SoundCloud Native"
    };
    let cancel_btn = if is_ru { "Отмена" } else { "Cancel" };
    let error_html = if error_msg.is_empty() {
        String::new()
    } else {
        format!(
            "<div class=\"err\">{}</div>",
            html_escape(error_msg)
        )
    };

    format!(
        r#"<!doctype html>
<html lang="{lang_code}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{title}</title>
<style>
  :root {{ color-scheme: dark; }}
  * {{ box-sizing: border-box; }}
  body {{
    margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    background: radial-gradient(circle at 20% 10%, #2a1409 0%, #0b0b0d 55%, #050507 100%);
    color: #f5f5f7; padding: 24px;
  }}
  .card {{
    width: 100%; max-width: 520px; border-radius: 22px; padding: 30px 28px;
    background: rgba(24, 24, 28, 0.78); backdrop-filter: blur(24px);
    border: 1px solid rgba(255, 255, 255, 0.10);
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.55);
  }}
  .brand {{ display: flex; align-items: center; gap: 10px; margin-bottom: 10px; }}
  .dot {{ width: 14px; height: 14px; border-radius: 50%; background: #ff5500; box-shadow: 0 0 18px #ff5500; }}
  h1 {{ margin: 0; font-size: 22px; font-weight: 700; letter-spacing: -0.02em; }}
  .sub {{ margin: 0 0 22px; color: #a1a1aa; font-size: 14px; line-height: 1.5; }}
  .step {{
    padding: 16px; border-radius: 14px; background: rgba(255, 255, 255, 0.04);
    border: 1px solid rgba(255, 255, 255, 0.07); margin-bottom: 14px;
  }}
  .step-title {{ font-weight: 600; font-size: 14px; margin: 0 0 10px; }}
  .hint {{ color: #a1a1aa; font-size: 12.5px; line-height: 1.5; margin: 0 0 12px; }}
  .btn {{
    display: inline-flex; align-items: center; justify-content: center; gap: 8px;
    width: 100%; padding: 12px 18px; border-radius: 999px; border: 0; cursor: pointer;
    font-size: 14px; font-weight: 600; text-decoration: none; transition: transform .12s, background .15s;
  }}
  .btn-primary {{ background: #ff5500; color: #fff; }}
  .btn-primary:hover {{ background: #ff6a1f; }}
  .btn-primary:active {{ transform: scale(0.99); }}
  .btn-ghost {{
    background: transparent; color: #a1a1aa; margin-top: 8px; padding: 9px 14px; font-size: 13px;
  }}
  .btn-ghost:hover {{ color: #f5f5f7; }}
  input[type=password], input[type=text] {{
    width: 100%; padding: 11px 14px; border-radius: 12px; margin-bottom: 12px;
    border: 1px solid rgba(255, 255, 255, 0.14); background: rgba(0, 0, 0, 0.35);
    color: #fff; font-size: 14px; outline: none;
  }}
  input:focus {{ border-color: #ff5500; }}
  .err {{
    margin-bottom: 14px; padding: 11px 14px; border-radius: 12px;
    background: rgba(239, 68, 68, 0.14); border: 1px solid rgba(239, 68, 68, 0.35);
    color: #fca5a5; font-size: 13px;
  }}
</style>
</head>
<body>
  <div class="card">
    <div class="brand"><div class="dot"></div><h1>{title}</h1></div>
    <p class="sub">{subtitle}</p>
    {error_html}
    <div class="step">
      <div class="step-title">{step1_title}</div>
      <a class="btn btn-primary" href="https://soundcloud.com/signin" target="_blank" rel="noopener noreferrer">{open_sc_btn}</a>
    </div>
    <div class="step">
      <div class="step-title">{step2_title}</div>
      <p class="hint">{step2_hint}</p>
      <form method="POST" action="/complete">
        <input type="hidden" name="state" value="{state_esc}">
        <input type="password" name="oauth_token" placeholder="oauth_token (e.g. 2-298423-...)" autocomplete="off" required autofocus>
        <button class="btn btn-primary" type="submit">{submit_btn}</button>
      </form>
    </div>
    <form method="POST" action="/cancel">
      <button class="btn btn-ghost" type="submit">{cancel_btn}</button>
    </form>
  </div>
</body>
</html>"#,
        lang_code = if is_ru { "ru" } else { "en" },
        title = html_escape(title),
        subtitle = html_escape(subtitle),
        error_html = error_html,
        step1_title = html_escape(step1_title),
        open_sc_btn = html_escape(open_sc_btn),
        step2_title = html_escape(step2_title),
        step2_hint = html_escape(step2_hint),
        state_esc = html_escape(state),
        submit_btn = html_escape(submit_btn),
        cancel_btn = html_escape(cancel_btn),
    )
}

fn render_result_html(lang: Language, success: bool, message: &str) -> String {
    let is_ru = lang == Language::Ru;
    let heading = if success {
        if is_ru { "Авторизация завершена" } else { "Authorized" }
    } else if is_ru {
        "Вход не завершён"
    } else {
        "Sign-in not completed"
    };
    let accent = if success { "#22c55e" } else { "#ef4444" };
    format!(
        r#"<!doctype html>
<html lang="{lang_code}">
<head>
<meta charset="utf-8">
<title>{heading} — SoundCloud Native</title>
<style>
  body {{
    margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center;
    font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
    background: #0a0a0c; color: #f5f5f7; padding: 24px;
  }}
  .box {{
    max-width: 440px; text-align: center; padding: 32px 28px; border-radius: 22px;
    background: rgba(24, 24, 28, 0.85); border: 1px solid rgba(255, 255, 255, 0.10);
  }}
  .badge {{
    width: 48px; height: 48px; margin: 0 auto 14px; border-radius: 50%;
    background: {accent}; display: flex; align-items: center; justify-content: center;
    font-size: 22px; font-weight: 700; color: #fff;
  }}
  h1 {{ margin: 0 0 8px; font-size: 20px; }}
  p {{ margin: 0; color: #a1a1aa; font-size: 14px; line-height: 1.5; }}
</style>
</head>
<body>
  <div class="box">
    <div class="badge">{icon}</div>
    <h1>{heading}</h1>
    <p>{msg}</p>
  </div>
</body>
</html>"#,
        lang_code = if is_ru { "ru" } else { "en" },
        heading = html_escape(heading),
        accent = accent,
        icon = if success { "✓" } else { "!" },
        msg = html_escape(message),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ProxyConfig;

    fn test_client() -> SoundCloudClient {
        SoundCloudClient::new(
            "test_cid".into(),
            String::new(),
            &ProxyConfig::default(),
            None,
        )
        .expect("test client")
    }

    fn send_raw_http(port: u16, request: &str) -> String {
        let mut stream =
            TcpStream::connect(("127.0.0.1", port)).expect("connect to local auth server");
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut resp = String::new();
        let _ = stream.read_to_string(&mut resp);
        resp
    }

    #[test]
    fn clean_oauth_token_strips_prefixes_quotes_and_cookie_tails() {
        assert_eq!(
            clean_oauth_token("  OAuth 2-298423-123456-abcDEF  "),
            "2-298423-123456-abcDEF"
        );
        assert_eq!(
            clean_oauth_token("Bearer \"tok_99999999\""),
            "tok_99999999"
        );
        assert_eq!(
            clean_oauth_token("oauth_token=2-111111-222222; Path=/; Secure"),
            "2-111111-222222"
        );
    }

    #[test]
    fn guided_browser_login_serves_page_rejects_bad_state_and_completes() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let session = BrowserAuthSession::start_with_mode(
            test_client(),
            rt.handle().clone(),
            Language::En,
            AuthMode::GuidedBrowser,
            None,
            false,
        )
        .expect("start guided session");

        let port = session.port();
        assert!(port > 0);
        assert!(!session.is_official_oauth());
        assert!(session.launch_url().contains("/login?state="));

        // Initial event is Started
        let first = session
            .receiver()
            .recv_timeout(Duration::from_secs(2))
            .expect("Started event");
        assert!(matches!(
            first,
            BrowserAuthEvent::Started {
                is_official_oauth: false,
                ..
            }
        ));

        // 1. GET /login serves our guided HTML page with the CSRF state
        let login_resp = send_raw_http(
            port,
            &format!("GET /login?state={} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", session.state()),
        );
        assert!(login_resp.starts_with("HTTP/1.1 200 OK"));
        assert!(login_resp.contains("https://soundcloud.com/signin"));
        assert!(login_resp.contains(session.state()));

        // 2. POST /complete with WRONG state is rejected with 403 and keeps session alive
        let bad_body = "state=wrong_state&oauth_token=2-999999-validtoken";
        let bad_resp = send_raw_http(
            port,
            &format!(
                "POST /complete HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{}",
                bad_body.len(),
                bad_body
            ),
        );
        assert!(bad_resp.starts_with("HTTP/1.1 403 Forbidden"));

        // 3. POST /complete with VALID state completes cleanly and returns cleaned token!
        let good_body = format!(
            "state={}&oauth_token=OAuth%202-298423-777777-AbCdEf",
            session.state()
        );
        let good_resp = send_raw_http(
            port,
            &format!(
                "POST /complete HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\n\r\n{}",
                good_body.len(),
                good_body
            ),
        );
        assert!(good_resp.starts_with("HTTP/1.1 200 OK"));

        let done = session
            .receiver()
            .recv_timeout(Duration::from_secs(2))
            .expect("Succeeded event");
        assert_eq!(
            done,
            BrowserAuthEvent::Succeeded {
                oauth_token: "2-298423-777777-AbCdEf".to_string(),
                refresh_token: None,
            }
        );
    }

    #[test]
    fn guided_browser_login_handles_cancel_cleanly() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let session = BrowserAuthSession::start_with_mode(
            test_client(),
            rt.handle().clone(),
            Language::Ru,
            AuthMode::GuidedBrowser,
            None,
            false,
        )
        .expect("start guided session");

        let _ = session.receiver().recv_timeout(Duration::from_secs(2));
        let resp = send_raw_http(
            session.port(),
            "POST /cancel HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n",
        );
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        let ev = session
            .receiver()
            .recv_timeout(Duration::from_secs(2))
            .expect("Cancelled event");
        assert_eq!(ev, BrowserAuthEvent::Cancelled);
    }

    #[test]
    fn official_oauth_pkce_mode_builds_secure_soundcloud_authorize_url() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let session = BrowserAuthSession::start_with_mode(
            test_client(),
            rt.handle().clone(),
            Language::En,
            AuthMode::OfficialOAuthPkce {
                oauth_client_id: "my_dev_cid".into(),
                oauth_client_secret: "my_dev_secret".into(),
                callback_port: 0,
            },
            None,
            false,
        )
        .expect("start oauth pkce session");

        assert!(session.is_official_oauth());
        assert!(session
            .launch_url()
            .starts_with("https://secure.soundcloud.com/authorize?"));
        assert!(session.launch_url().contains("client_id=my_dev_cid"));
        assert!(session
            .launch_url()
            .contains("code_challenge_method=S256"));
        assert!(session.launch_url().contains(&format!("state={}", session.state())));
        assert_eq!(
            session.callback_url(),
            format!("http://127.0.0.1:{}/callback", session.port())
        );

        // Callback with mismatched state fails cleanly with 400
        let _ = session.receiver().recv_timeout(Duration::from_secs(2));
        let resp = send_raw_http(
            session.port(),
            "GET /callback?code=abc&state=bad HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        );
        assert!(resp.starts_with("HTTP/1.1 400 Bad Request"));
        let ev = session
            .receiver()
            .recv_timeout(Duration::from_secs(2))
            .expect("Failed event");
        assert!(matches!(ev, BrowserAuthEvent::Failed(_)));
    }
}
