//! Off-screen Win32 regression checks. Never activate a user's window, read settings,
//! register a tray icon, connect to a device or use a real invitation.
use super::*;

unsafe fn drain(h: HWND) {
    let mut msg = MSG::default();
    while PeekMessageW(&mut msg, h, WM_APP, WM_APP + 100, PM_REMOVE) != 0 {
        DispatchMessageW(&msg);
    }
}

#[test]
fn outside_click_releases_popup() {
    unsafe {
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(null()),
            lpszClassName: w!("BambuWatch.Tests.Dismiss"),
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&wc), 0);
        let h = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            wc.lpszClassName,
            w!("BW offscreen test"),
            WS_POPUP | WS_CLIPCHILDREN,
            -30000,
            -30000,
            0,
            0,
            null_mut(),
            null_mut(),
            wc.hInstance,
            null(),
        );
        assert!(!h.is_null());
        let mut app = App::new(h, Config::default());
        app.tray_ready = true;
        APP.with(|cell| *cell.borrow_mut() = Some(app));
        let show = |page: Page| {
            APP.with(|cell| {
                let mut data = cell.borrow_mut();
                let app = data.as_mut().unwrap();
                app.go(page);
                let (w, height) = if page == Mini {
                    (drill::SMALL_W, drill::SMALL_H)
                } else {
                    (W, H)
                };
                app.show_at(-30000, -30000, w, height, false);
                assert!(app.visible());
                assert_ne!(GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST, 0);
                let mut r = RECT::default();
                GetWindowRect(h, &mut r);
                assert_eq!((r.right - r.left, r.bottom - r.top), (w, height));
            });
        };
        let mut failures = Vec::new();
        for (page, msg, nested) in [
            (Home, WM_ACTIVATE, false),
            (Devices, WM_ACTIVATE, true),
            (Options, WM_ACTIVATEAPP, false),
            (ToPhone, WM_ACTIVATE, true),
            (FromPhone, WM_ACTIVATE, false),
            (Home, WM_CLOSE, false),
            (Home, WM_TIMER, false),
        ] {
            show(page);
            UpdateWindow(h);
            assert!(APP.with(|cell| !cell.borrow().as_ref().unwrap().hits.is_empty()));
            if msg == WM_TIMER {
                SendMessageW(h, WM_TIMER, 1, 0);
            } else if nested {
                APP.with(|cell| {
                    let _in_handler = cell.borrow_mut();
                    SendMessageW(h, msg, 0, 0);
                });
            } else {
                SendMessageW(h, msg, 0, 0);
            }
            drain(h);
            let mut rect = RECT::default();
            GetWindowRect(h, &mut rect);
            let visible = IsWindowVisible(h) != 0;
            let size = (rect.right - rect.left, rect.bottom - rect.top);
            let topmost = GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
            let is_home = APP.with(|cell| cell.borrow().as_ref().unwrap().page == Home);
            if visible || topmost || size != (0, 0) || !is_home {
                failures.push((page, msg, nested, visible, size, topmost, is_home));
            }
        }
        // Moving focus inside the panel does not deactivate the top-level window.
        show(Devices);
        SendMessageW(h, WM_KILLFOCUS, 0, 0);
        SendMessageW(h, WM_ACTIVATE, WA_ACTIVE as usize, 0);
        drain(h);
        assert_ne!(IsWindowVisible(h), 0);
        SendMessageW(h, WM_CLOSE, 0, 0);
        show(Mini);
        SendMessageW(h, WM_ACTIVATE, 0, 0);
        SendMessageW(h, WM_ACTIVATEAPP, 0, 0);
        SendMessageW(h, WM_TIMER, 1, 0);
        drain(h);
        assert!(IsWindowVisible(h) != 0);
        SendMessageW(h, WM_CLOSE, 0, 0);
        assert_eq!(IsWindowVisible(h), 0);
        let mut app = APP.with(|cell| cell.borrow_mut().take().unwrap());
        app.end_pair();
        app.clear_edits();
        DeleteObject(app.edit_brush);
        DestroyWindow(h);
        UnregisterClassW(wc.lpszClassName, wc.hInstance);
        assert!(
            failures.is_empty(),
            "page, message, nested, visible, size, topmost, reset: {failures:?}"
        );
    }
}
