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

#[test]
#[ignore = "Requires CHESSPILOT_MACOS_LIVE_TEST=1, Accessibility permission and Swift; moves the pointer"]
fn drag_and_click_gestures_reach_a_real_window() {
    use chesspilot_core::{board::Point, config::MoveMode};
    use chesspilot_runtime::desktop::input::mac_move;
    use std::{
        io::{BufRead, BufReader},
        process::{Command, Stdio},
        sync::{atomic::AtomicBool, mpsc},
        time::Duration,
    };
    assert_eq!(
        std::env::var("CHESSPILOT_MACOS_LIVE_TEST").as_deref(),
        Ok("1")
    );
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tool/macos_click_target.swift"
    );
    let mut target = Command::new("swift")
        .arg(script)
        .stdout(Stdio::piped())
        .spawn()
        .expect("swift is needed to open the click target window");
    let (tx, rx) = mpsc::channel();
    let stdout = target.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    // Compiling the script can take a while on a cold runner.
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(180)).as_deref(),
        Ok("ready")
    );
    let scale = macos::main_display_scale().unwrap();
    // The window spans points 100..500 on both axes; gestures stay well inside it.
    let at = |x: f64, y: f64| Point {
        x: x * scale,
        y: y * scale,
    };
    let mut pointer = macos::MacPointer::new().unwrap();
    let cancelled = AtomicBool::new(false);
    mac_move(
        &mut pointer,
        at(160., 160.),
        at(420., 420.),
        MoveMode::Drag,
        &cancelled,
    )
    .unwrap();
    mac_move(
        &mut pointer,
        at(160., 420.),
        at(420., 160.),
        MoveMode::Click,
        &cancelled,
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let _ = target.kill();
    let _ = target.wait();
    let events: Vec<String> = rx.try_iter().collect();
    println!("Window received: {events:?}");
    let count = |name: &str| events.iter().filter(|e| *e == name).count();
    // One drag (press, drags, release) and one click move (two press/release pairs).
    assert_eq!(
        count("down"),
        3,
        "presses must reach the window: {events:?}"
    );
    assert_eq!(count("up"), 3, "releases must reach the window: {events:?}");
    assert!(
        count("dragged") >= 1,
        "the drag must be seen as a drag: {events:?}"
    );
}
