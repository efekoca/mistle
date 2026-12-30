//! WebView2 environment/controller host, offline virtual-host mappings, and navigation policy.

/// Virtual host mapped read-only to the bundled `ui/` directory (never a localhost server).
pub const HOME_VIRTUAL_HOST: &str = "home.mistle.local";
/// Virtual host mapped read-only to `art/` (`assets/art` in dev) with CORS allowed for `<canvas>`
/// TreeEditor and Postcard rendering.
pub const ART_VIRTUAL_HOST: &str = "art.mistle.local";
/// Virtual host mapped read-only to `Wallpapers\` with CORS allowed for `<canvas>` postcards.
pub const WALLPAPERS_VIRTUAL_HOST: &str = "wallpapers.mistle.local";
/// Initial URL loaded inside WebView2.
pub const HOME_ENTRY_URL: &str = "https://home.mistle.local/index.html";
/// Official Microsoft Evergreen WebView2 Runtime bootstrapper link shown if runtime is absent.
pub const WEBVIEW2_DOWNLOAD_URL: &str = "https://go.microsoft.com/fwlink/p/?LinkId=2124703";

const ALLOWED_EXTERNAL_HOSTS: [&str; 3] =
    ["getmistle.app", "www.getmistle.app", "go.microsoft.com"];

/// Decision for any WebView2 navigation or new-window request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationAction {
    AllowInWebView,
    OpenExternalBrowser,
    Block,
}

/// Strict URL allowlist for WebView2 navigations and `window.open` requests.
pub fn classify_navigation(url: &str) -> NavigationAction {
    if url.eq_ignore_ascii_case("about:blank") {
        return NavigationAction::AllowInWebView;
    }
    if url.chars().any(|c| c.is_control() || c == '\\') {
        return NavigationAction::Block;
    }
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("HTTPS://"))
    else {
        return NavigationAction::Block;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return NavigationAction::Block;
    }
    let host = authority.to_ascii_lowercase();
    if host == HOME_VIRTUAL_HOST || host == ART_VIRTUAL_HOST || host == WALLPAPERS_VIRTUAL_HOST {
        return NavigationAction::AllowInWebView;
    }
    if ALLOWED_EXTERNAL_HOSTS
        .iter()
        .any(|allowed| *allowed == host)
    {
        return NavigationAction::OpenExternalBrowser;
    }
    NavigationAction::Block
}

#[cfg(windows)]
mod win {
    use std::cell::RefCell;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::rc::Rc;

    use effects_core::language::TURKISH;
    use effects_core::tr;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_COLOR, COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
        COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
        COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_WRITE,
        CreateCoreWebView2EnvironmentWithOptions, GetAvailableCoreWebView2BrowserVersionString,
        ICoreWebView2, ICoreWebView2_3, ICoreWebView2_17, ICoreWebView2Controller,
        ICoreWebView2Controller2, ICoreWebView2Environment, ICoreWebView2Environment12,
        ICoreWebView2Settings3, ICoreWebView2SharedBuffer,
    };
    use webview2_com::{
        AddScriptToExecuteOnDocumentCreatedCompletedHandler,
        CreateCoreWebView2ControllerCompletedHandler,
        CreateCoreWebView2EnvironmentCompletedHandler, NavigationCompletedEventHandler,
        NavigationStartingEventHandler, NewWindowRequestedEventHandler,
        WebMessageReceivedEventHandler,
    };
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_ICONINFORMATION, MB_YESNO, MessageBoxW,
    };
    use windows::core::{Interface, PCWSTR, PWSTR, w};

    use super::{
        ART_VIRTUAL_HOST, HOME_ENTRY_URL, HOME_VIRTUAL_HOST, NavigationAction,
        WALLPAPERS_VIRTUAL_HOST, WEBVIEW2_DOWNLOAD_URL, classify_navigation,
    };
    use crate::bridge;
    use crate::protocol::{HostToUi, UiToHost, decode_webview_message, serialize_host_message};
    use crate::words::script;

    struct CoTaskMem(*mut std::ffi::c_void);
    impl Drop for CoTaskMem {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: Allocated by WebView2 COM via `CoTaskMemAlloc`.
                unsafe { CoTaskMemFree(Some(self.0)) };
            }
        }
    }

    fn to_wide_z(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn take_pwstr(raw: PWSTR) -> Option<String> {
        if raw.is_null() {
            return None;
        }
        let _free = CoTaskMem(raw.0.cast());
        // SAFETY: Non-null NUL-terminated UTF-16 string returned by WebView2 COM.
        let wide = unsafe { raw.as_wide() };
        Some(String::from_utf16_lossy(wide))
    }

    /// Checks whether Microsoft Edge Evergreen WebView2 Runtime is installed on this machine.
    pub fn check_runtime_available() -> bool {
        let mut version = PWSTR::null();
        // SAFETY: Queries installed Evergreen WebView2 runtime version; frees returned string.
        let ok =
            unsafe { GetAvailableCoreWebView2BrowserVersionString(PCWSTR::null(), &mut version) }
                .is_ok();
        let text = take_pwstr(version);
        ok && text.is_some_and(|s| !s.trim().is_empty())
    }

    /// Displays a friendly Win32 dialog explaining that WebView2 Runtime is missing and offers to
    /// open Microsoft's official Evergreen Runtime download link.
    pub fn prompt_missing_runtime(parent: Option<HWND>) {
        let body = to_wide_z(tr(
            "Mistle Home requires Microsoft Edge WebView2 Runtime.\n\nOpen Microsoft’s official download page now?",
        ));
        let (body, title) = (PCWSTR(body.as_ptr()), w!("Mistle"));
        // SAFETY: Both texts are NUL-terminated and outlive the call.
        let choice = unsafe { MessageBoxW(parent, body, title, MB_YESNO | MB_ICONINFORMATION) };
        if choice == IDYES {
            let _ = bridge::open_external_url(parent.unwrap_or_default(), WEBVIEW2_DOWNLOAD_URL);
        }
    }

    /// Zero-copy WebView2 shared-memory ring buffer used to transfer raw RGBA MP4 frames from
    /// script to the Rust host on the STA UI thread without base64/JSON serialization.
    pub struct SharedFrameRing {
        job_id: u64,
        slots: u32,
        frame_bytes: usize,
        buffer: ICoreWebView2SharedBuffer,
        ptr: *mut u8,
        total_bytes: usize,
    }

    impl SharedFrameRing {
        /// Returns the export job ID bound to this shared-memory ring.
        pub fn job_id(&self) -> u64 {
            self.job_id
        }

        /// Returns the raw RGBA byte slice for `slot`, or `None` if `slot` is out of bounds.
        pub fn slot_slice(&self, slot: u32) -> Option<&[u8]> {
            if slot >= self.slots {
                return None;
            }
            let offset = (slot as usize).checked_mul(self.frame_bytes)?;
            let end = offset.checked_add(self.frame_bytes)?;
            if end > self.total_bytes {
                return None;
            }
            // SAFETY: `self.buffer` stays open and mapped for the lifetime of `self`; `self.ptr`
            // was validated non-null with at least `self.total_bytes` mapped bytes on creation.
            Some(unsafe { std::slice::from_raw_parts(self.ptr.add(offset), self.frame_bytes) })
        }
    }

    impl Drop for SharedFrameRing {
        fn drop(&mut self) {
            // SAFETY: Closes the shared-memory mapping owned by `self.buffer` on the UI thread.
            let _ = unsafe { self.buffer.Close() };
        }
    }

    /// Live WebView2 environment + controller + webview handle owned on the Win32 UI thread.
    pub struct WebViewHost {
        env: ICoreWebView2Environment,
        controller: ICoreWebView2Controller,
        webview: ICoreWebView2,
    }

    impl WebViewHost {
        /// Allocates a WebView2 `ICoreWebView2SharedBuffer` ring of `slots` RGBA frames and posts
        /// it to script via `PostSharedBufferToScript`. Returns `None` if the installed WebView2
        /// runtime lacks `ICoreWebView2Environment12` / `ICoreWebView2_17` or allocation fails so
        /// the caller can seamlessly fall back to base64 `postMessage`.
        pub fn create_mp4_shared_ring(
            &self,
            job_id: u64,
            frame_bytes: usize,
            slots: u32,
        ) -> Option<SharedFrameRing> {
            if slots == 0 || frame_bytes == 0 {
                return None;
            }
            let total_bytes = frame_bytes.checked_mul(slots as usize)?;
            if total_bytes > isize::MAX as usize {
                return None;
            }
            let env12 = self.env.cast::<ICoreWebView2Environment12>().ok()?;
            let webview17 = self.webview.cast::<ICoreWebView2_17>().ok()?;

            // SAFETY: Called on the STA UI thread owning `self.env`.
            let shared = unsafe { env12.CreateSharedBuffer(total_bytes as u64) }.ok()?;

            let mut actual_size = 0u64;
            let mut ptr = std::ptr::null_mut();
            // SAFETY: `shared` is a valid live `ICoreWebView2SharedBuffer` on the STA UI thread.
            let size_ok = unsafe { shared.Size(&mut actual_size) }.is_ok();
            let buf_ok = unsafe { shared.Buffer(&mut ptr) }.is_ok();
            if !size_ok || !buf_ok || ptr.is_null() || actual_size < total_bytes as u64 {
                // SAFETY: Releases the mapping before returning `None`.
                let _ = unsafe { shared.Close() };
                return None;
            }

            let meta_json = serde_json::json!({
                "type": "mp4_ring",
                "job_id": job_id,
                "slots": slots,
                "frame_bytes": frame_bytes,
            })
            .to_string();
            let meta_w = to_wide_z(&meta_json);
            // SAFETY: `shared` is live and `meta_w` is NUL-terminated UTF-16 JSON.
            if unsafe {
                webview17.PostSharedBufferToScript(
                    &shared,
                    COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_WRITE,
                    PCWSTR(meta_w.as_ptr()),
                )
            }
            .is_err()
            {
                // SAFETY: Releases the mapping when script delivery fails.
                let _ = unsafe { shared.Close() };
                return None;
            }

            Some(SharedFrameRing {
                job_id,
                slots,
                frame_bytes,
                buffer: shared,
                ptr,
                total_bytes,
            })
        }

        /// Updates the WebView2 viewport bounds to match the host window's client rectangle.
        pub fn set_bounds(&self, rect: RECT) {
            // SAFETY: Called on the STA UI thread owning the WebView2 controller.
            let _ = unsafe { self.controller.SetBounds(rect) };
        }

        /// Sets the opaque WebView2 default background color to match `tokens.json` canvas.
        pub fn set_background_rgb(&self, rgb: (u8, u8, u8)) {
            if let Ok(controller2) = self.controller.cast::<ICoreWebView2Controller2>() {
                let color = COREWEBVIEW2_COLOR {
                    A: 255,
                    R: rgb.0,
                    G: rgb.1,
                    B: rgb.2,
                };
                // SAFETY: Called on the STA UI thread owning `controller2`.
                let _ = unsafe { controller2.SetDefaultBackgroundColor(color) };
            }
        }

        /// Moves keyboard focus into the WebView2 document when the host window activates.
        pub fn focus(&self) {
            // SAFETY: Called on the STA UI thread owning `controller`.
            let _ = unsafe {
                self.controller
                    .MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC)
            };
        }

        /// Posts one [`HostToUi`] JSON message into `window.chrome.webview`.
        pub fn post_message(&self, message: &HostToUi) {
            let Ok(json) = serialize_host_message(message) else {
                return;
            };
            let wide = to_wide_z(&json);
            // SAFETY: Called on the STA UI thread with NUL-terminated JSON UTF-16 string.
            let _ = unsafe { self.webview.PostWebMessageAsJson(PCWSTR(wide.as_ptr())) };
        }

        /// Explicitly closes the WebView2 controller before window teardown.
        pub fn close(&self) {
            // SAFETY: Called on the STA UI thread during shutdown.
            let _ = unsafe { self.controller.Close() };
        }
    }

    /// Configuration passed to [`create_host`].
    pub struct WebViewConfig {
        pub hwnd: HWND,
        pub user_data_dir: PathBuf,
        pub ui_dir: PathBuf,
        pub art_dir: Option<PathBuf>,
        pub wallpapers_dir: Option<PathBuf>,
        pub initial_bounds: RECT,
        pub initial_bg_rgb: (u8, u8, u8),
    }

    /// Callbacks invoked on the Win32 UI thread during WebView2 lifecycle and messaging.
    ///
    /// `on_message` and `on_failed` run inside WebView2 COM event/completion handlers and must
    /// defer modal UI (`IFileSaveDialog::Show`, `MessageBoxW`) and re-entrant host actions to the
    /// Win32 message loop via `PostMessageW`.
    pub struct WebViewCallbacks {
        pub on_created: Box<dyn FnOnce(WebViewHost)>,
        pub on_message: Rc<dyn Fn(UiToHost)>,
        pub on_navigation_completed: Rc<dyn Fn()>,
        pub on_failed: Box<dyn FnOnce(String)>,
    }

    /// Asynchronously initializes the WebView2 environment and controller on the UI thread.
    pub fn create_host(config: WebViewConfig, callbacks: WebViewCallbacks) -> Result<(), String> {
        if let Err(err) = fs::create_dir_all(&config.user_data_dir) {
            return Err(format!(
                "Could not create WebView2 user-data directory {}: {err}",
                config.user_data_dir.display()
            ));
        }
        let user_data_w = to_wide_z(&config.user_data_dir.to_string_lossy());
        let on_created = Rc::new(RefCell::new(Some(callbacks.on_created)));
        let on_failed = Rc::new(RefCell::new(Some(callbacks.on_failed)));
        let on_message = callbacks.on_message;
        let on_navigation_completed = callbacks.on_navigation_completed;

        let fail = {
            let on_failed = on_failed.clone();
            move |msg: String| {
                if let Some(cb) = on_failed.borrow_mut().take() {
                    cb(msg);
                }
            }
        };

        let env_handler =
            CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |result, env| {
                if let Err(err) = result {
                    fail(format!("WebView2 environment creation failed: {err}"));
                    return Ok(());
                }
                let Some(env) = env else {
                    fail("WebView2 environment returned null.".into());
                    return Ok(());
                };

                let env_for_ctrl = env.clone();
                let ui_dir = config.ui_dir.clone();
                let art_dir = config.art_dir.clone();
                let wallpapers_dir = config.wallpapers_dir.clone();
                let hwnd = config.hwnd;
                let bounds = config.initial_bounds;
                let bg_rgb = config.initial_bg_rgb;
                let on_created = on_created.clone();
                let on_failed_ctrl = on_failed.clone();
                let on_message = on_message.clone();
                let on_navigation_completed = on_navigation_completed.clone();

                let ctrl_handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                    move |ctrl_res, controller| {
                        let fail_ctrl = |msg: String| {
                            if let Some(cb) = on_failed_ctrl.borrow_mut().take() {
                                cb(msg);
                            }
                        };
                        if let Err(err) = ctrl_res {
                            fail_ctrl(format!("WebView2 controller creation failed: {err}"));
                            return Ok(());
                        }
                        let Some(controller) = controller else {
                            fail_ctrl("WebView2 controller returned null.".into());
                            return Ok(());
                        };
                        match configure_controller(
                            hwnd,
                            env_for_ctrl,
                            controller,
                            &ui_dir,
                            art_dir.as_deref(),
                            wallpapers_dir.as_deref(),
                            bounds,
                            bg_rgb,
                            on_message.clone(),
                            on_navigation_completed.clone(),
                        ) {
                            Ok(host) => {
                                if let Some(cb) = on_created.borrow_mut().take() {
                                    cb(host);
                                }
                            }
                            Err(err) => fail_ctrl(err),
                        }
                        Ok(())
                    },
                ));

                // SAFETY: `env` and `hwnd` are valid on this STA UI thread.
                if let Err(err) = unsafe { env.CreateCoreWebView2Controller(hwnd, &ctrl_handler) } {
                    fail(format!("CreateCoreWebView2Controller failed: {err}"));
                }
                Ok(())
            }));

        // SAFETY: STA COM/OLE is initialized on this thread; `user_data_w` is NUL-terminated.
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                PCWSTR(user_data_w.as_ptr()),
                None,
                &env_handler,
            )
        }
        .map_err(|e| format!("CreateCoreWebView2EnvironmentWithOptions failed: {e}"))
    }

    #[allow(clippy::too_many_arguments)]
    fn configure_controller(
        hwnd: HWND,
        env: ICoreWebView2Environment,
        controller: ICoreWebView2Controller,
        ui_dir: &Path,
        art_dir: Option<&Path>,
        wallpapers_dir: Option<&Path>,
        bounds: RECT,
        bg_rgb: (u8, u8, u8),
        on_message: Rc<dyn Fn(UiToHost)>,
        on_navigation_completed: Rc<dyn Fn()>,
    ) -> Result<WebViewHost, String> {
        // SAFETY: All WebView2 COM calls below run on the STA UI thread.
        unsafe {
            let webview = controller
                .CoreWebView2()
                .map_err(|e| format!("CoreWebView2 failed: {e}"))?;

            let host = WebViewHost {
                env,
                controller: controller.clone(),
                webview: webview.clone(),
            };
            host.set_background_rgb(bg_rgb);
            host.set_bounds(bounds);
            let _ = controller.SetIsVisible(true);

            if let Ok(settings) = webview.Settings() {
                let _ = settings.SetIsScriptEnabled(true);
                let _ = settings.SetIsWebMessageEnabled(true);
                let _ = settings.SetAreDefaultScriptDialogsEnabled(false);
                let _ = settings.SetIsStatusBarEnabled(false);
                let _ = settings.SetIsZoomControlEnabled(false);
                let _ = settings.SetIsBuiltInErrorPageEnabled(false);

                #[cfg(not(debug_assertions))]
                {
                    let _ = settings.SetAreDevToolsEnabled(false);
                    let _ = settings.SetAreDefaultContextMenusEnabled(false);
                    if let Ok(settings3) = settings.cast::<ICoreWebView2Settings3>() {
                        let _ = settings3.SetAreBrowserAcceleratorKeysEnabled(false);
                    }
                }
                #[cfg(debug_assertions)]
                {
                    let _ = settings.SetAreDevToolsEnabled(true);
                    let _ = settings.SetAreDefaultContextMenusEnabled(true);
                    let _ = settings.cast::<ICoreWebView2Settings3>();
                }
            }

            let webview3 = webview
                .cast::<ICoreWebView2_3>()
                .map_err(|e| format!("ICoreWebView2_3 unavailable: {e}"))?;
            let home_host_w = to_wide_z(HOME_VIRTUAL_HOST);
            let ui_dir_w = to_wide_z(&ui_dir.to_string_lossy());
            webview3
                .SetVirtualHostNameToFolderMapping(
                    PCWSTR(home_host_w.as_ptr()),
                    PCWSTR(ui_dir_w.as_ptr()),
                    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_DENY_CORS,
                )
                .map_err(|e| format!("SetVirtualHostNameToFolderMapping(ui) failed: {e}"))?;

            if let Some(art) = art_dir
                && art.is_dir()
            {
                let art_host_w = to_wide_z(ART_VIRTUAL_HOST);
                let art_dir_w = to_wide_z(&art.to_string_lossy());
                // Allow CORS so `https://home.mistle.local` can read `tokens.json`, `flakes.json`,
                // `flakes.svg`, `Tree.png`, and `Snowman.png` onto `<canvas>` without tainting.
                let _ = webview3.SetVirtualHostNameToFolderMapping(
                    PCWSTR(art_host_w.as_ptr()),
                    PCWSTR(art_dir_w.as_ptr()),
                    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
                );
            }

            if let Some(wallpapers) = wallpapers_dir
                && wallpapers.is_dir()
            {
                let wp_host_w = to_wide_z(WALLPAPERS_VIRTUAL_HOST);
                let wp_dir_w = to_wide_z(&wallpapers.to_string_lossy());
                // Allow CORS so `https://home.mistle.local` can render wallpaper previews onto
                // `<canvas>` for Postcard PNG/MP4 export without tainting the canvas.
                let _ = webview3.SetVirtualHostNameToFolderMapping(
                    PCWSTR(wp_host_w.as_ptr()),
                    PCWSTR(wp_dir_w.as_ptr()),
                    COREWEBVIEW2_HOST_RESOURCE_ACCESS_KIND_ALLOW,
                );
            }

            let mut nav_token = 0i64;
            let nav_handler = NavigationStartingEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut raw_uri = PWSTR::null();
                    if args.Uri(&mut raw_uri).is_ok()
                        && let Some(uri) = take_pwstr(raw_uri)
                    {
                        match classify_navigation(&uri) {
                            NavigationAction::AllowInWebView => {}
                            NavigationAction::OpenExternalBrowser => {
                                let _ = args.SetCancel(true);
                                let _ = bridge::open_external_url(hwnd, &uri);
                            }
                            NavigationAction::Block => {
                                let _ = args.SetCancel(true);
                            }
                        }
                    } else {
                        let _ = args.SetCancel(true);
                    }
                }
                Ok(())
            }));
            let _ = webview.add_NavigationStarting(&nav_handler, &mut nav_token);

            let mut new_win_token = 0i64;
            let new_win_handler =
                NewWindowRequestedEventHandler::create(Box::new(move |_, args| {
                    if let Some(args) = args {
                        let _ = args.SetHandled(true);
                        let mut raw_uri = PWSTR::null();
                        if args.Uri(&mut raw_uri).is_ok()
                            && let Some(uri) = take_pwstr(raw_uri)
                            && classify_navigation(&uri) == NavigationAction::OpenExternalBrowser
                        {
                            let _ = bridge::open_external_url(hwnd, &uri);
                        }
                    }
                    Ok(())
                }));
            let _ = webview.add_NewWindowRequested(&new_win_handler, &mut new_win_token);

            let mut msg_token = 0i64;
            let msg_handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
                if let Some(args) = args {
                    let mut raw_json = PWSTR::null();
                    let text = if args.WebMessageAsJson(&mut raw_json).is_ok() {
                        take_pwstr(raw_json)
                    } else {
                        let mut raw_str = PWSTR::null();
                        if args.TryGetWebMessageAsString(&mut raw_str).is_ok() {
                            take_pwstr(raw_str)
                        } else {
                            None
                        }
                    };
                    if let Some(json) = text {
                        match decode_webview_message(&json) {
                            Ok(msg) => on_message(msg),
                            Err(err) => eprintln!("Ignoring malformed WebView2 message: {err}"),
                        }
                    }
                }
                Ok(())
            }));
            let _ = webview.add_WebMessageReceived(&msg_handler, &mut msg_token);

            let mut done_token = 0i64;
            let done_handler = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
                on_navigation_completed();
                Ok(())
            }));
            let _ = webview.add_NavigationCompleted(&done_handler, &mut done_token);

            // The page may only load once its words are there.
            let page = webview.clone();
            let open = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(
                move |_, _| {
                    let entry = to_wide_z(HOME_ENTRY_URL);
                    page.Navigate(PCWSTR(entry.as_ptr()))
                },
            ));
            let words = to_wide_z(&script(TURKISH));
            webview
                .AddScriptToExecuteOnDocumentCreated(PCWSTR(words.as_ptr()), &open)
                .map_err(|e| format!("WebView2 AddScript failed: {e}"))?;

            Ok(host)
        }
    }
}

#[cfg(windows)]
pub use win::{
    SharedFrameRing, WebViewCallbacks, WebViewConfig, WebViewHost, check_runtime_available,
    create_host, prompt_missing_runtime,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_policy_allows_local_virtual_hosts_and_allowlisted_external_urls() {
        assert_eq!(
            classify_navigation("https://home.mistle.local/index.html"),
            NavigationAction::AllowInWebView
        );
        assert_eq!(
            classify_navigation("https://art.mistle.local/Tree.png"),
            NavigationAction::AllowInWebView
        );
        assert_eq!(
            classify_navigation("https://art.mistle.local/tokens.json"),
            NavigationAction::AllowInWebView
        );
        assert_eq!(
            classify_navigation("https://wallpapers.mistle.local/aurora-fjord-3840x2160-1.jpg"),
            NavigationAction::AllowInWebView
        );
        assert_eq!(
            classify_navigation("about:blank"),
            NavigationAction::AllowInWebView
        );

        assert_eq!(
            classify_navigation("https://getmistle.app/"),
            NavigationAction::OpenExternalBrowser
        );
        assert_eq!(
            classify_navigation(WEBVIEW2_DOWNLOAD_URL),
            NavigationAction::OpenExternalBrowser
        );

        for blocked in [
            "http://home.mistle.local/index.html",
            "http://127.0.0.1:8080/",
            "file:///C:/Windows/win.ini",
            "javascript:alert(1)",
            "data:text/html,<h1>hi</h1>",
            "https://evil.example.com/",
            "https://home.mistle.local@evil.example.com/",
            "https://home.mistle.local:8443/index.html",
            "https://home.mistle.local\\evil",
        ] {
            assert_eq!(
                classify_navigation(blocked),
                NavigationAction::Block,
                "{blocked}"
            );
        }
    }
}
