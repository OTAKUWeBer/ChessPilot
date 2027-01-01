use chesspilot_core::{
    board::{BoardGeometry, Point},
    config::MoveMode,
    detection::Detection,
    Color,
};
use chesspilot_runtime::{
    desktop::{
        input::{
            mac_move, mac_tap, windows_glide_move, windows_glide_path, windows_glide_tap,
            windows_move, windows_tap, InputError, PixelPoint, Pointer,
        },
        observe, Capture, CaptureBounds, CapturedFrame,
    },
    vision::{BoardReader, Predictor, RgbFrame},
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[test]
fn return_targets_require_a_nonzero_native_window_and_integer_client_pixels() {
    use chesspilot_runtime::desktop::return_target::ReturnTarget;
    use serde_json::json;
    let valid = json!({"window":123,"x":10,"y":20});
    let target = ReturnTarget::parse(&valid).unwrap();
    assert_eq!((target.window, target.x, target.y), (123, 10, 20));
    for (key, value) in [
        ("window", json!(0)),
        ("window", json!(-1)),
        ("x", json!(-1)),
        ("x", json!(1.5)),
        ("y", json!(i64::MAX)),
        ("y", json!("20")),
    ] {
        let mut bad = valid.clone();
        bad[key] = value;
        assert!(ReturnTarget::parse(&bad).is_err());
    }
    assert!(ReturnTarget::parse(&json!({})).is_err());
}

#[test]
fn humanize_preserves_offsets_and_stays_inside_small_square_targets() {
    use chesspilot_runtime::desktop::input::offset_point;
    let center = Point { x: 50., y: 50. };
    for (size, limit, bound) in [
        (80., 16., 16.),
        (40., 16., 8.),
        (20., 16., 4.),
        (80., 8., 8.),
        (4., 16., 0.88),
    ] {
        assert_eq!(
            offset_point(center, size, limit, [0., 1.]).unwrap(),
            Point {
                x: 50. - bound,
                y: 50. + bound
            }
        );
        assert_eq!(
            offset_point(center, size, limit, [0.5, 0.5]).unwrap(),
            center
        );
        let sampled = offset_point(center, size, limit, [0.25, 0.75]).unwrap();
        assert!((sampled.x - center.x).abs() <= bound && (sampled.y - center.y).abs() <= bound);
    }
    assert!(offset_point(center, 80., 16., [f64::NAN, 0.]).is_err());
    assert!(offset_point(center, 0., 16., [0., 0.]).is_err());
    for _ in 0..100 {
        assert!((0. ..1.).contains(&chesspilot_runtime::desktop::input::random_unit()));
    }
}

#[test]
fn capture_points_keep_origin_and_ties_even_rounding() {
    let source = CaptureBounds {
        x: -1920,
        y: -100,
        width: 1920,
        height: 1080,
    };
    let center = BoardGeometry::new(100.5, 50., 80.5)
        .unwrap()
        .center(4, 7)
        .unwrap();
    let mapped = source.input_point(center).unwrap();
    assert_eq!(
        mapped,
        Point {
            x: -1457.5,
            y: 553.5
        }
    );
    assert_eq!(
        PixelPoint::try_from(mapped).unwrap(),
        PixelPoint { x: -1458, y: 554 }
    );
    for point in [
        Point { x: -0.1, y: 0. },
        Point { x: 1920., y: 0. },
        Point { x: 0., y: 1080. },
        Point { x: f64::NAN, y: 0. },
    ] {
        assert!(source.input_point(point).is_err());
    }
    assert!(PixelPoint::try_from(Point {
        x: i32::MAX as f64 + 1.,
        y: 0.
    })
    .is_err());
}
struct Source {
    calls: usize,
}
impl Capture for Source {
    fn capture(&mut self) -> Result<CapturedFrame, String> {
        self.calls += 1;
        Ok(CapturedFrame::new(
            RgbFrame::new(800, 800, vec![0; 800 * 800 * 3])?,
            -1000,
            200,
        ))
    }
}
struct Model;
impl Predictor for Model {
    fn predict(&mut self, _: &RgbFrame) -> Result<Vec<Detection>, String> {
        Ok([
            (0., 0., 800., 800., 12),
            (410., 10., 80., 80., 5),
            (410., 710., 80., 80., 11),
        ]
        .into_iter()
        .map(|(x, y, width, height, class_id)| Detection {
            x,
            y,
            width,
            height,
            class_id,
            confidence: 0.95,
        })
        .collect())
    }
}
#[test]
fn observation_uses_one_capture_and_keeps_model_and_desktop_spaces_separate() {
    let mut source = Source { calls: 0 };
    let mut reader = BoardReader::new(Model);
    for (color, expected) in [
        (Color::White, "4k3/8/8/8/8/8/8/4K3 w - - 0 1"),
        (Color::Black, "3K4/8/8/8/8/8/8/3k4 b - - 0 1"),
    ] {
        let observation =
            observe(&mut source, &mut reader, color, &AtomicBool::new(false)).unwrap();
        assert_eq!(observation.board.fen, expected);
        assert_eq!(observation.inference_count, 1);
        assert_eq!(observation.board.geometry.x, 0.);
        assert_eq!(
            observation
                .source
                .input_point(observation.board.geometry.center(4, 7).unwrap())
                .unwrap(),
            Point { x: -550., y: 950. }
        );
        assert!(observation.captured_at.elapsed() < Duration::from_secs(1));
    }
    assert_eq!(source.calls, 2);
    assert!(observe(
        &mut source,
        &mut reader,
        Color::White,
        &AtomicBool::new(true)
    )
    .is_err());
    assert_eq!(source.calls, 2);
}
#[derive(Debug, Clone, PartialEq, Eq)]
enum Event {
    Move(PixelPoint),
    Button(bool),
    Wait(u64),
}
struct Recording<'a> {
    events: Vec<Event>,
    fail_at: Option<usize>,
    stop_at: Option<usize>,
    cancelled: &'a AtomicBool,
}
impl Recording<'_> {
    fn record(&mut self, event: Event) -> Result<(), String> {
        let index = self.events.len();
        self.events.push(event);
        if self.stop_at == Some(index) {
            self.cancelled.store(true, Ordering::Release);
        }
        if self.fail_at == Some(index) {
            Err("injected OS failure".into())
        } else {
            Ok(())
        }
    }
}
impl Pointer for Recording<'_> {
    fn move_to(&mut self, point: PixelPoint) -> Result<(), String> {
        self.record(Event::Move(point))
    }
    fn left_button(&mut self, down: bool) -> Result<(), String> {
        self.record(Event::Button(down))
    }
    fn wait(&mut self, duration: Duration) -> Duration {
        self.record(Event::Wait(duration.as_millis() as u64))
            .unwrap();
        duration
    }
}
fn points() -> (Point, Point) {
    (Point { x: 10.5, y: 20.5 }, Point { x: 80.5, y: 90.5 })
}
#[test]
fn roblox_timer_oversleep_counts_toward_the_requested_gesture_delay() {
    struct SlowTimer {
        waits: usize,
        buttons: Vec<bool>,
    }
    impl Pointer for SlowTimer {
        fn move_to(&mut self, _: PixelPoint) -> Result<(), String> {
            Ok(())
        }
        fn left_button(&mut self, down: bool) -> Result<(), String> {
            self.buttons.push(down);
            Ok(())
        }
        fn wait(&mut self, _: Duration) -> Duration {
            self.waits += 1;
            Duration::from_millis(25)
        }
    }
    let mut pointer = SlowTimer {
        waits: 0,
        buttons: Vec::new(),
    };
    let (start, end) = points();
    windows_glide_move(
        &mut pointer,
        start,
        end,
        MoveMode::Click,
        &AtomicBool::new(false),
    )
    .unwrap();
    // Each 25 ms wake covers 25 ms: 45+50+80+(8 glide steps x 8)+45+50 ms take
    // 2+2+4+8+2+2 wakes, not 70 five-millisecond slices.
    assert_eq!(
        pointer.waits, 20,
        "A late wake must not repeat the remaining 5 ms slices"
    );
    assert_eq!(pointer.buttons, [true, false, true, false]);
}
#[test]
fn roblox_drag_and_click_preserve_gesture_order_and_timing() {
    for mode in [MoveMode::Drag, MoveMode::Click] {
        let cancelled = AtomicBool::new(false);
        let mut pointer = Recording {
            events: vec![],
            fail_at: None,
            stop_at: None,
            cancelled: &cancelled,
        };
        let (start, end) = points();
        windows_glide_move(&mut pointer, start, end, mode, &cancelled).unwrap();
        let physical: Vec<_> = pointer
            .events
            .iter()
            .filter(|e| !matches!(e, Event::Wait(_)))
            .cloned()
            .collect();
        // The glide is eased: short steps near both ends, longer ones in the middle.
        let glide = windows_glide_path(start, end).unwrap();
        assert_eq!(glide.len(), 8);
        assert_eq!(glide.last(), Some(&PixelPoint { x: 80, y: 90 }));
        let expected = if mode == MoveMode::Drag {
            let mut events = vec![
                Event::Move(PixelPoint { x: 10, y: 20 }),
                Event::Button(true),
            ];
            events.extend(glide.iter().map(|&point| Event::Move(point)));
            events.push(Event::Button(false));
            events
        } else {
            let mut events = vec![
                Event::Move(PixelPoint { x: 10, y: 20 }),
                Event::Button(true),
                Event::Button(false),
            ];
            events.extend(glide.iter().map(|&point| Event::Move(point)));
            events.extend([Event::Button(true), Event::Button(false)]);
            events
        };
        assert_eq!(physical, expected);
        let elapsed: u64 = pointer
            .events
            .iter()
            .map(|e| if let Event::Wait(ms) = e { *ms } else { 0 })
            .sum();
        assert_eq!(elapsed, if mode == MoveMode::Drag { 159 } else { 334 });
        // Games read input once per frame: no press may follow a pointer move at once,
        // and no click may be released within one 16 ms frame.
        let waited_before = |index: usize| -> u64 {
            pointer.events[..index]
                .iter()
                .rev()
                .take_while(|e| matches!(e, Event::Wait(_)))
                .map(|e| if let Event::Wait(ms) = e { *ms } else { 0 })
                .sum()
        };
        for (index, event) in pointer.events.iter().enumerate() {
            match event {
                Event::Button(true) => assert!(waited_before(index) >= 45, "{mode:?} press"),
                Event::Button(false) => assert!(waited_before(index) >= 30, "{mode:?} release"),
                _ => {}
            }
        }
    }
}
#[test]
fn roblox_glides_onto_the_first_square_from_where_the_pointer_is() {
    // Roblox drops clicks on a square the pointer jumped onto (issue #25).
    struct FromAfar {
        at: PixelPoint,
        moves: Vec<PixelPoint>,
        presses: Vec<(PixelPoint, bool)>,
    }
    impl Pointer for FromAfar {
        fn move_to(&mut self, point: PixelPoint) -> Result<(), String> {
            self.moves.push(point);
            self.at = point;
            // A point between two monitors is clipped; the glide must carry on.
            if (250..=350).contains(&point.x) {
                Err("Pointer position was clipped or changed".into())
            } else {
                Ok(())
            }
        }
        fn left_button(&mut self, down: bool) -> Result<(), String> {
            self.presses.push((self.at, down));
            Ok(())
        }
        fn position(&mut self) -> Option<PixelPoint> {
            Some(self.at)
        }
        fn wait(&mut self, duration: Duration) -> Duration {
            duration
        }
    }
    let (start, end) = points();
    for tap in [false, true] {
        let mut pointer = FromAfar {
            at: PixelPoint { x: 500, y: 20 },
            moves: vec![],
            presses: vec![],
        };
        let cancelled = AtomicBool::new(false);
        if tap {
            windows_glide_tap(&mut pointer, start, &cancelled).unwrap();
        } else {
            windows_glide_move(&mut pointer, start, end, MoveMode::Click, &cancelled).unwrap();
        }
        let first = PixelPoint { x: 10, y: 20 };
        let arrival = pointer.moves.iter().position(|p| *p == first).unwrap();
        assert!(arrival >= 7, "glided in through {arrival} points");
        assert!(pointer.moves[..arrival]
            .windows(2)
            .all(|pair| pair[1].x < pair[0].x));
        assert_eq!(pointer.presses[0], (first, true));
    }
}
#[test]
fn roblox_cancellation_or_failure_never_replays_and_always_attempts_button_release() {
    for mode in [MoveMode::Drag, MoveMode::Click] {
        for stopped in [false, true] {
            for index in 0..260 {
                let cancelled = AtomicBool::new(false);
                let mut pointer = Recording {
                    events: vec![],
                    fail_at: None,
                    stop_at: None,
                    cancelled: &cancelled,
                };
                // Inject OS failure only at physical events; cancellation can happen at any wait.
                let (start, end) = points();
                windows_glide_move(&mut pointer, start, end, mode, &cancelled).unwrap();
                if index >= pointer.events.len() {
                    continue;
                }
                if !stopped && matches!(pointer.events[index], Event::Wait(_)) {
                    continue;
                }
                pointer.events.clear();
                if stopped {
                    pointer.stop_at = Some(index);
                } else {
                    pointer.fail_at = Some(index);
                }
                let result = windows_glide_move(&mut pointer, start, end, mode, &cancelled);
                if stopped
                    && index == pointer.events.len() - 1
                    && pointer.events[index] == Event::Button(false)
                {
                    assert!(matches!(result, Err(InputError::Cancelled { .. })));
                } else {
                    assert!(result.is_err(), "mode {mode:?}, index {index}");
                }
                if pointer.events.contains(&Event::Button(true)) {
                    assert_eq!(
                        pointer
                            .events
                            .iter()
                            .rev()
                            .find(|e| matches!(e, Event::Button(_))),
                        Some(&Event::Button(false))
                    );
                }
                assert!(
                    pointer.events.len() <= index + 3,
                    "No replay after a failure"
                );
                if !stopped && index == 0 {
                    assert!(matches!(result, Err(InputError::NotDispatched(_))));
                }
                if !stopped && index > 0 {
                    assert!(matches!(result, Err(InputError::Uncertain(_))));
                }
            }
        }
    }
}

#[test]
fn roblox_invalid_or_already_cancelled_input_sends_no_events() {
    for cancelled in [false, true] {
        let flag = AtomicBool::new(cancelled);
        let mut pointer = Recording {
            events: vec![],
            fail_at: None,
            stop_at: None,
            cancelled: &flag,
        };
        let (mut start, end) = points();
        if !cancelled {
            start.x = f64::NAN;
        }
        let result = windows_glide_move(&mut pointer, start, end, MoveMode::Drag, &flag);
        assert!(result.is_err());
        assert!(pointer.events.is_empty());
    }
}

#[test]
fn roblox_promotion_tap_glides_in_then_holds_and_releases_on_cancellation() {
    // Index 14 is a wait inside the hold: move, ten 5 ms settle waits, press, ...
    for stop_at in [None, Some(14)] {
        let flag = AtomicBool::new(false);
        let mut pointer = Recording {
            events: vec![],
            fail_at: None,
            stop_at,
            cancelled: &flag,
        };
        let result = windows_glide_tap(&mut pointer, Point { x: 10., y: 20. }, &flag);
        if stop_at.is_some() {
            assert!(matches!(
                result,
                Err(InputError::Cancelled { dispatched: true })
            ));
        } else {
            result.unwrap();
            assert_eq!(
                pointer
                    .events
                    .iter()
                    .filter(|e| matches!(e, Event::Wait(5)))
                    .count(),
                19,
                "45 ms settle before the press, then a 50 ms hold"
            );
        }
        assert_eq!(
            pointer
                .events
                .iter()
                .filter(|e| **e == Event::Button(true))
                .count(),
            1
        );
        assert_eq!(pointer.events.last(), Some(&Event::Button(false)));
    }
}

#[test]
fn mac_drag_and_click_preserve_gesture_order_and_smooth_drag_steps() {
    for mode in [MoveMode::Drag, MoveMode::Click] {
        let cancelled = AtomicBool::new(false);
        let mut pointer = Recording {
            events: vec![],
            fail_at: None,
            stop_at: None,
            cancelled: &cancelled,
        };
        let (start, end) = points();
        mac_move(&mut pointer, start, end, mode, &cancelled).unwrap();
        let physical: Vec<_> = pointer
            .events
            .iter()
            .filter(|e| !matches!(e, Event::Wait(_)))
            .cloned()
            .collect();
        if mode == MoveMode::Drag {
            assert_eq!(
                physical.first(),
                Some(&Event::Move(PixelPoint { x: 10, y: 20 }))
            );
            assert_eq!(physical.get(1), Some(&Event::Button(true)));
            assert_eq!(
                physical.get(physical.len() - 2),
                Some(&Event::Move(PixelPoint { x: 80, y: 90 }))
            );
            assert_eq!(physical.last(), Some(&Event::Button(false)));
            // Initial move + 12 drag steps.
            let moves: Vec<_> = physical
                .iter()
                .filter_map(|e| match e {
                    Event::Move(p) => Some(*p),
                    _ => None,
                })
                .collect();
            assert_eq!(moves.len(), 13);
            assert!(moves.windows(2).all(|w| w[0] != w[1]));
        } else {
            assert_eq!(
                physical,
                vec![
                    Event::Move(PixelPoint { x: 10, y: 20 }),
                    Event::Button(true),
                    Event::Button(false),
                    Event::Move(PixelPoint { x: 80, y: 90 }),
                    Event::Button(true),
                    Event::Button(false),
                ]
            );
        }
    }
}

#[test]
fn mac_tap_and_cancelled_drag_always_release_held_button() {
    let flag = AtomicBool::new(false);
    let mut tap_pointer = Recording {
        events: vec![],
        fail_at: None,
        stop_at: None,
        cancelled: &flag,
    };
    mac_tap(&mut tap_pointer, Point { x: 10., y: 20. }, &flag).unwrap();
    let physical: Vec<_> = tap_pointer
        .events
        .iter()
        .filter(|e| !matches!(e, Event::Wait(_)))
        .cloned()
        .collect();
    assert_eq!(
        physical,
        vec![
            Event::Move(PixelPoint { x: 10, y: 20 }),
            Event::Button(true),
            Event::Button(false),
        ]
    );

    let (start, end) = points();
    let cancelled = AtomicBool::new(false);
    let mut drag_pointer = Recording {
        events: vec![],
        fail_at: None,
        stop_at: Some(15),
        cancelled: &cancelled,
    };
    let result = mac_move(&mut drag_pointer, start, end, MoveMode::Drag, &cancelled);
    assert!(matches!(
        result,
        Err(InputError::Cancelled { dispatched: true })
    ));
    assert_eq!(
        drag_pointer
            .events
            .iter()
            .rev()
            .find(|e| matches!(e, Event::Button(_))),
        Some(&Event::Button(false))
    );
}

#[cfg(windows)]
#[test]
fn windows_absolute_coordinates_map_back_to_the_same_pixel() {
    use chesspilot_runtime::desktop::windows::absolute_coordinate;
    // Windows maps an absolute unit u back to origin + u * (size - 1) / 65535 (rounded).
    for (origin, size) in [(0, 1920), (-1920, 3840), (0, 2560), (-1280, 4480), (0, 7)] {
        for pixel in origin..origin + size {
            let unit = absolute_coordinate(pixel, origin, size).unwrap();
            assert!((0..=65535).contains(&unit));
            let back = origin as f64 + unit as f64 * (size - 1) as f64 / 65535.0;
            assert_eq!(back.round() as i32, pixel, "origin {origin}, size {size}");
        }
        assert_eq!(absolute_coordinate(origin - 1, origin, size), None);
        assert_eq!(absolute_coordinate(origin + size, origin, size), None);
    }
}

#[test]
fn roblox_never_presses_after_the_mouse_was_moved_and_drops_drags_on_target() {
    // The user moves the mouse during the pause before a press: nothing is clicked.
    struct Nudged {
        buttons: Vec<bool>,
        moves: Vec<PixelPoint>,
        moved_at: usize,
        checks: usize,
    }
    impl Pointer for Nudged {
        fn move_to(&mut self, point: PixelPoint) -> Result<(), String> {
            self.moves.push(point);
            Ok(())
        }
        fn left_button(&mut self, down: bool) -> Result<(), String> {
            self.buttons.push(down);
            Ok(())
        }
        fn still_at(&mut self, _: PixelPoint) -> Result<bool, String> {
            self.checks += 1;
            Ok(self.checks != self.moved_at)
        }
        fn wait(&mut self, duration: Duration) -> Duration {
            duration
        }
    }
    let (start, end) = points();
    for mode in [MoveMode::Drag, MoveMode::Click] {
        let mut pointer = Nudged {
            buttons: vec![],
            moves: vec![],
            moved_at: 1,
            checks: 0,
        };
        let result = windows_glide_move(&mut pointer, start, end, mode, &AtomicBool::new(false));
        assert!(
            matches!(result, Err(InputError::NotDispatched(_))),
            "{mode:?}"
        );
        assert!(
            pointer.buttons.is_empty(),
            "{mode:?}: clicked after the mouse moved"
        );
    }
    // Moved before the second click: the first click happened, the second never does.
    let mut pointer = Nudged {
        buttons: vec![],
        moves: vec![],
        moved_at: 2,
        checks: 0,
    };
    let result = windows_glide_move(
        &mut pointer,
        start,
        end,
        MoveMode::Click,
        &AtomicBool::new(false),
    );
    assert!(matches!(result, Err(InputError::Uncertain(_))));
    assert_eq!(pointer.buttons, [true, false]);
    // Moved before a drag's release: the pointer goes back to the target, then releases.
    let mut pointer = Nudged {
        buttons: vec![],
        moves: vec![],
        moved_at: 2,
        checks: 0,
    };
    windows_glide_move(
        &mut pointer,
        start,
        end,
        MoveMode::Drag,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(pointer.buttons, [true, false]);
    let tail = &pointer.moves[pointer.moves.len() - 2..];
    assert_eq!(tail, [PixelPoint { x: 80, y: 90 }; 2]);
}
#[test]
fn fast_timer_oversleep_counts_toward_the_requested_gesture_delay() {
    struct SlowTimer {
        waits: usize,
        buttons: Vec<bool>,
    }
    impl Pointer for SlowTimer {
        fn move_to(&mut self, _: PixelPoint) -> Result<(), String> {
            Ok(())
        }
        fn left_button(&mut self, down: bool) -> Result<(), String> {
            self.buttons.push(down);
            Ok(())
        }
        fn wait(&mut self, _: Duration) -> Duration {
            self.waits += 1;
            Duration::from_millis(25)
        }
    }
    let mut pointer = SlowTimer {
        waits: 0,
        buttons: Vec::new(),
    };
    let (start, end) = points();
    windows_move(
        &mut pointer,
        start,
        end,
        MoveMode::Click,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(
        pointer.waits, 2,
        "A late wake must not repeat the remaining 5 ms slices"
    );
    assert_eq!(pointer.buttons, [true, false, true, false]);
}
#[test]
fn fast_drag_and_click_preserve_gesture_order_and_timing() {
    for mode in [MoveMode::Drag, MoveMode::Click] {
        let cancelled = AtomicBool::new(false);
        let mut pointer = Recording {
            events: vec![],
            fail_at: None,
            stop_at: None,
            cancelled: &cancelled,
        };
        let (start, end) = points();
        windows_move(&mut pointer, start, end, mode, &cancelled).unwrap();
        let physical: Vec<_> = pointer
            .events
            .iter()
            .filter(|e| !matches!(e, Event::Wait(_)))
            .cloned()
            .collect();
        let expected = if mode == MoveMode::Drag {
            vec![
                Event::Move(PixelPoint { x: 10, y: 20 }),
                Event::Button(true),
                Event::Move(PixelPoint { x: 46, y: 56 }),
                Event::Move(PixelPoint { x: 80, y: 90 }),
                Event::Button(false),
            ]
        } else {
            vec![
                Event::Move(PixelPoint { x: 10, y: 20 }),
                Event::Button(true),
                Event::Button(false),
                Event::Move(PixelPoint { x: 80, y: 90 }),
                Event::Button(true),
                Event::Button(false),
            ]
        };
        assert_eq!(physical, expected);
        let elapsed: u64 = pointer
            .events
            .iter()
            .map(|e| if let Event::Wait(ms) = e { *ms } else { 0 })
            .sum();
        assert_eq!(elapsed, if mode == MoveMode::Drag { 100 } else { 40 });
    }
}
#[test]
fn fast_cancellation_or_failure_never_replays_and_always_attempts_button_release() {
    for mode in [MoveMode::Drag, MoveMode::Click] {
        for stopped in [false, true] {
            for index in 0..30 {
                let cancelled = AtomicBool::new(false);
                let mut pointer = Recording {
                    events: vec![],
                    fail_at: None,
                    stop_at: None,
                    cancelled: &cancelled,
                };
                // Inject OS failure only at physical events; cancellation can happen at any wait.
                let (start, end) = points();
                windows_move(&mut pointer, start, end, mode, &cancelled).unwrap();
                if index >= pointer.events.len() {
                    continue;
                }
                if !stopped && matches!(pointer.events[index], Event::Wait(_)) {
                    continue;
                }
                pointer.events.clear();
                if stopped {
                    pointer.stop_at = Some(index);
                } else {
                    pointer.fail_at = Some(index);
                }
                let result = windows_move(&mut pointer, start, end, mode, &cancelled);
                if stopped
                    && index == pointer.events.len() - 1
                    && pointer.events[index] == Event::Button(false)
                {
                    assert!(matches!(result, Err(InputError::Cancelled { .. })));
                } else {
                    assert!(result.is_err(), "mode {mode:?}, index {index}");
                }
                if pointer.events.contains(&Event::Button(true)) {
                    assert_eq!(
                        pointer
                            .events
                            .iter()
                            .rev()
                            .find(|e| matches!(e, Event::Button(_))),
                        Some(&Event::Button(false))
                    );
                }
                assert!(
                    pointer.events.len() <= index + 3,
                    "No replay after a failure"
                );
                if !stopped && index == 0 {
                    assert!(matches!(result, Err(InputError::NotDispatched(_))));
                }
                if !stopped && index > 0 {
                    assert!(matches!(result, Err(InputError::Uncertain(_))));
                }
            }
        }
    }
}

#[test]
fn fast_invalid_or_already_cancelled_input_sends_no_events() {
    for cancelled in [false, true] {
        let flag = AtomicBool::new(cancelled);
        let mut pointer = Recording {
            events: vec![],
            fail_at: None,
            stop_at: None,
            cancelled: &flag,
        };
        let (mut start, end) = points();
        if !cancelled {
            start.x = f64::NAN;
        }
        let result = windows_move(&mut pointer, start, end, MoveMode::Drag, &flag);
        assert!(result.is_err());
        assert!(pointer.events.is_empty());
    }
}

#[test]
fn fast_promotion_tap_uses_fifty_milliseconds_and_releases_on_cancellation() {
    for stop_at in [None, Some(3)] {
        let flag = AtomicBool::new(false);
        let mut pointer = Recording {
            events: vec![],
            fail_at: None,
            stop_at,
            cancelled: &flag,
        };
        let result = windows_tap(&mut pointer, Point { x: 10., y: 20. }, &flag);
        if stop_at.is_some() {
            assert!(matches!(
                result,
                Err(InputError::Cancelled { dispatched: true })
            ));
        } else {
            result.unwrap();
            assert_eq!(
                pointer
                    .events
                    .iter()
                    .filter(|e| matches!(e, Event::Wait(5)))
                    .count(),
                10
            );
        }
        assert_eq!(
            pointer
                .events
                .iter()
                .filter(|e| **e == Event::Button(true))
                .count(),
            1
        );
        assert_eq!(pointer.events.last(), Some(&Event::Button(false)));
    }
}
