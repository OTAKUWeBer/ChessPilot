#![cfg(windows)]
//! Real API test owns its target window; it never clicks an existing application.
use chesspilot_core::{board::Point, config::MoveMode};
use chesspilot_runtime::desktop::{
    input::windows_move,
    windows::{WindowsCapture, WindowsPointer},
    Capture,
};
use std::{
    mem::size_of,
    ptr::{null, null_mut},
    sync::{atomic::AtomicBool, Mutex},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{
        LibraryLoader::GetModuleHandleW,
        Threading::{GetCurrentProcess, GetGuiResources, GR_GDIOBJECTS},
    },
    UI::{
        HiDpi::{
            GetThreadDpiAwarenessContext, SetThreadDpiAwarenessContext,
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        },
        Input::{
            GetRawInputData,
            KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
            RegisterRawInputDevices, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER,
            RIDEV_INPUTSINK, RIDEV_REMOVE, RID_INPUT, RIM_TYPEMOUSE,
        },
        WindowsAndMessaging::*,
    },
};

static EVENTS: Mutex<Vec<(u32, i32, i32)>> = Mutex::new(Vec::new());
/// Raw mouse moves as games see them: (absolute?, x, y).
static RAW: Mutex<Vec<(bool, i32, i32)>> = Mutex::new(Vec::new());
fn physical_cursor() -> (i32, i32) {
    unsafe {
        let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut point = POINT { x: 0, y: 0 };
        let result = GetCursorPos(&mut point);
        SetThreadDpiAwarenessContext(previous);
        assert_ne!(result, 0);
        (point.x, point.y)
    }
}
unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_INPUT => {
            unsafe {
                let mut raw: RAWINPUT = std::mem::zeroed();
                let mut size = size_of::<RAWINPUT>() as u32;
                let read = GetRawInputData(
                    lparam as HRAWINPUT,
                    RID_INPUT,
                    (&mut raw as *mut RAWINPUT).cast(),
                    &mut size,
                    size_of::<RAWINPUTHEADER>() as u32,
                );
                if read != u32::MAX && raw.header.dwType == RIM_TYPEMOUSE {
                    let mouse = raw.data.mouse;
                    if mouse.lLastX != 0 || mouse.lLastY != 0 {
                        RAW.lock().unwrap().push((
                            mouse.usFlags & 1 != 0, // MOUSE_MOVE_ABSOLUTE
                            mouse.lLastX,
                            mouse.lLastY,
                        ));
                    }
                }
                DefWindowProcW(hwnd, message, wparam, lparam)
            }
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP => {
            EVENTS.lock().unwrap().push((
                message,
                (lparam & 0xffff) as i16 as i32,
                ((lparam >> 16) & 0xffff) as i16 as i32,
            ));
            0
        }
        WM_PAINT => {
            unsafe {
                let mut paint: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut paint);
                let top = CreateSolidBrush(0x00332211);
                let bottom = CreateSolidBrush(0x0011aacc);
                FillRect(
                    dc,
                    &RECT {
                        left: 0,
                        top: 0,
                        right: 400,
                        bottom: 150,
                    },
                    top,
                );
                FillRect(
                    dc,
                    &RECT {
                        left: 0,
                        top: 150,
                        right: 400,
                        bottom: 300,
                    },
                    bottom,
                );
                DeleteObject(top);
                DeleteObject(bottom);
                EndPaint(hwnd, &paint);
            }
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
struct Target {
    hwnd: HWND,
    name: Vec<u16>,
    cursor: POINT,
}
impl Target {
    fn new() -> Self {
        unsafe {
            let mut cursor = POINT { x: 0, y: 0 };
            assert_ne!(GetCursorPos(&mut cursor), 0);
            let name: Vec<_> = "ChessPilot native adapter test\0".encode_utf16().collect();
            let class = WNDCLASSW {
                lpfnWndProc: Some(window_proc),
                hInstance: GetModuleHandleW(null()),
                lpszClassName: name.as_ptr(),
                ..std::mem::zeroed()
            };
            assert_ne!(RegisterClassW(&class), 0);
            let old_dpi = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            assert!(!old_dpi.is_null());
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                name.as_ptr(),
                name.as_ptr(),
                WS_POPUP | WS_VISIBLE,
                100,
                100,
                400,
                300,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            SetThreadDpiAwarenessContext(old_dpi);
            assert!(!hwnd.is_null(), "{}", std::io::Error::last_os_error());
            UpdateWindow(hwnd);
            // Listen like a game: raw mouse input, even while another window has focus.
            let device = RAWINPUTDEVICE {
                usUsagePage: 1,
                usUsage: 2,
                dwFlags: RIDEV_INPUTSINK,
                hwndTarget: hwnd,
            };
            assert_ne!(
                RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32),
                0,
                "{}",
                std::io::Error::last_os_error()
            );
            Self { hwnd, name, cursor }
        }
    }
    fn pump(&self) {
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    fn button_events(&self, count: usize) -> Vec<(u32, i32, i32)> {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            self.pump();
            let events = EVENTS.lock().unwrap().clone();
            if events.len() >= count {
                return events;
            }
            assert!(
                Instant::now() < deadline,
                "Input was not received by target: {events:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
impl Drop for Target {
    fn drop(&mut self) {
        unsafe {
            let device = RAWINPUTDEVICE {
                usUsagePage: 1,
                usUsage: 2,
                dwFlags: RIDEV_REMOVE,
                hwndTarget: null_mut(),
            };
            RegisterRawInputDevices(&device, 1, size_of::<RAWINPUTDEVICE>() as u32);
            DestroyWindow(self.hwnd);
            UnregisterClassW(self.name.as_ptr(), GetModuleHandleW(null()));
            SetCursorPos(self.cursor.x, self.cursor.y);
        }
    }
}
#[test]
#[ignore = "Requires CHESSPILOT_DESKTOP_TEST=1 and an interactive Windows desktop; creates its own test window"]
fn real_primary_capture_and_pointer_delivery_to_owned_window() {
    assert_eq!(std::env::var("CHESSPILOT_DESKTOP_TEST").as_deref(), Ok("1"));
    assert!(
        unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } >= 0,
        "Release the physical mouse before the test"
    );
    let target = Target::new();
    target.pump();
    let dpi = unsafe { GetThreadDpiAwarenessContext() };
    let mut capture = WindowsCapture;
    let mut image = capture.capture().unwrap();
    // UpdateWindow paints synchronously, but desktop composition can present it later.
    let presented = Instant::now() + Duration::from_secs(2);
    while Instant::now() < presented {
        let top = (120 * image.image.width() + 120) * 3;
        let bottom = (370 * image.image.width() + 120) * 3;
        if image.image.pixels().get(top..top + 3) == Some(&[0x11, 0x22, 0x33])
            && image.image.pixels().get(bottom..bottom + 3) == Some(&[0xcc, 0xaa, 0x11])
        {
            break;
        }
        target.pump();
        std::thread::sleep(Duration::from_millis(5));
        image = capture.capture().unwrap();
    }
    assert_eq!(
        unsafe { GetThreadDpiAwarenessContext() },
        dpi,
        "Thread DPI context leaked"
    );
    assert_eq!((image.bounds.x, image.bounds.y), (0, 0));
    assert!(image.image.width() >= 500 && image.image.height() >= 400);
    let pixel = |x: usize, y: usize| {
        &image.image.pixels()
            [(y * image.image.width() + x) * 3..(y * image.image.width() + x) * 3 + 3]
    };
    assert_eq!(
        pixel(120, 120),
        [0x11, 0x22, 0x33],
        "RGB channel order/top-down rows"
    );
    assert_eq!(pixel(120, 370), [0xcc, 0xaa, 0x11], "Lower half of target");
    let objects = unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
    for _ in 0..10 {
        capture.capture().unwrap();
    }
    assert!(
        unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) } <= objects + 1,
        "Capture leaked GDI handles"
    );
    for mode in [MoveMode::Drag, MoveMode::Click] {
        target.pump();
        EVENTS.lock().unwrap().clear();
        RAW.lock().unwrap().clear();
        let start = Point { x: 140., y: 140. };
        let end = Point { x: 440., y: 340. };
        for point in [start, end] {
            let hit = unsafe {
                let previous =
                    SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
                let hit = WindowFromPoint(POINT {
                    x: point.x as i32,
                    y: point.y as i32,
                });
                SetThreadDpiAwarenessContext(previous);
                hit
            };
            assert_eq!(hit, target.hwnd, "Target is covered; refusing input");
        }
        let mut pointer = WindowsPointer::new().unwrap();
        windows_move(&mut pointer, start, end, mode, &AtomicBool::new(false)).unwrap();
        let expected = if mode == MoveMode::Drag {
            vec![(WM_LBUTTONDOWN, 40, 40), (WM_LBUTTONUP, 340, 240)]
        } else {
            vec![
                (WM_LBUTTONDOWN, 40, 40),
                (WM_LBUTTONUP, 40, 40),
                (WM_LBUTTONDOWN, 340, 240),
                (WM_LBUTTONUP, 340, 240),
            ]
        };
        assert_eq!(target.button_events(expected.len()), expected);
        // Issue #25: games that read raw input must see the pointer move, both as an
        // absolute position and as relative deltas.
        let raw = RAW.lock().unwrap().clone();
        assert!(
            raw.iter().any(|(absolute, ..)| *absolute),
            "{mode:?}: no absolute raw move: {raw:?}"
        );
        assert!(
            raw.iter().any(|(absolute, ..)| !*absolute),
            "{mode:?}: no relative raw move: {raw:?}"
        );
        assert!(
            unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } >= 0,
            "Mouse remained held"
        );
        assert_eq!(unsafe { GetThreadDpiAwarenessContext() }, dpi);
    }
    EVENTS.lock().unwrap().clear();
    let mut pointer = WindowsPointer::new().unwrap();
    let target_point = chesspilot_runtime::desktop::return_target::ReturnTarget {
        window: target.hwnd as u64,
        x: 40,
        y: 40,
    };
    pointer
        .return_to_window(target_point, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(physical_cursor(), (140, 140));
    unsafe {
        let previous = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        SetWindowPos(
            target.hwnd,
            HWND_TOPMOST,
            120,
            100,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE,
        );
        SetThreadDpiAwarenessContext(previous);
    }
    target.pump();
    pointer
        .return_to_window(target_point, &AtomicBool::new(false))
        .unwrap();
    assert_eq!(
        physical_cursor(),
        (160, 140),
        "Return must query the window's current position"
    );
    assert!(pointer
        .return_to_window(target_point, &AtomicBool::new(true))
        .is_err());
    assert!(pointer
        .return_to_window(
            chesspilot_runtime::desktop::return_target::ReturnTarget {
                window: unsafe { GetDesktopWindow() } as u64,
                ..target_point
            },
            &AtomicBool::new(false)
        )
        .is_err());
    unsafe {
        ShowWindow(target.hwnd, SW_HIDE);
    }
    assert!(pointer
        .return_to_window(target_point, &AtomicBool::new(false))
        .is_err());
    target.pump();
    assert!(
        EVENTS.lock().unwrap().is_empty(),
        "Pointer return must never click"
    );
    assert_eq!(unsafe { GetThreadDpiAwarenessContext() }, dpi);
}
