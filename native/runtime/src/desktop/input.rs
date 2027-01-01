//! Desktop gesture sequencing; OS delivery is not board verification.
use chesspilot_core::{board::Point, config::MoveMode};
use std::{
    collections::hash_map::RandomState,
    fmt,
    hash::BuildHasher,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    thread,
    time::Duration,
};

pub fn random_unit() -> f64 {
    thread_local! { static RANDOM: RandomState = RandomState::new(); }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    RANDOM.with(|random| {
        (random.hash_one(NEXT.fetch_add(1, Ordering::Relaxed)) >> 11) as f64 / (1u64 << 53) as f64
    })
}

/// Symmetric uniform offsets, bounded further for tiny squares/menu choices.
pub fn offset_point(
    point: Point,
    square_size: f64,
    limit: f64,
    sample: [f64; 2],
) -> Result<Point, String> {
    if !point.x.is_finite()
        || !point.y.is_finite()
        || !square_size.is_finite()
        || square_size <= 0.
        || !limit.is_finite()
        || limit < 0.
        || sample
            .iter()
            .any(|n| !n.is_finite() || !(0. ..=1.).contains(n))
    {
        return Err("Invalid humanized pointer coordinates".into());
    }
    let bound = (square_size * 0.22)
        .floor()
        .max(2.)
        .min(limit)
        .min(square_size * 0.22);
    Ok(Point {
        x: point.x + (sample[0] * 2. - 1.) * bound,
        y: point.y + (sample[1] * 2. - 1.) * bound,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputError {
    NotDispatched(String),
    Uncertain(String),
    Cancelled { dispatched: bool },
}
impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotDispatched(message) => write!(f, "Input not dispatched: {message}"),
            Self::Uncertain(message) => write!(f, "Input delivery uncertain: {message}"),
            Self::Cancelled { dispatched } => write!(f, "Input stopped (dispatched: {dispatched})"),
        }
    }
}
impl std::error::Error for InputError {}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PixelPoint {
    pub x: i32,
    pub y: i32,
}
impl From<PixelPoint> for Point {
    fn from(value: PixelPoint) -> Self {
        Point {
            x: f64::from(value.x),
            y: f64::from(value.y),
        }
    }
}
impl TryFrom<Point> for PixelPoint {
    type Error = String;
    fn try_from(value: Point) -> Result<Self, String> {
        let x = value.x.round_ties_even();
        let y = value.y.round_ties_even();
        if !x.is_finite()
            || !y.is_finite()
            || x < i32::MIN as f64
            || x > i32::MAX as f64
            || y < i32::MIN as f64
            || y > i32::MAX as f64
        {
            return Err("Pointer coordinates must be finite signed desktop pixels".into());
        }
        Ok(Self {
            x: x as i32,
            y: y as i32,
        })
    }
}
pub trait Pointer {
    fn move_to(&mut self, point: PixelPoint) -> Result<(), String>;
    fn left_button(&mut self, down: bool) -> Result<(), String>;
    /// Whether the pointer is still where this gesture put it (someone may have moved
    /// the mouse during a pause). Adapters that cannot read the pointer accept.
    fn still_at(&mut self, _point: PixelPoint) -> Result<bool, String> {
        Ok(true)
    }
    /// Where the pointer is now, if the adapter can read it.
    fn position(&mut self) -> Option<PixelPoint> {
        None
    }
    fn sequence_complete(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Account for late Windows wakeups instead of repeating already-elapsed slices.
    fn wait(&mut self, duration: Duration) -> Duration {
        let started = std::time::Instant::now();
        thread::sleep(duration);
        started.elapsed()
    }
}
struct Gesture<'a, P: Pointer> {
    pointer: &'a mut P,
    cancelled: &'a AtomicBool,
    held: bool,
    dispatched: bool,
}
impl<P: Pointer> Gesture<'_, P> {
    fn check(&self) -> Result<(), InputError> {
        if self.cancelled.load(Ordering::Acquire) {
            Err(InputError::Cancelled {
                dispatched: self.dispatched,
            })
        } else {
            Ok(())
        }
    }
    fn failure(&self, error: String) -> InputError {
        if self.dispatched {
            InputError::Uncertain(error)
        } else {
            InputError::NotDispatched(error)
        }
    }
    fn move_to(&mut self, point: PixelPoint) -> Result<(), InputError> {
        self.check()?;
        self.pointer.move_to(point).map_err(|e| self.failure(e))
    }
    /// Glide from wherever the pointer is onto `target`, as a hand would. Roblox takes a
    /// click only on a square the pointer has travelled onto: after a jump it dropped
    /// most clicks (issue #25). Points on the way are best effort (one between two
    /// monitors may be clipped); only the arrival is checked.
    fn approach(&mut self, target: PixelPoint) -> Result<(), InputError> {
        if let Some(from) = self.pointer.position().filter(|from| *from != target) {
            let path =
                windows_glide_path(from.into(), target.into()).map_err(|e| self.failure(e))?;
            for &point in &path[..path.len() - 1] {
                self.check()?;
                let _ = self.pointer.move_to(point);
                self.wait(WINDOWS_GLIDE_STEP_MS)?;
            }
        }
        self.move_to(target)
    }
    /// Press only if the pointer has not been moved off `point` during a pause.
    fn press_at(&mut self, point: PixelPoint) -> Result<(), InputError> {
        self.check()?;
        match self.pointer.still_at(point) {
            Ok(true) => self.button(true),
            Ok(false) => Err(self.failure(
                "The mouse was moved during the move, so ChessPilot did not click".into(),
            )),
            Err(error) => Err(self.failure(error)),
        }
    }
    /// Put the pointer back on `point` if it was moved, so a drag drops where intended.
    fn return_to(&mut self, point: PixelPoint) -> Result<(), InputError> {
        self.check()?;
        match self.pointer.still_at(point) {
            Ok(true) => Ok(()),
            Ok(false) => self.move_to(point),
            Err(error) => Err(self.failure(error)),
        }
    }
    fn button(&mut self, down: bool) -> Result<(), InputError> {
        self.check()?;
        // A failed API call can leave delivery unknown; always attempt cleanup after a press.
        if down {
            self.held = true;
            self.dispatched = true;
        }
        self.pointer
            .left_button(down)
            .map_err(|e| self.failure(e))?;
        self.held = down;
        if !down {
            self.pointer
                .sequence_complete()
                .map_err(|e| self.failure(e))?;
        }
        Ok(())
    }
    fn wait(&mut self, milliseconds: u64) -> Result<(), InputError> {
        self.wait_for(Duration::from_millis(milliseconds))
    }
    fn wait_for(&mut self, mut duration: Duration) -> Result<(), InputError> {
        while !duration.is_zero() {
            self.check()?;
            let slice = duration.min(Duration::from_millis(5));
            let elapsed = self.pointer.wait(slice);
            duration = duration.saturating_sub(elapsed.max(slice));
        }
        self.check()
    }
    fn release(&mut self) -> Result<(), InputError> {
        if self.held {
            self.pointer
                .left_button(false)
                .map_err(|e| self.failure(e))?;
            self.held = false;
            self.pointer
                .sequence_complete()
                .map_err(|e| self.failure(e))?;
        }
        Ok(())
    }
}

pub fn wayland_move(
    pointer: &mut impl Pointer,
    start: Point,
    end: Point,
    mode: MoveMode,
    cancelled: &AtomicBool,
) -> Result<(), InputError> {
    let first = PixelPoint::try_from(start).map_err(InputError::NotDispatched)?;
    let last = PixelPoint::try_from(end).map_err(InputError::NotDispatched)?;
    let mut gesture = Gesture {
        pointer,
        cancelled,
        held: false,
        dispatched: false,
    };
    let result = (|| {
        gesture.move_to(first)?;
        gesture.button(true)?;
        if mode == MoveMode::Drag {
            for step in 1..=20 {
                let x = first.x as f64 + (last.x as f64 - first.x as f64) * step as f64 / 20.;
                let y = first.y as f64 + (last.y as f64 - first.y as f64) * step as f64 / 20.;
                gesture.move_to(PixelPoint {
                    x: x as i32,
                    y: y as i32,
                })?;
                gesture.wait_for(Duration::from_micros(50))?;
            }
            gesture.button(false)?;
        } else {
            gesture.button(false)?;
            gesture.wait(20)?;
            gesture.move_to(last)?;
            gesture.button(true)?;
            gesture.button(false)?;
            gesture.wait(20)?;
        }
        gesture.check()
    })();
    gesture.release()?;
    result
}
pub fn x11_move(
    pointer: &mut impl Pointer,
    start: Point,
    end: Point,
    mode: MoveMode,
    cancelled: &AtomicBool,
) -> Result<(), InputError> {
    let first = PixelPoint::try_from(start).map_err(InputError::NotDispatched)?;
    let last = PixelPoint::try_from(end).map_err(InputError::NotDispatched)?;
    let mut gesture = Gesture {
        pointer,
        cancelled,
        held: false,
        dispatched: false,
    };
    let result = (|| {
        gesture.move_to(first)?;
        gesture.button(true)?;
        if mode == MoveMode::Drag {
            gesture.wait(100)?;
            gesture.move_to(last)?;
            gesture.wait(100)?;
            gesture.button(false)?;
            gesture.wait(100)?;
        } else {
            gesture.button(false)?;
            gesture.wait(120)?;
            gesture.move_to(last)?;
            gesture.button(true)?;
            gesture.button(false)?;
            gesture.wait(120)?;
        }
        gesture.check()
    })();
    gesture.release()?;
    result
}
pub fn linux_tap(
    pointer: &mut impl Pointer,
    point: Point,
    cancelled: &AtomicBool,
) -> Result<(), InputError> {
    let point = PixelPoint::try_from(point).map_err(InputError::NotDispatched)?;
    let mut gesture = Gesture {
        pointer,
        cancelled,
        held: false,
        dispatched: false,
    };
    let result = (|| {
        gesture.move_to(point)?;
        gesture.button(true)?;
        gesture.button(false)?;
        gesture.check()
    })();
    gesture.release()?;
    result
}
impl<P: Pointer> Drop for Gesture<'_, P> {
    fn drop(&mut self) {
        let _ = self.release();
    }
}
/// Windows: press the moment the pointer lands and keep moves short. Browsers and most
/// apps take this at full speed; Roblox does not, see [`windows_glide_move`].
pub fn windows_move(
    pointer: &mut impl Pointer,
    start: Point,
    end: Point,
    mode: MoveMode,
    cancelled: &AtomicBool,
) -> Result<(), InputError> {
    let started = std::time::Instant::now();
    let first = PixelPoint::try_from(start).map_err(InputError::NotDispatched)?;
    let last = PixelPoint::try_from(end).map_err(InputError::NotDispatched)?;
    let middle = PixelPoint::try_from(Point {
        x: (start.x + end.x) / 2.0,
        y: (start.y + end.y) / 2.0,
    })
    .map_err(InputError::NotDispatched)?;
    let mut gesture = Gesture {
        pointer,
        cancelled,
        held: false,
        dispatched: false,
    };
    let result = (|| {
        gesture.move_to(first)?;
        gesture.button(true)?;
        match mode {
            MoveMode::Drag => {
                gesture.wait(40)?;
                gesture.move_to(middle)?;
                gesture.wait(20)?;
                gesture.move_to(last)?;
                gesture.wait(40)?;
                gesture.button(false)?;
            }
            MoveMode::Click => {
                gesture.wait(20)?;
                gesture.button(false)?;
                gesture.move_to(last)?;
                gesture.button(true)?;
                gesture.wait(20)?;
                gesture.button(false)?;
            }
        }
        gesture.check()
    })();
    // Cleanup failure is more serious than the original error: a button may remain held.
    gesture.release()?;
    log::debug!(target:"input", "{mode:?} gesture completed in {:?}: {}", started.elapsed(),
        if result.is_ok() { "delivered" } else { "stopped or failed" });
    result
}

pub fn windows_tap(
    pointer: &mut impl Pointer,
    point: Point,
    cancelled: &AtomicBool,
) -> Result<(), InputError> {
    let point = PixelPoint::try_from(point).map_err(InputError::NotDispatched)?;
    let mut gesture = Gesture {
        pointer,
        cancelled,
        held: false,
        dispatched: false,
    };
    let result = (|| {
        gesture.move_to(point)?;
        gesture.button(true)?;
        gesture.wait(50)?;
        gesture.button(false)?;
        gesture.check()
    })();
    gesture.release()?;
    result
}

/// Windows, for Roblox: games draw and read input once per frame (about 16 ms at 60 fps). A press
/// sent in the same instant the pointer lands, or released within one frame, can be
/// missed (Roblox, issue #25), so each press waits a few frames after the pointer
/// arrives, and the pointer glides onto every square it presses instead of jumping.
/// Measured on a Roblox board: 8 glide points, a 40 ms pause and a 50 ms press took 24
/// clicks out of 24; 6 points took 19 of 24 and 4 points half. Keep these as short as
/// that allows: every millisecond here is paid on every move.
pub const WINDOWS_SETTLE_MS: u64 = 45;
pub const WINDOWS_HOLD_MS: u64 = 50;
pub const WINDOWS_CLICK_GAP_MS: u64 = 80;
/// Pause between glide points: about one frame on a 120 Hz display.
pub const WINDOWS_GLIDE_STEP_MS: u64 = 8;
const WINDOWS_GLIDE_POINTS: usize = 8;
/// Points from `start` (excluded) to `end` (included) for a short pointer glide (about
/// 64 ms), eased in and out so it starts and stops softly.
pub fn windows_glide_path(start: Point, end: Point) -> Result<Vec<PixelPoint>, String> {
    let first = PixelPoint::try_from(start)?;
    let steps = WINDOWS_GLIDE_POINTS;
    let mut path = Vec::with_capacity(steps);
    for step in 1..steps {
        let t = step as f64 / steps as f64;
        let eased = t * t * (3.0 - 2.0 * t);
        path.push(PixelPoint::try_from(Point {
            x: start.x + (end.x - start.x) * eased,
            y: start.y + (end.y - start.y) * eased,
        })?);
    }
    path.push(PixelPoint::try_from(end)?);
    path.dedup();
    path.retain(|point| *point != first);
    if path.is_empty() {
        path.push(first);
    }
    Ok(path)
}
pub fn windows_glide_move(
    pointer: &mut impl Pointer,
    start: Point,
    end: Point,
    mode: MoveMode,
    cancelled: &AtomicBool,
) -> Result<(), InputError> {
    let started = std::time::Instant::now();
    let first = PixelPoint::try_from(start).map_err(InputError::NotDispatched)?;
    let last = PixelPoint::try_from(end).map_err(InputError::NotDispatched)?;
    let path = windows_glide_path(start, end).map_err(InputError::NotDispatched)?;
    let mut gesture = Gesture {
        pointer,
        cancelled,
        held: false,
        dispatched: false,
    };
    let result = (|| {
        gesture.approach(first)?;
        gesture.wait(WINDOWS_SETTLE_MS)?;
        gesture.press_at(first)?;
        match mode {
            MoveMode::Drag => {
                gesture.wait(20)?;
                glide(&mut gesture, first, &path)?;
                gesture.wait(30)?;
                gesture.return_to(last)?;
                gesture.button(false)?;
            }
            MoveMode::Click => {
                gesture.wait(WINDOWS_HOLD_MS)?;
                gesture.button(false)?;
                gesture.wait(WINDOWS_CLICK_GAP_MS)?;
                glide(&mut gesture, first, &path)?;
                gesture.wait(WINDOWS_SETTLE_MS)?;
                gesture.press_at(last)?;
                gesture.wait(WINDOWS_HOLD_MS)?;
                gesture.button(false)?;
            }
        }
        gesture.check()
    })();
    // Cleanup failure is more serious than the original error: a button may remain held.
    gesture.release()?;
    log::debug!(target:"input", "Roblox {mode:?} gesture completed in {:?}: {}", started.elapsed(),
        if result.is_ok() { "delivered" } else { "stopped or failed" });
    result
}

/// Move through `path` one frame apart, skipping points that round to the same pixel.
fn glide<P: Pointer>(
    gesture: &mut Gesture<'_, P>,
    from: PixelPoint,
    path: &[PixelPoint],
) -> Result<(), InputError> {
    let mut previous = from;
    for &point in path {
        if point != previous {
            gesture.move_to(point)?;
            previous = point;
            gesture.wait(WINDOWS_GLIDE_STEP_MS)?;
        }
    }
    Ok(())
}

/// macOS: the same press/move/release steps at a human pace. Browsers on macOS drop
/// presses that arrive too quickly after the pointer reaches a square.
pub fn mac_move(
    pointer: &mut impl Pointer,
    start: Point,
    end: Point,
    mode: MoveMode,
    cancelled: &AtomicBool,
) -> Result<(), InputError> {
    let started = std::time::Instant::now();
    let first = PixelPoint::try_from(start).map_err(InputError::NotDispatched)?;
    let last = PixelPoint::try_from(end).map_err(InputError::NotDispatched)?;
    let mut gesture = Gesture {
        pointer,
        cancelled,
        held: false,
        dispatched: false,
    };
    let result = (|| {
        gesture.move_to(first)?;
        gesture.wait(50)?;
        gesture.button(true)?;
        match mode {
            MoveMode::Drag => {
                gesture.wait(70)?;
                const STEPS: usize = 12;
                let mut previous = first;
                for step in 1..=STEPS {
                    let point = if step == STEPS {
                        last
                    } else {
                        let t = step as f64 / STEPS as f64;
                        PixelPoint::try_from(Point {
                            x: start.x + (end.x - start.x) * t,
                            y: start.y + (end.y - start.y) * t,
                        })
                        .map_err(InputError::NotDispatched)?
                    };
                    if point != previous {
                        gesture.move_to(point)?;
                        previous = point;
                    }
                    if step < STEPS {
                        gesture.wait(10)?;
                    }
                }
                gesture.wait(60)?;
                gesture.button(false)?;
            }
            MoveMode::Click => {
                gesture.wait(60)?;
                gesture.button(false)?;
                gesture.wait(120)?;
                gesture.move_to(last)?;
                gesture.wait(50)?;
                gesture.button(true)?;
                gesture.wait(60)?;
                gesture.button(false)?;
            }
        }
        gesture.wait(50)?;
        gesture.check()
    })();
    gesture.release()?;
    log::debug!(target:"input", "macOS {mode:?} gesture completed in {:?}: {}", started.elapsed(),
        if result.is_ok() { "delivered" } else { "stopped or failed" });
    result
}
pub fn mac_tap(
    pointer: &mut impl Pointer,
    point: Point,
    cancelled: &AtomicBool,
) -> Result<(), InputError> {
    let point = PixelPoint::try_from(point).map_err(InputError::NotDispatched)?;
    let mut gesture = Gesture {
        pointer,
        cancelled,
        held: false,
        dispatched: false,
    };
    let result = (|| {
        gesture.move_to(point)?;
        gesture.wait(50)?;
        gesture.button(true)?;
        gesture.wait(60)?;
        gesture.button(false)?;
        gesture.check()
    })();
    gesture.release()?;
    result
}
pub fn windows_glide_tap(
    pointer: &mut impl Pointer,
    point: Point,
    cancelled: &AtomicBool,
) -> Result<(), InputError> {
    let point = PixelPoint::try_from(point).map_err(InputError::NotDispatched)?;
    let mut gesture = Gesture {
        pointer,
        cancelled,
        held: false,
        dispatched: false,
    };
    let result = (|| {
        gesture.approach(point)?;
        gesture.wait(WINDOWS_SETTLE_MS)?;
        gesture.press_at(point)?;
        gesture.wait(WINDOWS_HOLD_MS)?;
        gesture.button(false)?;
        gesture.check()
    })();
    gesture.release()?;
    result
}
