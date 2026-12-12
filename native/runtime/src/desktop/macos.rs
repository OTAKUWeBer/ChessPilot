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
    ffi::c_void,
    ptr::{null, null_mut},
    time::Instant,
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
const COMBINED_SESSION_STATE: i32 = 0;
const HID_SYSTEM_STATE: i32 = 1;
const MOUSE_EVENT_CLICK_STATE: u32 = 1;
// kCGImageAlphaNoneSkipLast | kCGBitmapByteOrder32Big: bytes are R, G, B, padding.
const RGBX_BITMAP: u32 = 5 | (4 << 12);

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGMainDisplayID() -> u32;
    fn CGDisplayBounds(display: u32) -> CGRect;
    fn CGDisplayCreateImage(display: u32) -> Ref;
    fn CGDisplayCopyDisplayMode(display: u32) -> Ref;
    fn CGDisplayModeGetPixelWidth(mode: Ref) -> usize;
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
    fn CGEventCreate(source: Ref) -> Ref;
    fn CGEventGetLocation(event: Ref) -> CGPoint;
    fn CGEventCreateMouseEvent(source: Ref, kind: u32, point: CGPoint, button: u32) -> Ref;
    fn CGEventSetIntegerValueField(event: Ref, field: u32, value: i64);
    fn CGEventPost(tap: u32, event: Ref);
    fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
    fn CGEventSourceCreate(state: i32) -> Ref;
    fn CGEventSourceSetLocalEventsSuppressionInterval(source: Ref, seconds: f64);
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: *const c_void);
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> Ref;
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: u8;
    static kCFTypeDictionaryValueCallBacks: u8;
}
#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> u8;
    static kAXTrustedCheckOptionPrompt: *const c_void;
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
        if AXIsProcessTrusted() != 0 {
            return true;
        }
        if !prompt {
            return false;
        }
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
    }
}

/// Physical pixels per CoreGraphics point on the main display (2.0 on most Retina screens).
pub fn main_display_scale() -> Result<f64, String> {
    unsafe {
        let display = CGMainDisplayID();
        let bounds = CGDisplayBounds(display);
        let mode = Owned(CGDisplayCopyDisplayMode(display), CGDisplayModeRelease);
        if mode.0.is_null() || bounds.size.width <= 0.0 {
            return Err("Main display mode is unavailable".into());
        }
        let scale = CGDisplayModeGetPixelWidth(mode.0) as f64 / bounds.size.width;
        if scale.is_finite() && (0.5..=8.0).contains(&scale) {
            Ok(scale)
        } else {
            Err(format!("Unexpected display scale {scale}"))
        }
    }
}

pub struct MacCapture;
impl Capture for MacCapture {
    fn capture(&mut self) -> Result<CapturedFrame, String> {
        if !screen_recording_allowed(true) {
            return Err(SCREEN_RECORDING_HELP.into());
        }
        unsafe {
            let display = CGMainDisplayID();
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

pub struct MacPointer {
    held: bool,
    scale: f64,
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
        let source = Owned(unsafe { CGEventSourceCreate(HID_SYSTEM_STATE) }, cf_release);
        if source.0.is_null() {
            return Err("Could not create a mouse event source".into());
        }
        unsafe { CGEventSourceSetLocalEventsSuppressionInterval(source.0, 0.0) };
        Ok(Self {
            held: false,
            scale: main_display_scale()?,
            position: current_location()?,
            source,
        })
    }
    /// Converts captured physical pixels to CoreGraphics points.
    pub fn to_points(&self, point: PixelPoint) -> (f64, f64) {
        (point.x as f64 / self.scale, point.y as f64 / self.scale)
    }
    fn post(&self, kind: u32) -> Result<(), String> {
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
        self.position = CGPoint { x, y };
        // The event moves the cursor; apps only see a drag when dragged events arrive
        // while the button is held.
        self.post(if self.held {
            LEFT_MOUSE_DRAGGED
        } else {
            MOUSE_MOVED
        })?;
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
        }
        self.post(if down { LEFT_MOUSE_DOWN } else { LEFT_MOUSE_UP })?;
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
