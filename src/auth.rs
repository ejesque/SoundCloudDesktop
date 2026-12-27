//! Native in-app SoundCloud sign-in window for SoundCloudDesktop.
//!
//! Opens an isolated, transient native Win32 dialog hosting official `https://soundcloud.com/signin`
//! via Microsoft Edge WebView2 (`webview2-com` + official `windows` crate):
//! - Zero local HTTP server (`127.0.0.1`) and zero manual cookie/token copying.
//! - Automatically routes through the app's active Xray VLESS SOCKS5 or custom proxy when enabled.
//! - Reads the official `oauth_token` cookie via `ICoreWebView2CookieManager::GetCookies` the moment
//!   SoundCloud completes authentication, closes the dialog immediately, deletes the temporary
//!   WebView2 user-data directory so no unencrypted browser session remains on disk, and focuses
//!   the main SoundCloudDesktop window.

use crate::config::{Language, ProxyConfig};
use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, unbounded};
use rust_glass::Waker;
use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};

pub const SOUNDCLOUD_SIGNIN_URL: &str = "https://soundcloud.com/signin";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthEvent {
    /// Sign-in dialog opened and is displaying `https://soundcloud.com/signin`.
    Opened,
    /// SoundCloud issued a valid `oauth_token` session cookie; dialog is closing automatically.
    Succeeded { oauth_token: String },
    /// User closed or cancelled the sign-in window before signing in.
    Cancelled,
    /// Native WebView2 sign-in window failed to initialize.
    Failed(String),
}

/// Active native in-app SoundCloud sign-in window session.
///
/// Runs on a dedicated Win32 STA thread so it never blocks or conflicts with the main
/// `rust-glass` GPU window. Dropping the session closes the sign-in window cleanly.
pub struct InAppAuthSession {
    rx: Receiver<AuthEvent>,
    hwnd_raw: Arc<AtomicIsize>,
}

impl InAppAuthSession {
    /// Opens the in-app SoundCloud sign-in window pointing directly to `https://soundcloud.com/signin`.
    pub fn start(
        lang: Language,
        proxy: &ProxyConfig,
        active_socks_url: Option<&str>,
        waker: Option<Waker>,
    ) -> Result<Self> {
        let (tx, rx) = unbounded();
        let hwnd_raw = Arc::new(AtomicIsize::new(0));
        let proxy_arg = resolve_webview_proxy_arg(proxy, active_socks_url);

        #[cfg(windows)]
        {
            let hwnd_for_thread = hwnd_raw.clone();
            std::thread::Builder::new()
                .name("sc-inapp-signin".to_string())
                .spawn(move || {
                    win_impl::run_signin_window(lang, proxy_arg, hwnd_for_thread, tx, waker);
                })
                .context("Failed to spawn in-app sign-in window thread")?;
        }

        #[cfg(not(windows))]
        {
            let _ = (lang, proxy_arg);
            let _ = tx.send(AuthEvent::Failed(
                "In-app sign-in window is currently supported on Windows only".to_string(),
            ));
            wake(&waker);
        }

        Ok(Self { rx, hwnd_raw })
    }

    /// Brings the open sign-in window to the foreground.
    pub fn focus(&self) {
        #[cfg(windows)]
        {
            let raw = self.hwnd_raw.load(Ordering::SeqCst);
            if raw != 0 {
                win_impl::focus_hwnd(raw);
            }
        }
    }

    /// Non-blocking poll for the UI frame loop.
    pub fn try_recv(&self) -> Option<AuthEvent> {
        self.rx.try_recv().ok()
    }

    /// Closes the sign-in window cleanly if it is still open.
    pub fn cancel(&self) {
        #[cfg(windows)]
        {
            let raw = self.hwnd_raw.load(Ordering::SeqCst);
            if raw != 0 {
                win_impl::close_hwnd(raw);
            }
        }
    }
}

impl Drop for InAppAuthSession {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Computes the Chromium/WebView2 `--proxy-server` / `--no-proxy-server` argument matching the
/// app's active Xray SOCKS5 or custom proxy configuration.
pub fn resolve_webview_proxy_arg(
    proxy: &ProxyConfig,
    active_socks_url: Option<&str>,
) -> Option<String> {
    if let Some(socks) = active_socks_url {
        let trimmed = socks.trim();
        if !trimmed.is_empty() {
            let normalized = normalize_chromium_proxy_url(trimmed);
            return Some(format!("--proxy-server={}", normalized));
        }
    }
    let custom = proxy.custom_proxy_url.trim();
    if !custom.is_empty() {
        let normalized = normalize_chromium_proxy_url(custom);
        return Some(format!("--proxy-server={}", normalized));
    }
    if !proxy.use_system_proxy {
        return Some("--no-proxy-server".to_string());
    }
    None
}

fn normalize_chromium_proxy_url(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("socks5h://") {
        format!("socks5://{}", rest)
    } else if let Some(rest) = raw.strip_prefix("socks4a://") {
        format!("socks4://{}", rest)
    } else {
        raw.to_string()
    }
}

/// Cleans SoundCloud OAuth cookie/token strings (strips `OAuth `, `Bearer `, `oauth_token=`,
/// surrounding quotes, trailing semicolons, and whitespace).
pub fn clean_oauth_token(raw: &str) -> String {
    let mut s = raw
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == ';')
        .trim();
    if let Some((first, _)) = s.split_once(';') {
        s = first.trim();
    }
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
    s.chars()
        .filter(|c| !c.is_control() && !c.is_whitespace())
        .collect()
}

fn wake(waker: &Option<Waker>) {
    if let Some(w) = waker {
        w.wake();
    }
}

/// Brings this desktop application's main window to the foreground after sign-in completes.
#[cfg(windows)]
pub fn bring_app_window_to_foreground() {
    win_impl::bring_main_app_to_foreground();
}

#[cfg(not(windows))]
pub fn bring_app_window_to_foreground() {}

#[cfg(windows)]
mod win_impl {
    use super::{AuthEvent, SOUNDCLOUD_SIGNIN_URL, clean_oauth_token, wake};
    use crate::config::Language;
    use crossbeam_channel::Sender;
    use rand::Rng as _;
    use rust_glass::Waker;
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_COLOR, CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2_2,
        ICoreWebView2Controller, ICoreWebView2Controller2, ICoreWebView2EnvironmentOptions,
    };
    use webview2_com::{
        CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
        CreateCoreWebView2EnvironmentCompletedHandler, GetCookiesCompletedHandler,
        NavigationCompletedEventHandler, take_pwstr,
    };
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
    use windows::Win32::Graphics::Gdi::CreateSolidBrush;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow,
        DispatchMessageW, EnumWindows, GetClientRect, GetMessageW, GetSystemMetrics,
        GetWindowThreadProcessId, IDC_ARROW, IsIconic, IsWindowVisible, KillTimer, LoadCursorW,
        LoadIconW, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN,
        SW_RESTORE, SW_SHOW, SetForegroundWindow, SetTimer, ShowWindow, TranslateMessage, WM_CLOSE,
        WM_DESTROY, WM_SIZE, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_CLIPCHILDREN, WS_MINIMIZEBOX,
        WS_OVERLAPPED, WS_SYSMENU, WS_THICKFRAME, WS_VISIBLE,
    };
    use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, w};

    const TIMER_POLL_COOKIE: usize = 1;
    const POLL_INTERVAL_MS: u32 = 500;
    const CLASS_NAME: PCWSTR = w!("SoundCloudDesktopAuthDialog");

    struct ThreadAuthState {
        hwnd: HWND,
        controller: Option<ICoreWebView2Controller>,
        webview2: Option<ICoreWebView2_2>,
        poll_in_flight: Cell<bool>,
        finished: Cell<bool>,
        succeeded: Cell<bool>,
        tx: Sender<AuthEvent>,
        waker: Option<Waker>,
    }

    thread_local! {
        static AUTH_STATE: RefCell<Option<ThreadAuthState>> = const { RefCell::new(None) };
    }

    pub fn focus_hwnd(raw: isize) {
        let hwnd = HWND(raw as *mut std::ffi::c_void);
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
        }
    }

    pub fn close_hwnd(raw: isize) {
        let hwnd = HWND(raw as *mut std::ffi::c_void);
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    pub fn bring_main_app_to_foreground() {
        struct Search {
            pid: u32,
            found: HWND,
        }

        unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let st = unsafe { &mut *(lparam.0 as *mut Search) };
            let mut win_pid: u32 = 0;
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
                if win_pid == st.pid && IsWindowVisible(hwnd).as_bool() {
                    st.found = hwnd;
                    return BOOL(0);
                }
            }
            BOOL(1)
        }

        unsafe {
            let mut st = Search {
                pid: GetCurrentProcessId(),
                found: HWND(std::ptr::null_mut()),
            };
            let _ = EnumWindows(Some(enum_proc), LPARAM((&mut st as *mut Search) as isize));
            if !st.found.0.is_null() {
                if IsIconic(st.found).as_bool() {
                    let _ = ShowWindow(st.found, SW_RESTORE);
                }
                let _ = BringWindowToTop(st.found);
                let _ = SetForegroundWindow(st.found);
            }
        }
    }

    pub fn run_signin_window(
        lang: Language,
        proxy_arg: Option<String>,
        hwnd_slot: Arc<AtomicIsize>,
        tx: Sender<AuthEvent>,
        waker: Option<Waker>,
    ) {
        let com_init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if com_init.is_err() {
            let _ = tx.send(AuthEvent::Failed(format!(
                "COM initialization failed: {:?}",
                com_init
            )));
            wake(&waker);
            return;
        }

        let user_data_dir = create_temp_auth_dir();
        let res = run_window_loop(
            lang,
            proxy_arg,
            &user_data_dir,
            hwnd_slot.clone(),
            tx.clone(),
            waker.clone(),
        );
        hwnd_slot.store(0, Ordering::SeqCst);

        let mut was_finished = false;
        let mut was_succeeded = false;
        AUTH_STATE.with(|cell| {
            if let Some(mut st) = cell.borrow_mut().take() {
                was_finished = st.finished.get();
                was_succeeded = st.succeeded.get();
                if let Some(ctrl) = st.controller.take() {
                    unsafe {
                        let _ = ctrl.Close();
                    }
                }
                st.webview2 = None;
            }
        });

        unsafe {
            CoUninitialize();
        }

        if let Err(err_msg) = res {
            if !was_finished {
                let _ = tx.send(AuthEvent::Failed(err_msg));
                wake(&waker);
            }
        } else if !was_finished {
            let _ = tx.send(AuthEvent::Cancelled);
            wake(&waker);
        }

        if was_succeeded {
            bring_main_app_to_foreground();
        }

        // Wipe the temporary WebView2 profile folder cleanly so zero unencrypted session cookies
        // remain on disk — only our hardware-bound DPAPI vault (`config.scv`) stores the token.
        cleanup_temp_auth_dir(&user_data_dir);
    }

    fn run_window_loop(
        lang: Language,
        proxy_arg: Option<String>,
        user_data_dir: &PathBuf,
        hwnd_slot: Arc<AtomicIsize>,
        tx: Sender<AuthEvent>,
        waker: Option<Waker>,
    ) -> Result<(), String> {
        unsafe {
            let hinstance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
            let bg_brush = CreateSolidBrush(COLORREF(0x000F_0B0B)); // #0B0B0F dark OLED background
            let app_icon = LoadIconW(Some(hinstance.into()), PCWSTR(1 as *const u16)).ok();

            let wc = WNDCLASSW {
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hInstance: hinstance.into(),
                hIcon: app_icon.unwrap_or_default(),
                hbrBackground: bg_brush,
                lpszClassName: CLASS_NAME,
                lpfnWndProc: Some(wnd_proc),
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);

            let win_w = 520;
            let win_h = 700;
            let scr_w = GetSystemMetrics(SM_CXSCREEN);
            let scr_h = GetSystemMetrics(SM_CYSCREEN);
            let x = if scr_w > win_w {
                (scr_w - win_w) / 2
            } else {
                CW_USEDEFAULT
            };
            let y = if scr_h > win_h {
                (scr_h - win_h) / 2
            } else {
                CW_USEDEFAULT
            };

            let title = if lang == Language::Ru {
                HSTRING::from("Вход в SoundCloud — SoundCloudDesktop")
            } else {
                HSTRING::from("Sign in to SoundCloud — SoundCloudDesktop")
            };

            let style = WS_OVERLAPPED
                | WS_CAPTION
                | WS_SYSMENU
                | WS_MINIMIZEBOX
                | WS_THICKFRAME
                | WS_CLIPCHILDREN
                | WS_VISIBLE;

            let hwnd = CreateWindowExW(
                Default::default(),
                CLASS_NAME,
                &title,
                style,
                x,
                y,
                win_w,
                win_h,
                None,
                None,
                Some(hinstance.into()),
                None,
            )
            .map_err(|e| format!("Failed to create sign-in window: {}", e))?;

            let dark_mode: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&dark_mode as *const i32) as *const std::ffi::c_void,
                std::mem::size_of::<i32>() as u32,
            );

            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            hwnd_slot.store(hwnd.0 as isize, Ordering::SeqCst);

            AUTH_STATE.with(|cell| {
                *cell.borrow_mut() = Some(ThreadAuthState {
                    hwnd,
                    controller: None,
                    webview2: None,
                    poll_in_flight: Cell::new(false),
                    finished: Cell::new(false),
                    succeeded: Cell::new(false),
                    tx: tx.clone(),
                    waker: waker.clone(),
                });
            });

            let opts = CoreWebView2EnvironmentOptions::default();
            opts.set_language(if lang == Language::Ru { "ru" } else { "en-US" }.to_string());
            if let Some(arg) = proxy_arg {
                opts.set_additional_browser_arguments(arg);
            }
            let opts_iface: ICoreWebView2EnvironmentOptions = opts.into();
            let udf = HSTRING::from(user_data_dir.as_os_str());

            let env_handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
                move |env_res, env_opt| {
                    if let Err(e) = env_res {
                        fail_and_close(
                            hwnd,
                            format!(
                                "Microsoft Edge WebView2 Runtime is required for in-app sign-in: {}",
                                e
                            ),
                        );
                        return Ok(());
                    }
                    let Some(env) = env_opt else {
                        fail_and_close(hwnd, "WebView2 environment returned None".to_string());
                        return Ok(());
                    };

                    let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(
                        Box::new(move |ctrl_res, ctrl_opt| {
                            if let Err(e) = ctrl_res {
                                fail_and_close(
                                    hwnd,
                                    format!("WebView2 controller creation failed: {}", e),
                                );
                                return Ok(());
                            }
                            let Some(controller) = ctrl_opt else {
                                fail_and_close(hwnd, "WebView2 controller returned None".to_string());
                                return Ok(());
                            };

                            if let Ok(ctrl2) = controller.cast::<ICoreWebView2Controller2>() {
                                let _ = ctrl2.SetDefaultBackgroundColor(COREWEBVIEW2_COLOR {
                                    A: 255,
                                    R: 11,
                                    G: 11,
                                    B: 15,
                                });
                            }

                            let mut rc = RECT::default();
                            let _ = GetClientRect(hwnd, &mut rc);
                            let _ = controller.SetBounds(rc);
                            let _ = controller.SetIsVisible(true);

                            let Ok(webview) = controller.CoreWebView2() else {
                                fail_and_close(hwnd, "Failed to access ICoreWebView2".to_string());
                                return Ok(());
                            };
                            let Ok(webview2) = webview.cast::<ICoreWebView2_2>() else {
                                fail_and_close(
                                    hwnd,
                                    "WebView2 runtime does not support CookieManager".to_string(),
                                );
                                return Ok(());
                            };

                            // Trigger an immediate cookie check whenever navigation completes
                            let nav_handler = NavigationCompletedEventHandler::create(Box::new(
                                move |_wv, _args| {
                                    trigger_cookie_poll();
                                    Ok(())
                                },
                            ));
                            let mut nav_token: i64 = 0;
                            let _ = webview.add_NavigationCompleted(&nav_handler, &mut nav_token);

                            let signin_url = HSTRING::from(SOUNDCLOUD_SIGNIN_URL);
                            let _ = webview.Navigate(&signin_url);

                            AUTH_STATE.with(|cell| {
                                if let Some(ref mut st) = *cell.borrow_mut() {
                                    st.controller = Some(controller);
                                    st.webview2 = Some(webview2);
                                    let _ = st.tx.send(AuthEvent::Opened);
                                    wake(&st.waker);
                                }
                            });

                            let _ = SetTimer(Some(hwnd), TIMER_POLL_COOKIE, POLL_INTERVAL_MS, None);
                            Ok(())
                        }),
                    );

                    if let Err(e) = env.CreateCoreWebView2Controller(hwnd, &ctrl_handler) {
                        fail_and_close(hwnd, format!("CreateCoreWebView2Controller failed: {}", e));
                    }
                    Ok(())
                },
            ));

            if let Err(e) = CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &udf,
                &opts_iface,
                &env_handler,
            ) {
                let _ = DestroyWindow(hwnd);
                return Err(format!(
                    "Failed to start WebView2 sign-in dialog (install Microsoft Edge WebView2 Runtime): {}",
                    e
                ));
            }

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            Ok(())
        }
    }

    fn fail_and_close(hwnd: HWND, msg: String) {
        AUTH_STATE.with(|cell| {
            if let Some(ref st) = *cell.borrow() {
                if !st.finished.replace(true) {
                    let _ = st.tx.send(AuthEvent::Failed(msg));
                    wake(&st.waker);
                }
            }
        });
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }

    fn trigger_cookie_poll() {
        let maybe_cm_and_hwnd = AUTH_STATE.with(|cell| {
            let borrow = cell.borrow();
            let st = borrow.as_ref()?;
            if st.finished.get() || st.poll_in_flight.get() {
                return None;
            }
            let wv2 = st.webview2.as_ref()?;
            let cm = unsafe { wv2.CookieManager().ok()? };
            st.poll_in_flight.set(true);
            Some((cm, st.hwnd))
        });

        let Some((cookie_manager, hwnd)) = maybe_cm_and_hwnd else {
            return;
        };

        let uri = HSTRING::from("https://soundcloud.com");
        let handler = GetCookiesCompletedHandler::create(Box::new(move |res, list_opt| {
            let mut found_token: Option<String> = None;
            if res.is_ok() {
                if let Some(list) = list_opt {
                    let mut count: u32 = 0;
                    if unsafe { list.Count(&mut count) }.is_ok() {
                        for i in 0..count {
                            if let Ok(cookie) = unsafe { list.GetValueAtIndex(i) } {
                                let mut name_ptr = PWSTR::null();
                                let mut val_ptr = PWSTR::null();
                                if unsafe { cookie.Name(&mut name_ptr) }.is_ok()
                                    && unsafe { cookie.Value(&mut val_ptr) }.is_ok()
                                {
                                    let name = take_pwstr(name_ptr);
                                    let value = take_pwstr(val_ptr);
                                    if name == "oauth_token" {
                                        let cleaned = clean_oauth_token(&value);
                                        if cleaned.len() >= 16 {
                                            found_token = Some(cleaned);
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            let mut should_close = false;
            AUTH_STATE.with(|cell| {
                if let Some(ref st) = *cell.borrow() {
                    st.poll_in_flight.set(false);
                    if let Some(tok) = found_token {
                        if !st.finished.replace(true) {
                            st.succeeded.set(true);
                            let _ = st.tx.send(AuthEvent::Succeeded { oauth_token: tok });
                            wake(&st.waker);
                            should_close = true;
                        }
                    }
                }
            });

            if should_close {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            Ok(())
        }));

        if unsafe { cookie_manager.GetCookies(&uri, &handler) }.is_err() {
            AUTH_STATE.with(|cell| {
                if let Some(ref st) = *cell.borrow() {
                    st.poll_in_flight.set(false);
                }
            });
        }
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_SIZE => {
                AUTH_STATE.with(|cell| {
                    if let Some(ref st) = *cell.borrow() {
                        if let Some(ref ctrl) = st.controller {
                            let mut rc = RECT::default();
                            unsafe {
                                let _ = GetClientRect(hwnd, &mut rc);
                                let _ = ctrl.SetBounds(rc);
                            }
                        }
                    }
                });
                LRESULT(0)
            }
            WM_TIMER => {
                if wparam.0 == TIMER_POLL_COOKIE {
                    trigger_cookie_poll();
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_POLL_COOKIE);
                }
                AUTH_STATE.with(|cell| {
                    if let Some(ref mut st) = *cell.borrow_mut() {
                        if let Some(ctrl) = st.controller.take() {
                            unsafe {
                                let _ = ctrl.Close();
                            }
                        }
                        st.webview2 = None;
                    }
                });
                unsafe {
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn create_temp_auth_dir() -> PathBuf {
        let mut suffix = [0u8; 8];
        rand::rng().fill(&mut suffix);
        let hex_suffix = hex::encode(suffix);
        let dir = std::env::temp_dir().join(format!(
            "SoundCloudDesktop-Auth-{}-{}",
            std::process::id(),
            hex_suffix
        ));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    fn cleanup_temp_auth_dir(dir: &PathBuf) {
        for _ in 0..8 {
            if !dir.exists() {
                return;
            }
            if std::fs::remove_dir_all(dir).is_ok() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_oauth_token_strips_prefixes_quotes_and_cookie_tails() {
        assert_eq!(clean_oauth_token("OAuth 2-298541-123456-abc"), "2-298541-123456-abc");
        assert_eq!(
            clean_oauth_token("  \"oauth_token=2-298541-123456-abc; path=/\"  "),
            "2-298541-123456-abc"
        );
        assert_eq!(clean_oauth_token("Bearer tok_xyz"), "tok_xyz");
    }

    #[test]
    fn resolve_webview_proxy_arg_normalizes_xray_and_custom_proxies() {
        let mut cfg = ProxyConfig::default();
        assert_eq!(resolve_webview_proxy_arg(&cfg, None), None);

        assert_eq!(
            resolve_webview_proxy_arg(&cfg, Some("socks5h://127.0.0.1:41234")),
            Some("--proxy-server=socks5://127.0.0.1:41234".to_string())
        );

        cfg.custom_proxy_url = "http://127.0.0.1:7890".to_string();
        assert_eq!(
            resolve_webview_proxy_arg(&cfg, None),
            Some("--proxy-server=http://127.0.0.1:7890".to_string())
        );

        cfg.custom_proxy_url.clear();
        cfg.use_system_proxy = false;
        assert_eq!(
            resolve_webview_proxy_arg(&cfg, None),
            Some("--no-proxy-server".to_string())
        );
    }

    #[cfg(windows)]
    #[test]
    fn in_app_webview2_signin_window_opens_and_cancels_cleanly() {
        let session = InAppAuthSession::start(Language::En, &ProxyConfig::default(), None, None)
            .expect("should spawn WebView2 sign-in window");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        let mut opened = false;
        while std::time::Instant::now() < deadline {
            if let Some(ev) = session.try_recv() {
                match ev {
                    AuthEvent::Opened => {
                        opened = true;
                        break;
                    }
                    AuthEvent::Failed(err) => panic!("WebView2 sign-in failed to open: {}", err),
                    _ => {}
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(opened, "WebView2 sign-in window should emit AuthEvent::Opened");

        session.cancel();
        let cancel_deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut cancelled = false;
        while std::time::Instant::now() < cancel_deadline {
            if let Some(AuthEvent::Cancelled) = session.try_recv() {
                cancelled = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        assert!(
            cancelled,
            "WebView2 sign-in window should emit AuthEvent::Cancelled on cancel()"
        );
    }
}
