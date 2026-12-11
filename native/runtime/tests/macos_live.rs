#![cfg(target_os = "macos")]
//! Real macOS capture and pointer checks. They need Screen Recording and Accessibility
//! permission for the process running the tests, which a CI runner may not grant.
use chesspilot_runtime::desktop::{
    input::{PixelPoint, Pointer},
    macos, Capture,
};

#[test]
#[ignore = "Requires CHESSPILOT_MACOS_LIVE_TEST=1 and Screen Recording permission"]
fn main_display_capture_returns_full_resolution_pixels() {
    assert_eq!(
        std::env::var("CHESSPILOT_MACOS_LIVE_TEST").as_deref(),
        Ok("1")
    );
    println!(
        "Screen Recording allowed: {}",
        macos::screen_recording_allowed(false)
    );
    let scale = macos::main_display_scale().unwrap();
    let frame = macos::MacCapture.capture().unwrap();
    assert_eq!(
        frame.image.pixels().len(),
        frame.image.width() * frame.image.height() * 3
    );
    assert!(frame.image.width() > 0 && frame.image.height() > 0);
    let distinct = frame
        .image
        .pixels()
        .chunks_exact(3)
        .step_by(97)
        .map(|p| [p[0], p[1], p[2]])
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    println!(
        "Captured {}x{} pixels at scale {scale}; {distinct} distinct sampled colours",
        frame.image.width(),
        frame.image.height()
    );
}

#[test]
#[ignore = "Requires CHESSPILOT_MACOS_LIVE_TEST=1 and Accessibility permission; moves the pointer"]
fn pointer_moves_to_requested_pixels_and_releases_the_button() {
    assert_eq!(
        std::env::var("CHESSPILOT_MACOS_LIVE_TEST").as_deref(),
        Ok("1")
    );
    println!(
        "Accessibility allowed: {}",
        macos::accessibility_allowed(false)
    );
    let mut pointer = macos::MacPointer::new().unwrap();
    let scale = macos::main_display_scale().unwrap();
    for (x, y) in [(200, 200), (420, 260), (300, 380)] {
        pointer.move_to(PixelPoint { x, y }).unwrap();
        let at = macos::current_location().unwrap();
        println!(
            "Requested pixel ({x}, {y}) -> pointer at ({:.1}, {:.1}) points",
            at.x, at.y
        );
        assert!((at.x - x as f64 / scale).abs() <= 1.0);
        assert!((at.y - y as f64 / scale).abs() <= 1.0);
    }
    // A press, drag and release on the empty desktop exercises the drag events.
    pointer.left_button(true).unwrap();
    pointer.move_to(PixelPoint { x: 360, y: 300 }).unwrap();
    pointer.left_button(false).unwrap();
}
