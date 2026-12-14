//! Global shortcuts: Alt+Shift+P / A / S reach ChessPilot while another window has the keyboard.
//! The operating system reports each press to a listener, which sets one bit per shortcut; the
//! frontend collects the bits on its own timer through the `hotkeys` command.
//!
//! Windows registers hot keys on a message thread, X11 grabs the keys on the root window, and
//! macOS registers Carbon hot keys on the main queue (no extra permission needed). Wayland does
//! not let a program see keys meant for another window, so there the listener reports that and
//! the frontend listens for signals a compositor key binding can send instead.
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicU8, Ordering},
    Mutex,
};

/// The order used for the bit of each shortcut and for the keys P, A and S below.
pub const NAMES: [&str; 3] = ["play", "auto", "stop"];
#[cfg(any(windows, target_os = "linux"))]
const LABELS: [&str; 3] = ["Alt+Shift+P", "Alt+Shift+A", "Alt+Shift+S"];
// A Mac calls the same key Option.
#[cfg(target_os = "macos")]
const LABELS: [&str; 3] = ["Option+Shift+P", "Option+Shift+A", "Option+Shift+S"];

static PENDING: AtomicU8 = AtomicU8::new(0);
static STARTED: Mutex<bool> = Mutex::new(false);
static PROBLEM: Mutex<Option<String>> = Mutex::new(None);

// Android has no listener: its floating bubble does this job.
#[cfg_attr(target_os = "android", allow(dead_code))]
fn press(index: usize) {
    if index < NAMES.len() {
        PENDING.fetch_or(1 << index, Ordering::Relaxed);
    }
}
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn problem(message: String) {
    log::warn!(target:"hotkeys","{message}");
    if let Ok(mut slot) = PROBLEM.lock() {
        *slot = Some(message);
    }
}
/// The shortcuts the listener could not get, as one sentence for the shortcuts dialog.
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn taken(missing: &[usize]) {
    if missing.is_empty() {
        return;
    }
    let labels: Vec<&str> = missing.iter().map(|&index| LABELS[index]).collect();
    problem(format!(
        "Another program already uses {}, so it only works while ChessPilot has focus.",
        labels.join(" and ")
    ));
}
fn drain() -> Vec<&'static str> {
    let bits = PENDING.swap(0, Ordering::Relaxed);
    NAMES
        .iter()
        .enumerate()
        .filter(|(index, _)| bits & (1 << index) != 0)
        .map(|(_, name)| *name)
        .collect()
}

/// Starts the listener on the first call; returns the shortcuts pressed since the last one.
pub fn take() -> Value {
    if let Ok(mut started) = STARTED.lock() {
        if !*started {
            *started = true;
            start();
        }
    }
    let error = PROBLEM.lock().ok().and_then(|slot| slot.clone());
    json!({"keys": drain(), "error": error})
}

#[cfg(any(windows, target_os = "linux"))]
fn start() {
    let spawned = std::thread::Builder::new()
        .name("hotkeys".into())
        .spawn(listen);
    if let Err(error) = spawned {
        problem(format!("Global shortcuts could not start: {error}"));
    }
}
#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn start() {}

#[cfg(windows)]
fn listen() {
    use std::{mem::zeroed, ptr::null_mut};
    use windows_sys::Win32::UI::{
        Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_NOREPEAT, MOD_SHIFT},
        WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY},
    };
    // Registered to this thread (no window), so WM_HOTKEY arrives in this thread's queue.
    let mut missing = Vec::new();
    for (index, key) in (*b"PAS").into_iter().enumerate() {
        let registered = unsafe {
            RegisterHotKey(
                null_mut(),
                index as i32 + 1,
                MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
                key as u32,
            )
        };
        if registered == 0 {
            missing.push(index);
        }
    }
    taken(&missing);
    if missing.len() == NAMES.len() {
        return;
    }
    let mut message: MSG = unsafe { zeroed() };
    while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
        if message.message == WM_HOTKEY {
            press(message.wParam.wrapping_sub(1));
        }
    }
}

#[cfg(target_os = "linux")]
fn listen() {
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    if session == "wayland" || session.is_empty() && std::env::var_os("WAYLAND_DISPLAY").is_some() {
        problem(
            "Wayland does not let apps see keys pressed in other windows. Bind keys in your \
             compositor instead: `pkill -USR1 -x chesspilot` plays the next move and \
             `pkill -USR2 -x chesspilot` turns Auto on or off."
                .into(),
        );
        return;
    }
    if let Err(error) = listen_x11() {
        problem(format!("Global shortcuts are unavailable: {error}"));
    }
}
#[cfg(target_os = "linux")]
fn listen_x11() -> Result<(), String> {
    use x11rb::{
        connection::Connection,
        protocol::{
            xproto::{ConnectionExt, GrabMode, ModMask},
            Event,
        },
    };
    let text = |error: &dyn std::fmt::Display| error.to_string();
    let (connection, screen) = x11rb::connect(None).map_err(|e| text(&e))?;
    let setup = connection.setup();
    let root = setup.roots.get(screen).ok_or("X11 screen is missing")?.root;
    let first = setup.min_keycode;
    let mapping = connection
        .get_keyboard_mapping(first, setup.max_keycode - first + 1)
        .map_err(|e| text(&e))?
        .reply()
        .map_err(|e| text(&e))?;
    let width = usize::from(mapping.keysyms_per_keycode).max(1);
    // The key that types the letter in any of its layouts (keysyms p, a, s).
    let codes: Vec<Option<u8>> = [0x70_u32, 0x61, 0x73]
        .iter()
        .map(|symbol| {
            mapping
                .keysyms
                .chunks(width)
                .position(|symbols| symbols.contains(symbol))
                .and_then(|offset| u8::try_from(offset).ok())
                .and_then(|offset| first.checked_add(offset))
        })
        .collect();
    let base = ModMask::SHIFT | ModMask::M1;
    let mut missing = Vec::new();
    for (index, code) in codes.iter().enumerate() {
        let Some(code) = *code else {
            missing.push(index);
            continue;
        };
        // Caps Lock and Num Lock count as modifiers, so every combination needs its own grab.
        for locks in [
            ModMask::from(0_u16),
            ModMask::LOCK,
            ModMask::M2,
            ModMask::LOCK | ModMask::M2,
        ] {
            let grabbed = connection
                .grab_key(
                    false,
                    root,
                    base | locks,
                    code,
                    GrabMode::ASYNC,
                    GrabMode::ASYNC,
                )
                .map_err(|e| text(&e))?
                .check();
            if grabbed.is_err() && !missing.contains(&index) {
                missing.push(index);
            }
        }
    }
    taken(&missing);
    if missing.len() == NAMES.len() {
        return Ok(());
    }
    // A held key repeats as release + press with the same timestamp; only a real press counts.
    let mut released = [0_u32; NAMES.len()];
    loop {
        match connection.wait_for_event().map_err(|e| text(&e))? {
            Event::KeyPress(event) => {
                if let Some(index) = codes.iter().position(|code| *code == Some(event.detail)) {
                    if released[index] != event.time || event.time == 0 {
                        press(index);
                    }
                }
            }
            Event::KeyRelease(event) => {
                if let Some(index) = codes.iter().position(|code| *code == Some(event.detail)) {
                    released[index] = event.time;
                }
            }
            _ => {}
        }
    }
}

#[cfg(target_os = "macos")]
mod carbon {
    use std::ffi::c_void;
    #[repr(C)]
    pub struct EventTypeSpec {
        pub class: u32,
        pub kind: u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct EventHotKeyId {
        pub signature: u32,
        pub id: u32,
    }
    pub type Handler = extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> i32;
    #[link(name = "Carbon", kind = "framework")]
    extern "C" {
        pub fn GetApplicationEventTarget() -> *mut c_void;
        pub fn InstallEventHandler(
            target: *mut c_void,
            handler: Handler,
            count: usize,
            list: *const EventTypeSpec,
            user_data: *mut c_void,
            out: *mut *mut c_void,
        ) -> i32;
        pub fn RegisterEventHotKey(
            key_code: u32,
            modifiers: u32,
            id: EventHotKeyId,
            target: *mut c_void,
            options: u32,
            out: *mut *mut c_void,
        ) -> i32;
        pub fn GetEventParameter(
            event: *mut c_void,
            name: u32,
            kind: u32,
            actual_kind: *mut u32,
            size: usize,
            actual_size: *mut usize,
            data: *mut c_void,
        ) -> i32;
    }
    extern "C" {
        pub static _dispatch_main_q: c_void;
        pub fn dispatch_async_f(
            queue: *const c_void,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }
}
#[cfg(target_os = "macos")]
const SIGNATURE: u32 = u32::from_be_bytes(*b"CPlt");
#[cfg(target_os = "macos")]
extern "C" fn pressed(
    _call: *mut std::ffi::c_void,
    event: *mut std::ffi::c_void,
    _data: *mut std::ffi::c_void,
) -> i32 {
    let mut id = carbon::EventHotKeyId {
        signature: 0,
        id: 0,
    };
    // kEventParamDirectObject as typeEventHotKeyID
    let status = unsafe {
        carbon::GetEventParameter(
            event,
            u32::from_be_bytes(*b"----"),
            u32::from_be_bytes(*b"hkid"),
            std::ptr::null_mut(),
            std::mem::size_of::<carbon::EventHotKeyId>(),
            std::ptr::null_mut(),
            (&mut id as *mut carbon::EventHotKeyId).cast(),
        )
    };
    if status == 0 && id.signature == SIGNATURE {
        press(id.id.wrapping_sub(1) as usize);
    }
    0
}
#[cfg(target_os = "macos")]
extern "C" fn register(_context: *mut std::ffi::c_void) {
    use std::ptr::null_mut;
    // kEventClassKeyboard, kEventHotKeyPressed
    let kinds = [carbon::EventTypeSpec {
        class: u32::from_be_bytes(*b"keyb"),
        kind: 5,
    }];
    let target = unsafe { carbon::GetApplicationEventTarget() };
    let installed = unsafe {
        carbon::InstallEventHandler(
            target,
            pressed,
            kinds.len(),
            kinds.as_ptr(),
            null_mut(),
            null_mut(),
        )
    };
    if installed != 0 {
        problem(format!(
            "Global shortcuts are unavailable (macOS error {installed})."
        ));
        return;
    }
    // Virtual key codes for P, A and S; Option + Shift.
    let mut missing = Vec::new();
    for (index, key_code) in [0x23_u32, 0x00, 0x01].into_iter().enumerate() {
        let mut reference = null_mut();
        let status = unsafe {
            carbon::RegisterEventHotKey(
                key_code,
                0x0800 | 0x0200,
                carbon::EventHotKeyId {
                    signature: SIGNATURE,
                    id: index as u32 + 1,
                },
                target,
                0,
                &mut reference,
            )
        };
        if status != 0 {
            missing.push(index);
        }
    }
    taken(&missing);
}
/// Carbon delivers hot keys through the application's main run loop, so they are registered there.
#[cfg(target_os = "macos")]
fn start() {
    unsafe {
        carbon::dispatch_async_f(
            std::ptr::addr_of!(carbon::_dispatch_main_q),
            std::ptr::null_mut(),
            register,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn presses_are_reported_once_in_a_fixed_order() {
        super::press(2);
        super::press(0);
        super::press(0);
        super::press(9);
        assert_eq!(super::drain(), ["play", "stop"]);
        assert!(super::drain().is_empty());
    }
}
