//! A check on real Windows of the main window's own title bar: it opens the
//! app's window and asks Windows, through the same messages a pointer causes,
//! what is where. Run by `cargo test --test windows_title_bar`.
//!
//! The window needs a desktop, so this is not part of `cargo test`. It moves
//! the pointer while it runs.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AsyncApp};
use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, ClientToScreen,
    CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
    GetDIBits, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEINPUT, SendInput,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::*;

static FAILURES: AtomicUsize = AtomicUsize::new(0);
static FINISHED: AtomicBool = AtomicBool::new(false);

fn check(name: &str, passed: bool, detail: String) {
    if passed {
        println!("ok    {name} ({detail})");
    } else {
        println!("FAIL  {name} ({detail})");
        FAILURES.fetch_add(1, Ordering::SeqCst);
    }
}

fn hit_name(code: u32) -> String {
    match code {
        HTCLIENT => "HTCLIENT".into(),
        HTCAPTION => "HTCAPTION".into(),
        HTMINBUTTON => "HTMINBUTTON".into(),
        HTMAXBUTTON => "HTMAXBUTTON".into(),
        HTCLOSE => "HTCLOSE".into(),
        HTTOP => "HTTOP".into(),
        HTTOPLEFT => "HTTOPLEFT".into(),
        HTTOPRIGHT => "HTTOPRIGHT".into(),
        HTLEFT => "HTLEFT".into(),
        HTRIGHT => "HTRIGHT".into(),
        HTBOTTOM => "HTBOTTOM".into(),
        other => format!("hit code {other}"),
    }
}

fn point_param(point: POINT) -> LPARAM {
    ((point.x as u16 as u32) | ((point.y as u16 as u32) << 16)) as i32 as LPARAM
}

fn window_rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(hwnd, &mut rect) };
    rect
}

/// The client area in screen pixels.
fn client_rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    let mut origin = POINT::default();
    unsafe {
        GetClientRect(hwnd, &mut rect);
        ClientToScreen(hwnd, &mut origin);
    }
    RECT {
        left: origin.x,
        top: origin.y,
        right: origin.x + rect.right,
        bottom: origin.y + rect.bottom,
    }
}

fn show_rect(rect: RECT) -> String {
    format!(
        "{},{} to {},{}",
        rect.left, rect.top, rect.right, rect.bottom
    )
}

/// Puts the pointer on a screen point, as far as the window knows, then asks
/// what is there. GPUI answers from the last pointer position it heard of.
fn ask(hwnd: HWND, at: POINT) -> u32 {
    unsafe {
        SetCursorPos(at.x, at.y);
        SendMessageW(hwnd, WM_NCMOUSEMOVE, HTCLIENT as WPARAM, point_param(at));
        SendMessageW(hwnd, WM_NCHITTEST, 0, point_param(at)) as u32
    }
}

/// Presses and releases the left button on a non-client part.
fn click(hwnd: HWND, code: u32, at: POINT) {
    unsafe {
        SetCursorPos(at.x, at.y);
        SendMessageW(hwnd, WM_NCMOUSEMOVE, code as WPARAM, point_param(at));
        SendMessageW(hwnd, WM_NCLBUTTONDOWN, code as WPARAM, point_param(at));
        SendMessageW(hwnd, WM_NCLBUTTONUP, code as WPARAM, point_param(at));
    }
}

/// Right-clicks a screen point with real input, as a mouse sends it (posted
/// messages skip what Windows does between the button going down and coming up),
/// and says whether a menu opened. A menu is a modal loop, so another thread
/// looks for it and closes it.
async fn right_click_opens_menu(cx: &AsyncApp, hwnd: HWND, at: POINT) -> (bool, String) {
    let under = ask(hwnd, at);
    let thread = unsafe { GetCurrentThreadId() };
    let owner = hwnd as usize;
    let watcher = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(700));
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let asked = unsafe { GetGUIThreadInfo(thread, &mut info) } != 0;
        unsafe { PostMessageW(owner as HWND, WM_CANCELMODE, 0, 0) };
        if asked { info.flags } else { 0 }
    });
    let button = |flags| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let right_click = [button(MOUSEEVENTF_RIGHTDOWN), button(MOUSEEVENTF_RIGHTUP)];
    let sent = unsafe {
        SetForegroundWindow(hwnd);
        SetCursorPos(at.x, at.y);
        SendInput(2, right_click.as_ptr(), std::mem::size_of::<INPUT>() as i32)
    };
    cx.background_executor()
        .timer(Duration::from_millis(1800))
        .await;
    let flags = watcher.join().unwrap_or(0);
    let foreground = unsafe { GetForegroundWindow() } == hwnd;
    (
        flags & (GUI_INMENUMODE | GUI_SYSTEMMENUMODE | GUI_POPUPMENUMODE) != 0,
        format!(
            "{} at {},{}, inputs sent {sent}, thread flags {flags:#x}, window in front {foreground}",
            hit_name(under),
            at.x,
            at.y
        ),
    )
}

/// What is on screen where the window is.
fn grab(hwnd: HWND) -> Option<image::RgbaImage> {
    let rect = window_rect(hwnd);
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    if width <= 0 || height <= 0 {
        return None;
    }
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    let copied = unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let previous = SelectObject(memory, bitmap);
        let blitted = BitBlt(
            memory,
            0,
            0,
            width,
            height,
            screen,
            rect.left,
            rect.top,
            SRCCOPY | CAPTUREBLT,
        );
        SelectObject(memory, previous);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Negative for rows from the top down.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        let lines = GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            pixels.as_mut_ptr().cast(),
            &mut info,
            DIB_RGB_COLORS,
        );
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        blitted != 0 && lines == height
    };
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    copied
        .then(|| image::RgbaImage::from_raw(width as u32, height as u32, pixels))
        .flatten()
}

/// The window under test.
#[derive(Clone)]
struct Target {
    handle: AnyWindowHandle,
    hwnd: HWND,
    shots: PathBuf,
}

impl Target {
    async fn wait(cx: &AsyncApp) {
        cx.background_executor()
            .timer(Duration::from_millis(900))
            .await;
    }

    fn scale(&self, cx: &mut AsyncApp) -> f32 {
        cx.update_window(self.handle, |_, window, _| window.scale_factor())
            .expect("scale factor")
    }

    /// The bounds of an element, in logical pixels from the client's corner.
    fn bounds(&self, cx: &mut AsyncApp, id: &'static str) -> Bounds<Pixels> {
        cx.update_window(self.handle, |_, window, _| window.find(id).bounds())
            .expect("element bounds")
    }

    fn screen_point(&self, cx: &mut AsyncApp, x: Pixels, y: Pixels) -> POINT {
        let scale = self.scale(cx);
        let mut point = POINT {
            x: (x.as_f32() * scale).round() as i32,
            y: (y.as_f32() * scale).round() as i32,
        };
        unsafe { ClientToScreen(self.hwnd, &mut point) };
        point
    }

    fn centre(&self, cx: &mut AsyncApp, id: &'static str) -> POINT {
        let centre = self.bounds(cx, id).center();
        self.screen_point(cx, centre.x, centre.y)
    }

    fn expect_at(&self, name: &str, at: POINT, expected: u32) {
        let got = ask(self.hwnd, at);
        check(
            name,
            got == expected,
            format!(
                "at {},{}: {}, wanted {}",
                at.x,
                at.y,
                hit_name(got),
                hit_name(expected)
            ),
        );
    }

    fn expect_element(&self, cx: &mut AsyncApp, id: &'static str, expected: u32) {
        let at = self.centre(cx, id);
        self.expect_at(id, at, expected);
    }

    /// Where each part of the top row and the frame's edges are.
    fn hit_tests(&self, cx: &mut AsyncApp, maximized: bool) {
        self.expect_element(cx, "window-minimize", HTMINBUTTON);
        self.expect_element(cx, "window-maximize", HTMAXBUTTON);
        self.expect_element(cx, "window-close", HTCLOSE);
        self.expect_element(cx, "search-field", HTCLIENT);
        self.expect_element(cx, "account", HTCLIENT);
        self.expect_element(cx, "detail-back", HTCLIENT);
        self.expect_element(cx, "sidebar-toggle", HTCLIENT);

        let search = self.bounds(cx, "search-field");
        let above_search = self.screen_point(cx, search.center().x, search.top() - px(3.));
        self.expect_at("empty top row above search", above_search, HTCAPTION);
        let account = self.bounds(cx, "account");
        let gap = self.screen_point(
            cx,
            (search.right() + account.left()) / 2.,
            account.center().y,
        );
        self.expect_at("gap between search and account", gap, HTCAPTION);
        let toggle = self.bounds(cx, "sidebar-toggle");
        let brand = self.screen_point(cx, toggle.left() - px(70.), toggle.center().y);
        self.expect_at("sidebar brand", brand, HTCAPTION);

        let client = client_rect(self.hwnd);
        let middle = POINT {
            x: (client.left + client.right) / 2,
            y: (client.top + client.bottom) / 2,
        };
        self.expect_at("middle of the page", middle, HTCLIENT);

        let corner = POINT {
            x: client.right - 1,
            y: client.top,
        };
        if maximized {
            self.expect_at("top right corner, maximised", corner, HTCLOSE);
            return;
        }
        self.expect_at("top right corner", corner, HTTOPRIGHT);
        let top = POINT {
            x: middle.x,
            y: client.top + 1,
        };
        self.expect_at("top edge", top, HTTOP);
        let top_left = POINT {
            x: client.left,
            y: client.top,
        };
        self.expect_at("top left corner", top_left, HTTOPLEFT);
        let left = POINT {
            x: client.left - 3,
            y: middle.y,
        };
        self.expect_at("left edge", left, HTLEFT);
        let right = POINT {
            x: client.right + 2,
            y: middle.y,
        };
        self.expect_at("right edge", right, HTRIGHT);
        let bottom = POINT {
            x: middle.x,
            y: client.bottom + 2,
        };
        self.expect_at("bottom edge", bottom, HTBOTTOM);
    }

    /// Apple's taller row: its own doors, and the empty room around them.
    fn apple_hit_tests(&self, cx: &mut AsyncApp) {
        for (id, code) in [
            ("window-minimize", HTMINBUTTON),
            ("window-maximize", HTMAXBUTTON),
            ("window-close", HTCLOSE),
            ("detail-back", HTCLIENT),
            ("history-forward", HTCLIENT),
            ("search-field", HTCLIENT),
            ("mini-player-toggle", HTCLIENT),
            ("settings", HTCLIENT),
            ("account", HTCLIENT),
            ("nav-home", HTCLIENT),
        ] {
            self.expect_element(cx, id, code);
        }
        let search = self.bounds(cx, "search-field");
        let above_search = self.screen_point(cx, search.center().x, search.top() - px(3.));
        self.expect_at("Apple: empty row above search", above_search, HTCAPTION);
        let mini = self.bounds(cx, "mini-player-toggle");
        let gap = self.screen_point(cx, (search.right() + mini.left()) / 2., search.center().y);
        self.expect_at("Apple: empty row beside search", gap, HTCAPTION);
        let brand = self.screen_point(cx, px(60.), px(14.));
        self.expect_at("Apple: sidebar brand", brand, HTCAPTION);
        let client = client_rect(self.hwnd);
        let corner = POINT {
            x: client.right - 1,
            y: client.top,
        };
        self.expect_at("Apple: top right corner", corner, HTTOPRIGHT);
    }

    fn shot(&self, name: &str) {
        let path = self.shots.join(format!("{name}.png"));
        if grab(self.hwnd).is_some_and(|image| image.save(&path).is_ok()) {
            println!("      screenshot {name}.png");
        } else {
            println!("      no screenshot for {name}");
        }
    }

    fn set_style(&self, cx: &mut AsyncApp, style: ThemeStyle) {
        cx.update_window(self.handle, |_, window, cx| {
            let workspace = services::AppServices::root(cx)
                .and_then(|root| root.upgrade())
                .expect("workspace");
            workspace.update(cx, |workspace, cx| {
                workspace.set_theme_style(style, window, cx);
            });
        })
        .expect("switch theme");
    }
}

/// Opens an artist's page with a smooth made-up photo and looks on screen for
/// a line where the photo meets its continuation to the left. Only the real
/// GPU shows one: it comes from how a stretched picture's edge is sampled.
async fn artist_photo_join(target: &Target, probe: &mut super::BackendProbe, cx: &mut AsyncApp) {
    let url = "https://fixtures.invalid/smooth.png";
    // Blue first, as GPUI holds pictures. Smooth, so that anything drawn unlike
    // its neighbours stands out, and small, so that it is stretched hard: the
    // more it is, the more of what lies past its edge is drawn.
    let photo = image::RgbaImage::from_fn(128, 128, |x, y| {
        image::Rgba([150 - (y / 4) as u8, 170, 220 - (x / 4) as u8, 255])
    });
    cx.update_window(target.handle, |_, _, cx| {
        services::AppServices::image_cache(cx).update(cx, |cache, _| {
            let photo = gpui_kit::RenderImage::new([image::Frame::new(photo)]);
            cache.seed_artist_fixture(url, std::sync::Arc::new(photo));
        });
        let workspace = services::AppServices::root(cx)
            .and_then(|root| root.upgrade())
            .expect("workspace");
        workspace.update(cx, |workspace, cx| {
            let artist = model::ArtistRef {
                name: "Artist".into(),
                source_id: Some("smoke-artist".into()),
                spotify_uri: None,
            };
            workspace.open_artist(artist, Route::LikedSongs, cx);
        });
    })
    .expect("open artist");
    let respond = loop {
        match probe.commands.try_recv().expect("artist request") {
            BackendCommand::LoadArtist { respond, .. } => break respond,
            _ => continue,
        }
    };
    let artist = model::Artist {
        picture_url: Some(url.into()),
        genres: Vec::new(),
        provider: model::Provider::Spotify,
        source_id: "smoke-artist".into(),
        spotify_uri: None,
        name: "Artist".into(),
        artwork_url: Some(url.into()),
    };
    let tracks = (0..3).map(super::track).collect();
    respond
        .send(Ok((artist, tracks, Vec::<model::Album>::new().into())))
        .expect("artist reply");
    Target::wait(cx).await;
    Target::wait(cx).await;
    target.shot("artist-page");

    let photo = target.bounds(cx, "artist-hero-photo");
    let top = target.screen_point(cx, photo.left(), photo.top() + px(20.));
    let window = window_rect(target.hwnd);
    let (join, top) = ((top.x - window.left) as u32, (top.y - window.top) as u32);
    let rows = (130. * target.scale(cx)) as u32;
    let screen = grab(target.hwnd).expect("screen pixels");
    // Each pixel near the join against a straight run between two clear of it.
    let (mut worst, mut at) = (0.0_f32, (0, 0));
    for y in top..top + rows {
        let (left, right) = (
            screen.get_pixel(join - 6, y).0,
            screen.get_pixel(join + 6, y).0,
        );
        for step in 3..=9 {
            let pixel = screen.get_pixel(join - 6 + step, y).0;
            for channel in 0..3 {
                let (from, to) = (f32::from(left[channel]), f32::from(right[channel]));
                let expected = from + (to - from) * step as f32 / 12.;
                let off = (f32::from(pixel[channel]) - expected).abs();
                if off > worst {
                    (worst, at) = (off, (join - 6 + step, y));
                }
            }
        }
    }
    let beside = screen.get_pixel(join + 6, top + rows / 2).0;
    check(
        "no line where the artist's photo meets its continuation",
        worst <= 3. && beside[0] > 80,
        format!(
            "join at {join}, worst step {worst:.1} at {},{}; photo beside it {beside:?}",
            at.0, at.1
        ),
    );
}

async fn script(target: Target, mut probe: super::BackendProbe, cx: &mut AsyncApp) {
    let hwnd = target.hwnd;
    // The runner's screen is smaller than the default window.
    unsafe {
        SetWindowPos(hwnd, std::ptr::null_mut(), 8, 8, 1000, 720, SWP_NOZORDER);
        SetForegroundWindow(hwnd);
    }
    Target::wait(cx).await;
    Target::wait(cx).await;
    println!(
        "      scale {}, window {}, client {}",
        target.scale(cx),
        show_rect(window_rect(hwnd)),
        show_rect(client_rect(hwnd))
    );

    let (window, client) = (window_rect(hwnd), client_rect(hwnd));
    check(
        "opened with New: no system title bar",
        client.top == window.top,
        format!("window top {}, client top {}", window.top, client.top),
    );
    target.shot("new-window");
    target.hit_tests(cx, false);

    // Maximise through the button, as a click does.
    let at = target.centre(cx, "window-maximize");
    click(hwnd, HTMAXBUTTON, at);
    Target::wait(cx).await;
    check(
        "maximise button maximises",
        unsafe { IsZoomed(hwnd) } != 0,
        show_rect(window_rect(hwnd)),
    );
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetMonitorInfoW(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
    };
    let (work, client) = (monitor.rcWork, client_rect(hwnd));
    check(
        "maximised page is not cut off",
        client.top == work.top
            && client.bottom <= work.bottom
            && client.left >= work.left
            && client.right <= work.right,
        format!(
            "client {}, work area {}",
            show_rect(client),
            show_rect(work)
        ),
    );
    target.shot("new-maximised");
    target.hit_tests(cx, true);
    let at = target.centre(cx, "window-maximize");
    click(hwnd, HTMAXBUTTON, at);
    Target::wait(cx).await;
    check(
        "maximise button restores",
        unsafe { IsZoomed(hwnd) } == 0,
        show_rect(window_rect(hwnd)),
    );

    let at = target.centre(cx, "window-minimize");
    click(hwnd, HTMINBUTTON, at);
    Target::wait(cx).await;
    check(
        "minimise button minimises",
        unsafe { IsIconic(hwnd) } != 0,
        String::from("IsIconic"),
    );
    unsafe { ShowWindow(hwnd, SW_RESTORE) };
    Target::wait(cx).await;

    // Double-click on the empty top row, which Windows itself handles.
    let search = target.bounds(cx, "search-field");
    let caption = target.screen_point(cx, search.center().x, search.top() - px(3.));
    for (message, name) in [
        (true, "double-click maximises"),
        (false, "double-click restores"),
    ] {
        let search = target.bounds(cx, "search-field");
        let at = target.screen_point(cx, search.center().x, search.top() - px(3.));
        unsafe {
            SetCursorPos(at.x, at.y);
            SendMessageW(hwnd, WM_NCMOUSEMOVE, HTCAPTION as WPARAM, point_param(at));
            SendMessageW(
                hwnd,
                WM_NCLBUTTONDBLCLK,
                HTCAPTION as WPARAM,
                point_param(at),
            );
        }
        Target::wait(cx).await;
        check(
            name,
            (unsafe { IsZoomed(hwnd) } != 0) == message,
            show_rect(window_rect(hwnd)),
        );
    }

    let (menu, detail) = right_click_opens_menu(cx, hwnd, caption).await;
    check(
        "right-click on the empty top row opens the window's menu",
        menu,
        detail,
    );

    // Switching the theme shows and hides the system's bar in place.
    let outer = window_rect(hwnd);
    let caption_height = unsafe { GetSystemMetrics(SM_CYCAPTION) };
    target.set_style(cx, ThemeStyle::Classic);
    Target::wait(cx).await;
    let (window, client) = (window_rect(hwnd), client_rect(hwnd));
    check(
        "Classic brings the system title bar back",
        client.top - window.top >= caption_height,
        format!(
            "window top {}, client top {}, caption {caption_height}",
            window.top, client.top
        ),
    );
    check(
        "the window keeps its size and place",
        show_rect(window) == show_rect(outer),
        format!("{} then {}", show_rect(outer), show_rect(window)),
    );
    let drawn = cx
        .update_window(target.handle, |_, window, _| {
            window.viewport_size().height.as_f32() * window.scale_factor()
        })
        .expect("viewport");
    check(
        "GPUI draws the smaller client area",
        (drawn - (client.bottom - client.top) as f32).abs() <= 1.,
        format!("{drawn} of {}", client.bottom - client.top),
    );
    target.shot("classic-window");
    // The system's own bar, for comparison: its menu is Windows' doing.
    let title = POINT {
        x: (window.left + window.right) / 2,
        y: client.top - caption_height / 2,
    };
    let (menu, detail) = right_click_opens_menu(cx, hwnd, title).await;
    check(
        "right-click on Classic's title bar opens the window's menu",
        menu,
        detail,
    );

    target.set_style(cx, ThemeStyle::New);
    Target::wait(cx).await;
    let (window, client) = (window_rect(hwnd), client_rect(hwnd));
    check(
        "New hides the system title bar again",
        client.top == window.top,
        format!("window top {}, client top {}", window.top, client.top),
    );
    target.expect_element(cx, "window-maximize", HTMAXBUTTON);

    // Apple draws the same buttons over its own row, switched to in place.
    let outer = window_rect(hwnd);
    target.set_style(cx, ThemeStyle::Apple);
    Target::wait(cx).await;
    let (window, client) = (window_rect(hwnd), client_rect(hwnd));
    check(
        "Apple keeps the system title bar hidden",
        client.top == window.top && show_rect(window) == show_rect(outer),
        format!("window top {}, client top {}", window.top, client.top),
    );
    target.shot("apple-window");
    target.apple_hit_tests(cx);
    target.set_style(cx, ThemeStyle::NoFrame);
    Target::wait(cx).await;
    let (window, client) = (window_rect(hwnd), client_rect(hwnd));
    check(
        "No frame keeps the system title bar hidden",
        client.top == window.top && show_rect(window) == show_rect(outer),
        format!("window top {}, client top {}", window.top, client.top),
    );
    target.expect_element(cx, "window-maximize", HTMAXBUTTON);
    target.shot("no-frame-window");
    target.set_style(cx, ThemeStyle::New);
    Target::wait(cx).await;

    artist_photo_join(&target, &mut probe, cx).await;
    // The same page with its picture behind the whole window.
    target.set_style(cx, ThemeStyle::NoFrame);
    Target::wait(cx).await;
    target.shot("no-frame-artist");

    // Last: the close button.
    let at = target.centre(cx, "window-close");
    click(hwnd, HTCLOSE, at);
    Target::wait(cx).await;
}

/// Reports the last check and ends the process.
fn finish(hwnd: usize) -> ! {
    check(
        "close button closes the window",
        unsafe { IsWindow(hwnd as HWND) } == 0,
        String::from("IsWindow"),
    );
    let failures = FAILURES.load(Ordering::SeqCst);
    println!("windows title bar: {failures} failed checks");
    std::process::exit(i32::from(failures != 0));
}

pub(crate) fn run() {
    let shots = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/windows-title-bar");
    std::fs::create_dir_all(&shots).expect("screenshot folder");
    // A modal loop that never ends must not hang the run.
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(120));
        println!("FAIL  timed out after two minutes");
        std::process::exit(2);
    });
    static HWND_UNDER_TEST: AtomicUsize = AtomicUsize::new(0);
    let _ = env_logger::builder()
        .filter_level(log::LevelFilter::Warn)
        .try_init();
    gpui_kit::application()
        .with_assets(assets::CadenceAssets)
        .with_quit_mode(gpui_kit::QuitMode::Explicit)
        .run(move |cx: &mut App| {
            fonts::register(cx).expect("bundled Inter fonts");
            let backend = super::initialize(cx, ThemePreference::Dark);
            services::AppServices::set_theme_style(ThemeStyle::New, cx);
            super::ready(cx);
            windows::open_main_window(cx);
            cx.activate(true);
            let Some(handle) = services::AppServices::main_window(cx) else {
                println!("FAIL  this machine could not open a window; nothing was checked");
                std::process::exit(3);
            };
            let hwnd = handle
                .update(cx, |_, window, _| windows::hwnd(window))
                .ok()
                .flatten()
                .expect("native window handle");
            HWND_UNDER_TEST.store(hwnd as usize, Ordering::SeqCst);
            let target = Target {
                handle,
                hwnd,
                shots,
            };
            cx.spawn(async move |cx| {
                // The first frames, and the fonts and images behind them.
                Target::wait(cx).await;
                script(target, backend, cx).await;
                FINISHED.store(true, Ordering::SeqCst);
                finish(HWND_UNDER_TEST.load(Ordering::SeqCst));
            })
            .detach();
        });
    // Closing the window can end the app before the script resumes.
    if !FINISHED.load(Ordering::SeqCst) {
        finish(HWND_UNDER_TEST.load(Ordering::SeqCst));
    }
}
