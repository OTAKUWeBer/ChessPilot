//! Experimental macOS main-display capture and CoreGraphics pointer input.
//!
//! Capture works in physical pixels (Retina screens are captured at full resolution).
//! CoreGraphics events use points, so the pointer divides by the display's pixel scale.
//! The pointer is moved by posting mouse events, never by warping: after a warp macOS
//! ignores mouse input for about 0.25 s, which swallowed every press of a fast gesture.
//! Both need user consent: Screen Recording for capture, Accessibility for input.
use super::{
    input::{PixelPoint, Pointer},
    Capture, CapturedFrame,
};
use crate::vision::RgbFrame;
use std::{
    ffi::{c_char, c_void},
    ptr::{null, null_mut},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

/// A CoreGraphics point (global display coordinates, in points).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct CGSize {
    width: f64,
    height: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct CGRect {
    origin: CGPoint,
    size: CGSize,
}
type Ref = *mut c_void;

const LEFT_MOUSE_DOWN: u32 = 1;
const LEFT_MOUSE_UP: u32 = 2;
const MOUSE_MOVED: u32 = 5;
const LEFT_MOUSE_DRAGGED: u32 = 6;
const LEFT_BUTTON: u32 = 0;
const HID_EVENT_TAP: u32 = 0;
const PRIVATE_STATE: i32 = -1;
const COMBINED_SESSION_STATE: i32 = 0;
const MOUSE_EVENT_NUMBER: u32 = 0;
const MOUSE_EVENT_CLICK_STATE: u32 = 1;
const MOUSE_EVENT_PRESSURE: u32 = 2;
const MOUSE_EVENT_DELTA_X: u32 = 4;
const MOUSE_EVENT_DELTA_Y: u32 = 5;
const WINDOW_LIST_ON_SCREEN_NO_DESKTOP: u32 = (1 << 0) | (1 << 4);
const CF_NUMBER_SINT32_TYPE: isize = 3;
const CF_NUMBER_FLOAT64_TYPE: isize = 6;
const CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
// kCGImageAlphaNoneSkipLast | kCGBitmapByteOrder32Big: bytes are R, G, B, padding.
const RGBX_BITMAP: u32 = 5 | (4 << 12);

#[derive(Clone, Copy, Debug)]
struct DisplayMapping {
    origin_x: f64,
    origin_y: f64,
    width: f64,
    height: f64,
    scale_x: f64,
    scale_y: f64,
}
static LAST_DISPLAY_MAPPING: Mutex<Option<DisplayMapping>> = Mutex::new(None);

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGDisplayCreateImage(display: u32) -> Ref;
    fn CGDisplayCopyDisplayMode(display: u32) -> Ref;
    fn CGDisplayModeGetPixelWidth(mode: Ref) -> usize;
    fn CGDisplayModeGetPixelHeight(mode: Ref) -> usize;
    fn CGDisplayModeRelease(mode: Ref);
    fn CGImageGetWidth(image: Ref) -> usize;
    fn CGImageGetHeight(image: Ref) -> usize;
    fn CGImageRelease(image: Ref);
    fn CGColorSpaceCreateDeviceRGB() -> Ref;
    fn CGColorSpaceRelease(space: Ref);
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: Ref,
        bitmap_info: u32,
    ) -> Ref;
    fn CGContextDrawImage(context: Ref, rect: CGRect, image: Ref);
    fn CGContextRelease(context: Ref);
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGPreflightPostEventAccess() -> bool;
    fn CGRequestPostEventAccess() -> bool;
    fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> Ref;
    fn CGRectMakeWithDictionaryRepresentation(dict: *const c_void, rect: *mut CGRect) -> bool;
    static kCGWindowLayer: *const c_void;
    static kCGWindowBounds: *const c_void;
    static kCGWindowAlpha: *const c_void;
    static kCGWindowOwnerPID: *const c_void;
    fn CGEventCreate(source: Ref) -> Ref;
    fn CGEventGetLocation(event: Ref) -> CGPoint;
    fn CGEventCreateMouseEvent(source: Ref, kind: u32, point: CGPoint, button: u32) -> Ref;
    fn CGEventSetIntegerValueField(event: Ref, field: u32, value: i64);
    fn CGEventSetDoubleValueField(event: Ref, field: u32, value: f64);
    fn CGEventPost(tap: u32, event: Ref);
    fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
    fn CGEventSourceCreate(state: i32) -> Ref;
    fn CGEventSourceSetLocalEventsSuppressionInterval(source: Ref, seconds: f64);
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: *const c_void);
    fn CFArrayGetCount(the_array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(the_array: Ref, idx: isize) -> *const c_void;
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> Ref;
    fn CFDictionaryGetValue(the_dict: *const c_void, key: *const c_void) -> *const c_void;
    fn CFNumberGetValue(number: *const c_void, the_type: isize, value_ptr: *mut c_void) -> bool;
    fn CFStringCreateWithCString(alloc: *const c_void, c_str: *const c_char, encoding: u32) -> Ref;
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
}
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
    static kAXTrustedCheckOptionPrompt: *const c_void;
    fn AXUIElementCreateSystemWide() -> Ref;
    fn AXUIElementCreateApplication(pid: i32) -> Ref;
    fn AXUIElementCopyAttributeValue(element: Ref, attribute: Ref, value: *mut Ref) -> i32;
    fn AXUIElementSetAttributeValue(element: Ref, attribute: Ref, value: *const c_void) -> i32;
    fn AXUIElementGetPid(element: Ref, pid: *mut i32) -> i32;
    fn AXUIElementSetMessagingTimeout(element: Ref, timeout_in_seconds: f32) -> i32;
}

pub const SCREEN_RECORDING_HELP: &str = "Allow ChessPilot in System Settings > Privacy & Security > Screen Recording, then quit and reopen ChessPilot. If it is already on (for example after an update), remove ChessPilot from the list with the minus button and add it again";
pub const ACCESSIBILITY_HELP: &str = "Allow ChessPilot in System Settings > Privacy & Security > Accessibility so it can move the mouse, then try again. If it is already on (for example after an update), remove ChessPilot from the list with the minus button and add it again";

/// Releases a CoreFoundation-style reference when it leaves scope.
struct Owned(Ref, unsafe extern "C" fn(Ref));
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.1)(self.0) }
        }
    }
}
unsafe extern "C" fn cf_release(value: Ref) {
    CFRelease(value);
}

pub fn screen_recording_allowed(prompt: bool) -> bool {
    unsafe { CGPreflightScreenCaptureAccess() || (prompt && CGRequestScreenCaptureAccess()) }
}
pub fn accessibility_allowed(prompt: bool) -> bool {
    unsafe {
        let ax = if AXIsProcessTrusted() != 0 {
            true
        } else if prompt {
            let keys = [kAXTrustedCheckOptionPrompt];
            let values = [kCFBooleanTrue];
            let options = Owned(
                CFDictionaryCreate(
                    null(),
                    keys.as_ptr(),
                    values.as_ptr(),
                    1,
                    (&raw const kCFTypeDictionaryKeyCallBacks).cast(),
                    (&raw const kCFTypeDictionaryValueCallBacks).cast(),
                ),
                cf_release,
            );
            AXIsProcessTrustedWithOptions(options.0) != 0
        } else {
            false
        };
        if !ax {
            return false;
        }
        CGPreflightPostEventAccess() || (prompt && CGRequestPostEventAccess())
    }
}

fn display_mapping_from_mode() -> Result<DisplayMapping, String> {
    unsafe {
        let display = CGMainDisplayID();
        let bounds = CGDisplayBounds(display);
        let mode = Owned(CGDisplayCopyDisplayMode(display), CGDisplayModeRelease);
        if mode.0.is_null() || bounds.size.width <= 0.0 || bounds.size.height <= 0.0 {
            return Err("Main display mode is unavailable".into());
        }
        let scale_x = CGDisplayModeGetPixelWidth(mode.0) as f64 / bounds.size.width;
        let scale_y = CGDisplayModeGetPixelHeight(mode.0) as f64 / bounds.size.height;
        if scale_x.is_finite()
            && scale_y.is_finite()
            && (0.5..=8.0).contains(&scale_x)
            && (0.5..=8.0).contains(&scale_y)
        {
            Ok(DisplayMapping {
                origin_x: bounds.origin.x,
                origin_y: bounds.origin.y,
                width: bounds.size.width,
                height: bounds.size.height,
                scale_x,
                scale_y,
            })
        } else {
            Err(format!("Unexpected display scale ({scale_x}, {scale_y})"))
        }
    }
}

/// Physical pixels per CoreGraphics point on the main display (2.0 on most Retina screens).
pub fn main_display_scale() -> Result<f64, String> {
    Ok(display_mapping_from_mode()?.scale_x)
}

pub struct MacCapture;
impl Capture for MacCapture {
    fn capture(&mut self) -> Result<CapturedFrame, String> {
        if !screen_recording_allowed(true) {
            return Err(SCREEN_RECORDING_HELP.into());
        }
        unsafe {
            let display = CGMainDisplayID();
            let bounds = CGDisplayBounds(display);
            let captured_at = Instant::now();
            let image = Owned(CGDisplayCreateImage(display), CGImageRelease);
            if image.0.is_null() {
                return Err(format!("Screen capture failed. {SCREEN_RECORDING_HELP}"));
            }
            let width = CGImageGetWidth(image.0);
            let height = CGImageGetHeight(image.0);
            let count = width
                .checked_mul(height)
                .filter(|&n| n > 0 && n <= 64 * 1024 * 1024)
                .ok_or("Invalid display dimensions")?;
            if bounds.size.width > 0.0 && bounds.size.height > 0.0 {
                let scale_x = width as f64 / bounds.size.width;
                let scale_y = height as f64 / bounds.size.height;
                if scale_x.is_finite()
                    && scale_y.is_finite()
                    && (0.5..=8.0).contains(&scale_x)
                    && (0.5..=8.0).contains(&scale_y)
                {
                    if let Ok(mut guard) = LAST_DISPLAY_MAPPING.lock() {
                        *guard = Some(DisplayMapping {
                            origin_x: bounds.origin.x,
                            origin_y: bounds.origin.y,
                            width: bounds.size.width,
                            height: bounds.size.height,
                            scale_x,
                            scale_y,
                        });
                    }
                }
            }
            let mut rgbx = vec![0u8; count * 4];
            let space = Owned(CGColorSpaceCreateDeviceRGB(), CGColorSpaceRelease);
            let context = Owned(
                CGBitmapContextCreate(
                    rgbx.as_mut_ptr().cast(),
                    width,
                    height,
                    8,
                    width * 4,
                    space.0,
                    RGBX_BITMAP,
                ),
                CGContextRelease,
            );
            if space.0.is_null() || context.0.is_null() {
                return Err("Could not prepare the capture buffer".into());
            }
            let rect = CGRect {
                origin: CGPoint::default(),
                size: CGSize {
                    width: width as f64,
                    height: height as f64,
                },
            };
            CGContextDrawImage(context.0, rect, image.0);
            drop(context);
            let mut rgb = Vec::with_capacity(count * 3);
            for pixel in rgbx.chunks_exact(4) {
                rgb.extend_from_slice(&pixel[..3]);
            }
            let mut frame = CapturedFrame::new(RgbFrame::new(width, height, rgb)?, 0, 0);
            frame.captured_at = captured_at;
            Ok(frame)
        }
    }
}

fn cf_string(text: &[u8]) -> Option<Owned> {
    let value =
        unsafe { CFStringCreateWithCString(null(), text.as_ptr().cast(), CF_STRING_ENCODING_UTF8) };
    if value.is_null() {
        None
    } else {
        Some(Owned(value, cf_release))
    }
}

fn focused_application_pid() -> Option<i32> {
    unsafe {
        let system = Owned(AXUIElementCreateSystemWide(), cf_release);
        if system.0.is_null() {
            return None;
        }
        let attr = cf_string(b"AXFocusedApplication\0")?;
        let mut focused: Ref = null_mut();
        if AXUIElementCopyAttributeValue(system.0, attr.0, &mut focused) != 0 || focused.is_null() {
            return None;
        }
        let focused = Owned(focused, cf_release);
        let mut pid: i32 = 0;
        if AXUIElementGetPid(focused.0, &mut pid) == 0 && pid > 0 {
            Some(pid)
        } else {
            None
        }
    }
}

fn dict_i32(dict: *const c_void, key: *const c_void) -> Option<i32> {
    unsafe {
        let num = CFDictionaryGetValue(dict, key);
        if num.is_null() {
            return None;
        }
        let mut out: i32 = 0;
        CFNumberGetValue(num, CF_NUMBER_SINT32_TYPE, (&raw mut out).cast()).then_some(out)
    }
}

fn dict_f64(dict: *const c_void, key: *const c_void) -> Option<f64> {
    unsafe {
        let num = CFDictionaryGetValue(dict, key);
        if num.is_null() {
            return None;
        }
        let mut out: f64 = 0.0;
        CFNumberGetValue(num, CF_NUMBER_FLOAT64_TYPE, (&raw mut out).cast()).then_some(out)
    }
}

fn window_owner_at(x: f64, y: f64, focused_pid: Option<i32>) -> Option<i32> {
    let own_pid = std::process::id() as i32;
    unsafe {
        let list = Owned(
            CGWindowListCopyWindowInfo(WINDOW_LIST_ON_SCREEN_NO_DESKTOP, 0),
            cf_release,
        );
        if list.0.is_null() {
            return None;
        }
        let count = CFArrayGetCount(list.0);
        for index in 0..count {
            let dict = CFArrayGetValueAtIndex(list.0, index);
            if dict.is_null() {
                continue;
            }
            let Some(pid) = dict_i32(dict, kCGWindowOwnerPID) else {
                continue;
            };
            if pid <= 0 || pid == own_pid {
                continue;
            }
            let Some(layer) = dict_i32(dict, kCGWindowLayer) else {
                continue;
            };
            if layer != 0 && Some(pid) != focused_pid {
                continue;
            }
            if dict_f64(dict, kCGWindowAlpha).is_some_and(|a| a <= 0.0) {
                continue;
            }
            let bounds_dict = CFDictionaryGetValue(dict, kCGWindowBounds);
            if bounds_dict.is_null() {
                continue;
            }
            let mut rect = CGRect::default();
            if !CGRectMakeWithDictionaryRepresentation(bounds_dict, &mut rect) {
                continue;
            }
            if x >= rect.origin.x
                && x < rect.origin.x + rect.size.width
                && y >= rect.origin.y
                && y < rect.origin.y + rect.size.height
            {
                return Some(pid);
            }
        }
    }
    None
}

pub struct MacPointer {
    held: bool,
    event_number: i64,
    mapping: DisplayMapping,
    position: CGPoint,
    /// Our own event source, with no suppression window after its events.
    source: Owned,
}
impl MacPointer {
    pub fn new() -> Result<Self, String> {
        if !accessibility_allowed(true) {
            return Err(ACCESSIBILITY_HELP.into());
        }
        if unsafe { CGEventSourceButtonState(COMBINED_SESSION_STATE, LEFT_BUTTON) } {
            return Err("Release the mouse button before starting a move".into());
        }
        let source = unsafe {
            let private = CGEventSourceCreate(PRIVATE_STATE);
            if !private.is_null() {
                private
            } else {
                CGEventSourceCreate(COMBINED_SESSION_STATE)
            }
        };
        let source = Owned(source, cf_release);
        if source.0.is_null() {
            return Err("Could not create a mouse event source".into());
        }
        unsafe { CGEventSourceSetLocalEventsSuppressionInterval(source.0, 0.0) };
        let mapping = LAST_DISPLAY_MAPPING
            .lock()
            .ok()
            .and_then(|g| *g)
            .map(Ok)
            .unwrap_or_else(display_mapping_from_mode)?;
        Ok(Self {
            held: false,
            event_number: 0,
            mapping,
            position: current_location()?,
            source,
        })
    }
    fn current_mapping(&self) -> DisplayMapping {
        LAST_DISPLAY_MAPPING
            .lock()
            .ok()
            .and_then(|g| *g)
            .unwrap_or(self.mapping)
    }
    /// Converts captured physical pixels to CoreGraphics points.
    pub fn to_points(&self, point: PixelPoint) -> (f64, f64) {
        let m = self.current_mapping();
        let max_x = (m.origin_x + m.width - 0.001).max(m.origin_x);
        let max_y = (m.origin_y + m.height - 0.001).max(m.origin_y);
        let x = (m.origin_x + point.x as f64 / m.scale_x).clamp(m.origin_x, max_x);
        let y = (m.origin_y + point.y as f64 / m.scale_y).clamp(m.origin_y, max_y);
        (x, y)
    }
    /// Ensures the application owning the window under `point` is focused so macOS
    /// delivers the upcoming click/drag instead of eating the first click for activation.
    pub fn focus_window_at(&self, point: PixelPoint, cancelled: &AtomicBool) -> Result<(), String> {
        if cancelled.load(Ordering::Acquire) {
            return Err("Stopped".into());
        }
        let (x, y) = self.to_points(point);
        let focused = focused_application_pid();
        let Some(target_pid) = window_owner_at(x, y, focused) else {
            return Ok(());
        };
        if focused == Some(target_pid) {
            return Ok(());
        }
        let activated = unsafe {
            let app = Owned(AXUIElementCreateApplication(target_pid), cf_release);
            if app.0.is_null() {
                false
            } else {
                AXUIElementSetMessagingTimeout(app.0, 0.25);
                cf_string(b"AXFrontmost\0").is_some_and(|attr| {
                    AXUIElementSetAttributeValue(app.0, attr.0, kCFBooleanTrue) == 0
                })
            }
        };
        if !activated {
            log::debug!(target: "input", "Could not focus target pid {target_pid} via Accessibility");
            return Ok(());
        }
        let deadline = Instant::now() + Duration::from_millis(150);
        while Instant::now() < deadline {
            if cancelled.load(Ordering::Acquire) {
                return Err("Stopped".into());
            }
            if focused_application_pid() == Some(target_pid) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        for _ in 0..4 {
            if cancelled.load(Ordering::Acquire) {
                return Err("Stopped".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(())
    }
    fn post(&self, kind: u32, dx: i64, dy: i64) -> Result<(), String> {
        unsafe {
            let event = Owned(
                CGEventCreateMouseEvent(self.source.0, kind, self.position, LEFT_BUTTON),
                cf_release,
            );
            if event.0.is_null() {
                return Err("Could not create a mouse event".into());
            }
            if kind != MOUSE_MOVED {
                CGEventSetIntegerValueField(event.0, MOUSE_EVENT_CLICK_STATE, 1);
                CGEventSetIntegerValueField(event.0, MOUSE_EVENT_NUMBER, self.event_number);
            }
            let pressure = if matches!(kind, LEFT_MOUSE_DOWN | LEFT_MOUSE_DRAGGED) {
                1.0
            } else {
                0.0
            };
            CGEventSetDoubleValueField(event.0, MOUSE_EVENT_PRESSURE, pressure);
            if dx != 0 || dy != 0 {
                CGEventSetIntegerValueField(event.0, MOUSE_EVENT_DELTA_X, dx);
                CGEventSetIntegerValueField(event.0, MOUSE_EVENT_DELTA_Y, dy);
            }
            CGEventPost(HID_EVENT_TAP, event.0);
        }
        Ok(())
    }
}
/// The pointer position in CoreGraphics points.
pub fn current_location() -> Result<CGPoint, String> {
    unsafe {
        let event = Owned(CGEventCreate(null_mut()), cf_release);
        if event.0.is_null() {
            return Err("Could not read the pointer position".into());
        }
        Ok(CGEventGetLocation(event.0))
    }
}
impl Pointer for MacPointer {
    fn move_to(&mut self, point: PixelPoint) -> Result<(), String> {
        let (x, y) = self.to_points(point);
        let dx = (x - self.position.x).round() as i64;
        let dy = (y - self.position.y).round() as i64;
        self.position = CGPoint { x, y };
        // The event moves the cursor; apps only see a drag when dragged events arrive
        // while the button is held.
        self.post(
            if self.held {
                LEFT_MOUSE_DRAGGED
            } else {
                MOUSE_MOVED
            },
            dx,
            dy,
        )?;
        // The window server applies the event asynchronously; give it a moment to land.
        let deadline = Instant::now() + std::time::Duration::from_millis(150);
        loop {
            let actual = current_location()?;
            if (actual.x - x).abs() <= 1.0 && (actual.y - y).abs() <= 1.0 {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err("Pointer position was clipped or changed".into());
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    fn left_button(&mut self, down: bool) -> Result<(), String> {
        if down {
            self.held = true;
            self.event_number = self.event_number.wrapping_add(1).max(1);
        }
        self.post(if down { LEFT_MOUSE_DOWN } else { LEFT_MOUSE_UP }, 0, 0)?;
        self.held = down;
        Ok(())
    }
}
impl Drop for MacPointer {
    fn drop(&mut self) {
        if self.held {
            let _ = self.left_button(false);
        }
    }
}
