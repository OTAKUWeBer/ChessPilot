//! Serialized capture, analysis, execution and visual verification.
use crate::{
    desktop::{self, input::InputError, Capture, CaptureBounds, Observation, RawObservation},
    engine::{Analysis, EngineService, Score},
    vision::{BoardReader, Predictor},
};
use chesspilot_core::{
    board::{fen_to_list, BoardGeometry, Point},
    config::{self, MoveMode, Settings},
    detection::get_fen_from_position,
    fen::{is_two_square_king_move, rook_move, update_fen_castling_rights, CastleSide},
    notation::Move,
    promotion::detect_promotion_pieces,
    validation::{did_castling_move, did_my_piece_move},
    Color,
};
use std::{
    fmt,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

pub trait BoardSource {
    fn observe(&mut self, color: Color, cancelled: &AtomicBool) -> Result<Observation, String>;
    fn raw(&mut self, cancelled: &AtomicBool) -> Result<RawObservation, String>;
}
pub struct Perception<'a, C, P> {
    pub capture: C,
    pub reader: &'a mut BoardReader<P>,
}
impl<C: Capture, P: Predictor> BoardSource for Perception<'_, C, P> {
    fn observe(&mut self, color: Color, cancelled: &AtomicBool) -> Result<Observation, String> {
        desktop::observe(&mut self.capture, self.reader, color, cancelled)
    }
    fn raw(&mut self, cancelled: &AtomicBool) -> Result<RawObservation, String> {
        desktop::capture_positions(&mut self.capture, self.reader, false, cancelled)
    }
}
pub trait Automation {
    fn return_pointer(
        &mut self,
        _target: desktop::return_target::ReturnTarget,
        _cancelled: &AtomicBool,
    ) -> Result<(), String> {
        Err("Pointer return is unavailable on this platform".into())
    }
    fn humanize(&mut self, point: Point, square_size: f64, limit: f64) -> Result<Point, String> {
        desktop::input::offset_point(
            point,
            square_size,
            limit,
            [desktop::input::random_unit(), desktop::input::random_unit()],
        )
    }
    fn move_piece(
        &mut self,
        start: Point,
        end: Point,
        mode: MoveMode,
        cancelled: &AtomicBool,
    ) -> Result<(), InputError>;
    fn tap(&mut self, point: Point, cancelled: &AtomicBool) -> Result<(), InputError>;
    fn wait(&mut self, duration: Duration, cancelled: &AtomicBool) -> Result<(), InputError> {
        let deadline = Instant::now() + duration;
        loop {
            if cancelled.load(Ordering::Acquire) {
                return Err(InputError::Cancelled { dispatched: false });
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Ok(());
            }
            thread::sleep(remaining.min(Duration::from_millis(5)));
        }
    }
}
#[cfg(windows)]
impl Automation for desktop::windows::WindowsPointer {
    fn return_pointer(
        &mut self,
        target: desktop::return_target::ReturnTarget,
        cancelled: &AtomicBool,
    ) -> Result<(), String> {
        self.return_to_window(target, cancelled)
    }
    fn move_piece(
        &mut self,
        start: Point,
        end: Point,
        mode: MoveMode,
        cancelled: &AtomicBool,
    ) -> Result<(), InputError> {
        let first =
            desktop::input::PixelPoint::try_from(start).map_err(InputError::NotDispatched)?;
        if self
            .focus_window_at(first, cancelled)
            .map_err(|e| focus_error(e, cancelled))?
        {
            desktop::input::windows_glide_move(self, start, end, mode, cancelled)
        } else {
            desktop::input::windows_move(self, start, end, mode, cancelled)
        }
    }
    fn tap(&mut self, point: Point, cancelled: &AtomicBool) -> Result<(), InputError> {
        let target =
            desktop::input::PixelPoint::try_from(point).map_err(InputError::NotDispatched)?;
        if self
            .focus_window_at(target, cancelled)
            .map_err(|e| focus_error(e, cancelled))?
        {
            desktop::input::windows_glide_tap(self, point, cancelled)
        } else {
            desktop::input::windows_tap(self, point, cancelled)
        }
    }
}
#[cfg(windows)]
fn focus_error(error: String, cancelled: &AtomicBool) -> InputError {
    if cancelled.load(Ordering::Acquire) {
        InputError::Cancelled { dispatched: false }
    } else {
        InputError::NotDispatched(error)
    }
}
#[cfg(target_os = "macos")]
impl Automation for desktop::macos::MacPointer {
    fn move_piece(
        &mut self,
        start: Point,
        end: Point,
        mode: MoveMode,
        cancelled: &AtomicBool,
    ) -> Result<(), InputError> {
        let first =
            desktop::input::PixelPoint::try_from(start).map_err(InputError::NotDispatched)?;
        self.focus_window_at(first, cancelled).map_err(|e| {
            if cancelled.load(Ordering::Acquire) {
                InputError::Cancelled { dispatched: false }
            } else {
                InputError::NotDispatched(e)
            }
        })?;
        desktop::input::mac_move(self, start, end, mode, cancelled)
    }
    fn tap(&mut self, point: Point, cancelled: &AtomicBool) -> Result<(), InputError> {
        let target =
            desktop::input::PixelPoint::try_from(point).map_err(InputError::NotDispatched)?;
        self.focus_window_at(target, cancelled).map_err(|e| {
            if cancelled.load(Ordering::Acquire) {
                InputError::Cancelled { dispatched: false }
            } else {
                InputError::NotDispatched(e)
            }
        })?;
        desktop::input::mac_tap(self, point, cancelled)
    }
}
pub trait Analyzer {
    fn analyze(
        &mut self,
        depth: u32,
        fen: &str,
        cancelled: &AtomicBool,
        progress: &mut dyn FnMut(u32, Option<Score>),
    ) -> Result<Analysis, String>;
    fn reconcile_reply(
        &mut self,
        _before: &str,
        _observed: &str,
        _cancelled: &AtomicBool,
    ) -> Result<Option<String>, String> {
        Ok(None)
    }
}
impl Analyzer for EngineService {
    fn reconcile_reply(
        &mut self,
        before: &str,
        observed: &str,
        cancelled: &AtomicBool,
    ) -> Result<Option<String>, String> {
        EngineService::reconcile_reply(self, before, observed, cancelled).map_err(|e| e.to_string())
    }
    fn analyze(
        &mut self,
        depth: u32,
        fen: &str,
        cancelled: &AtomicBool,
        progress: &mut dyn FnMut(u32, Option<Score>),
    ) -> Result<Analysis, String> {
        self.get_best_move(depth, fen, cancelled, progress)
            .map_err(|e| e.to_string())
    }
}
pub trait History: Analyzer {
    fn has_legal_moves(&mut self, fen: &str, cancelled: &AtomicBool) -> Result<bool, String>;
}
impl History for EngineService {
    fn has_legal_moves(&mut self, fen: &str, cancelled: &AtomicBool) -> Result<bool, String> {
        self.legal_moves(fen, cancelled)
            .map(|moves| !moves.is_empty())
            .map_err(|e| e.to_string())
    }
}
#[derive(Debug)]
pub enum PlayError {
    Stopped,
    Detection(String),
    GeometryChanged,
    PositionChanged,
    StaleCapture,
    Engine(String),
    Input(InputError),
    VerificationFailed,
    HistoryMismatch,
    /// Manual Play found the board unchanged since our last move: nothing to answer yet.
    OpponentToMove,
}
impl fmt::Display for PlayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stopped => write!(f, "Stopped"),
            Self::Detection(e) => write!(f, "Board detection failed: {e}"),
            Self::GeometryChanged => write!(
                f,
                "Board or capture geometry changed; rescan before playing"
            ),
            Self::PositionChanged => {
                write!(f, "Board changed during analysis; analyze the new position")
            }
            Self::StaleCapture => write!(f, "Board capture is too old to dispatch input; rescan"),
            Self::Engine(e) => write!(f, "Engine error: {e}"),
            Self::Input(e) => e.fmt(f),
            Self::VerificationFailed => write!(
                f,
                "Move could not be verified; check the board before retrying"
            ),
            Self::HistoryMismatch => write!(
                f,
                "Board does not match one legal reply; resynchronize before Auto"
            ),
            Self::OpponentToMove => write!(
                f,
                "Your opponent hasn't moved yet. Press Play after they move"
            ),
        }
    }
}
impl std::error::Error for PlayError {}
impl From<InputError> for PlayError {
    fn from(error: InputError) -> Self {
        if matches!(error, InputError::Cancelled { .. }) {
            Self::Stopped
        } else {
            Self::Input(error)
        }
    }
}
pub enum Progress {
    Status(&'static str),
    Analysis(u32, Option<Score>),
    Candidate(Analysis),
    Observed(KnownPosition),
    Played(MoveOutcome),
    Terminal,
    Dispatching,
}
#[derive(Clone)]
pub struct KnownPosition {
    pub fen: String,
    pub geometry: BoardGeometry,
    pub source: CaptureBounds,
}
#[derive(Clone)]
pub struct MoveOutcome {
    pub analysis: Analysis,
    pub confirmed_fen: Option<String>,
    pub geometry: BoardGeometry,
    pub source: CaptureBounds,
}
impl MoveOutcome {
    pub fn position(&self) -> Option<KnownPosition> {
        self.confirmed_fen.as_ref().map(|fen| KnownPosition {
            fen: fen.clone(),
            geometry: self.geometry,
            source: self.source,
        })
    }
}
pub struct PlayRequest<'a> {
    pub settings: &'a Settings,
    pub color: Color,
    pub known_position: Option<&'a KnownPosition>,
}
pub struct AutoRequest<'a> {
    pub settings: &'a Settings,
    pub color: Color,
    pub position: Option<KnownPosition>,
}
fn check(cancelled: &AtomicBool) -> Result<(), PlayError> {
    if cancelled.load(Ordering::Acquire) {
        Err(PlayError::Stopped)
    } else {
        Ok(())
    }
}
fn placement(fen: &str) -> &str {
    fen.split_whitespace().next().unwrap_or("")
}
fn same_geometry(a: BoardGeometry, b: BoardGeometry) -> bool {
    let tolerance = (a.square_size.min(b.square_size) * 0.04).clamp(2., 6.);
    (a.x - b.x).abs() <= tolerance
        && (a.y - b.y).abs() <= tolerance
        && ((a.x + a.square_size * 8.) - (b.x + b.square_size * 8.)).abs() <= tolerance
        && ((a.y + a.square_size * 8.) - (b.y + b.square_size * 8.)).abs() <= tolerance
}
fn geometry(reference: &Observation, current: &Observation) -> Result<(), PlayError> {
    if reference.source != current.source
        || !same_geometry(reference.board.geometry, current.board.geometry)
    {
        Err(PlayError::GeometryChanged)
    } else {
        Ok(())
    }
}
fn fresh(captured_at: Instant) -> Result<(), PlayError> {
    if captured_at.elapsed() > Duration::from_secs(3) {
        Err(PlayError::StaleCapture)
    } else {
        Ok(())
    }
}
fn observe(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    color: Color,
    cancelled: &AtomicBool,
) -> Result<Observation, PlayError> {
    let mut last = "No board observation".to_owned();
    for attempt in 0..config::MAX_FEN_EXTRACTION_RETRIES {
        check(cancelled)?;
        match source.observe(color, cancelled) {
            Ok(value) => {
                check(cancelled)?;
                return Ok(value);
            }
            Err(e) => last = e,
        }
        if attempt + 1 < config::MAX_FEN_EXTRACTION_RETRIES {
            input.wait(Duration::from_secs_f64(config::FEN_RETRY_DELAY), cancelled)?;
        }
    }
    check(cancelled)?;
    Err(PlayError::Detection(last))
}
fn dispatch(
    input: &mut impl Automation,
    observation: &Observation,
    color: Color,
    mv: Move,
    mode: MoveMode,
    cancelled: &AtomicBool,
) -> Result<(), PlayError> {
    check(cancelled)?;
    fresh(observation.captured_at)?;
    let (from, to) = mv.indices(color);
    let mut point = |square: (usize, usize)| {
        observation
            .board
            .geometry
            .center(square.0, square.1)
            .and_then(|point| input.humanize(point, observation.board.geometry.square_size, 16.))
            .and_then(|p| observation.source.input_point(p))
            .map_err(PlayError::Detection)
    };
    let start = point(from)?;
    let end = point(to)?;
    input.move_piece(start, end, mode, cancelled)?;
    check(cancelled)
}
fn settle(
    input: &mut impl Automation,
    mode: MoveMode,
    cancelled: &AtomicBool,
) -> Result<(), PlayError> {
    input.wait(
        Duration::from_millis(if mode == MoveMode::Click { 400 } else { 100 }),
        cancelled,
    )?;
    Ok(())
}
struct Verification<'a> {
    color: Color,
    expected: &'a str,
    promotion: bool,
    checkmate: bool,
}
fn verify(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    engine: &mut impl Analyzer,
    reference: &Observation,
    request: Verification<'_>,
    cancelled: &AtomicBool,
) -> Result<String, PlayError> {
    let Verification {
        color,
        expected,
        promotion,
        checkmate,
    } = request;
    let timeout = Duration::from_secs(2);
    let interval = Duration::from_millis(if promotion { 300 } else { 200 });
    let deadline = Instant::now() + timeout;
    let mut mate_frame = None;
    for _ in 0..timeout.as_millis().div_ceil(interval.as_millis()) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        input.wait(interval.min(remaining), cancelled)?;
        check(cancelled)?;
        if let Ok(current) = source.observe(color, cancelled) {
            if reference.source != current.source {
                return Err(PlayError::GeometryChanged);
            }
            fresh(current.captured_at)?;
            let geometry_result = geometry(reference, &current);
            if geometry_result.is_ok() && placement(&current.board.fen) == placement(expected) {
                check(cancelled)?;
                return Ok(expected.into());
            }
            // Result popups can hide enemy pieces and distort the detected board outline.
            if checkmate {
                let actual = fen_to_list(&current.board.fen).map_err(PlayError::Detection)?;
                let expected_cells = fen_to_list(expected).map_err(PlayError::Engine)?;
                let matches = actual.iter().zip(expected_cells).all(|(&seen, wanted)| {
                    seen == wanted
                        || (seen == ' '
                            && wanted.is_ascii_alphabetic()
                            && wanted.is_ascii_uppercase() != (color == Color::White)
                            && !wanted.eq_ignore_ascii_case(&'k'))
                });
                if matches {
                    let visible = placement(&current.board.fen);
                    if mate_frame.as_deref() == Some(visible) {
                        check(cancelled)?;
                        log::debug!(target: "session", "Verified mating move across two result-overlay frames");
                        return Ok(expected.into());
                    }
                    mate_frame = Some(visible.to_owned());
                    continue;
                }
            }
            mate_frame = None;
            geometry_result?;
            if placement(&current.board.fen) != placement(&reference.board.fen) {
                if let Some(fen) = engine
                    .reconcile_reply(expected, &current.board.fen, cancelled)
                    .map_err(PlayError::Engine)?
                {
                    check(cancelled)?;
                    return Ok(fen);
                }
            }
        } else {
            mate_frame = None;
        }
    }
    check(cancelled)?;
    Err(PlayError::VerificationFailed)
}
struct CastleMove<'a> {
    king: &'a str,
    side: CastleSide,
    expected: &'a str,
}
fn castle(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    reference: &Observation,
    color: Color,
    plan: CastleMove<'_>,
    mode: MoveMode,
    cancelled: &AtomicBool,
) -> Result<bool, PlayError> {
    let CastleMove {
        king,
        side,
        expected,
    } = plan;
    let rook = rook_move(color, side);
    let rook_move = Move::parse(rook).map_err(PlayError::Engine)?;
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut king_only_seen = false;
    let mut fallback = None;
    input.wait(Duration::from_millis(250), cancelled)?;
    for _ in 0..10 {
        check(cancelled)?;
        if Instant::now() >= deadline {
            break;
        }
        if let Ok(current) = source.observe(color, cancelled) {
            geometry(reference, &current)?;
            fresh(current.captured_at)?;
            if placement(&current.board.fen) == placement(expected) {
                return Ok(true);
            }
            let cells = fen_to_list(&current.board.fen).map_err(PlayError::Detection)?;
            let rook_char = if color == Color::White { 'R' } else { 'r' };
            if did_my_piece_move(color, &reference.board.fen, &current.board.fen, king)
                .map_err(PlayError::Detection)?
                && cells[rook_move.from] == rook_char
                && cells[rook_move.to] == ' '
            {
                // Let the automatic rook animation finish throughout the inspection window.
                fallback = king_only_seen.then_some(current);
                king_only_seen = true;
            } else {
                king_only_seen = false;
                fallback = None;
            }
        } else {
            king_only_seen = false;
            fallback = None;
        }
        input.wait(
            Duration::from_millis(200).min(deadline.saturating_duration_since(Instant::now())),
            cancelled,
        )?;
    }
    check(cancelled)?;
    if let Some(current) = fallback {
        dispatch(input, &current, color, rook_move, mode, cancelled)?;
        settle(input, mode, cancelled)?;
        return Ok(false);
    }
    Err(PlayError::VerificationFailed)
}
fn menu_choice(
    raw: &RawObservation,
    board: BoardGeometry,
    color: Color,
    mv: Move,
) -> Result<Option<Point>, PlayError> {
    let Some(wanted) = mv.promotion else {
        return Ok(None);
    };
    let (_, square) = mv.indices(color);
    let target = board
        .center(square.0, square.1)
        .map_err(PlayError::Detection)?;
    let size = board.square_size;
    let pieces = detect_promotion_pieces(&raw.boxes, board, color).map_err(PlayError::Detection)?;
    let mut choice = None;
    // A four-piece aligned menu near the destination is required; ordinary back-rank pieces are insufficient.
    for anchor in pieces.iter().filter(|p| {
        (p.position.x - target.x).abs() <= size * 0.65
            && (p.position.y - target.y).abs() <= size * 0.65
    }) {
        for (dx, dy) in [(0., 1.), (0., -1.), (1., 0.), (-1., 0.)] {
            let mut chars = Vec::new();
            let mut selected = None;
            for step in 0..4 {
                let x = anchor.position.x + dx * size * step as f64;
                let y = anchor.position.y + dy * size * step as f64;
                let matches: Vec<_> = pieces
                    .iter()
                    .filter(|p| {
                        (p.position.x - x).abs() < size * 0.4
                            && (p.position.y - y).abs() < size * 0.4
                    })
                    .collect();
                if matches.len() != 1 {
                    break;
                }
                let piece = matches[0];
                let ch = piece.piece_char.to_ascii_lowercase();
                if chars.contains(&ch) {
                    break;
                }
                chars.push(ch);
                if ch == wanted {
                    selected = Some(piece.position);
                }
            }
            if chars.len() == 4 {
                if choice.is_some() && choice != selected {
                    return Ok(None);
                }
                choice = selected;
            }
        }
    }
    Ok(choice)
}
fn promote(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    reference: &Observation,
    color: Color,
    mv: Move,
    expected: &str,
    cancelled: &AtomicBool,
) -> Result<bool, PlayError> {
    let deadline = Instant::now() + Duration::from_millis(1500);
    for _ in 0..10 {
        check(cancelled)?;
        if Instant::now() >= deadline {
            break;
        }
        if let Ok(raw) = source.raw(cancelled) {
            check(cancelled)?;
            fresh(raw.captured_at)?;
            if raw.source != reference.source {
                return Err(PlayError::GeometryChanged);
            }
            let Some(board) = raw.boxes.iter().find(|b| b.class_id == 12) else {
                input.wait(Duration::from_millis(150), cancelled)?;
                continue;
            };
            let geometry = BoardGeometry::new(board.x, board.y, board.width / 8.)
                .map_err(PlayError::Detection)?;
            if !same_geometry(reference.board.geometry, geometry) {
                return Err(PlayError::GeometryChanged);
            }
            if let Some(current) =
                get_fen_from_position(color, &raw.boxes).map_err(PlayError::Detection)?
            {
                if placement(&current.fen) == placement(expected) {
                    return Ok(true);
                }
            }
            if Instant::now() >= deadline {
                break;
            }
            if let Some(point) = menu_choice(&raw, geometry, color, mv)? {
                fresh(raw.captured_at)?;
                check(cancelled)?;
                let point = input
                    .humanize(point, geometry.square_size, 8.)
                    .map_err(PlayError::Detection)?;
                input.tap(
                    raw.source
                        .input_point(point)
                        .map_err(PlayError::Detection)?,
                    cancelled,
                )?;
                input.wait(Duration::from_millis(100), cancelled)?;
                return Ok(false);
            }
        }
        input.wait(Duration::from_millis(150), cancelled)?;
    }
    Ok(false)
}
pub fn play(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    engine: &mut impl History,
    settings: &Settings,
    color: Color,
    cancelled: &AtomicBool,
    progress: impl FnMut(Progress),
) -> Result<MoveOutcome, PlayError> {
    play_position(
        source,
        input,
        engine,
        PlayRequest {
            settings,
            color,
            known_position: None,
        },
        cancelled,
        progress,
    )
}
pub fn play_position(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    engine: &mut impl History,
    request: PlayRequest<'_>,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<MoveOutcome, PlayError> {
    let PlayRequest {
        settings,
        color,
        known_position,
    } = request;
    let reconciled = if let Some(known) =
        known_position.filter(|known| known.fen.split_whitespace().nth(1) != Some(color.fen()))
    {
        check(cancelled)?;
        if !engine
            .has_legal_moves(&known.fen, cancelled)
            .map_err(PlayError::Engine)?
        {
            return Ok(MoveOutcome {
                analysis: Analysis {
                    best_move: None,
                    updated_fen: None,
                    score: None,
                    depth: 0,
                    stopped: false,
                },
                confirmed_fen: None,
                geometry: known.geometry,
                source: known.source,
            });
        }
        // Manual Play looks once: answer the reply if it is on the board, otherwise stop
        // and say so. Only Auto keeps waiting for the opponent.
        progress(Progress::Status("Checking for your opponent's move..."));
        let position = wait_for_reply(
            source,
            input,
            engine,
            &AutoRequest {
                settings,
                color,
                position: Some(known.clone()),
            },
            cancelled,
            false,
        )?;
        check(cancelled)?;
        progress(Progress::Observed(position.clone()));
        Some(position)
    } else {
        None
    };
    let known_position = reconciled.as_ref().or(known_position);
    progress(Progress::Status("Analyzing board..."));
    let mut original = observe(source, input, color, cancelled)?;
    let canonical_fen = if let Some(known) = known_position {
        // One odd frame (a piece still sliding, or a capture a frame behind) shouldn't stop
        // Auto: look again a few times, and give up only if the board really changed.
        let mut attempts = 1;
        loop {
            let result = validate_known(known, &original).and_then(|()| {
                if placement(&known.fen) == placement(&original.board.fen) {
                    Ok(())
                } else {
                    Err(PlayError::PositionChanged)
                }
            });
            match result {
                Ok(()) => break,
                Err(PlayError::PositionChanged | PlayError::GeometryChanged)
                    if attempts < config::MAX_CONSECUTIVE_FAILURES =>
                {
                    attempts += 1;
                    input.wait(Duration::from_millis(200), cancelled)?;
                    original = observe(source, input, color, cancelled)?;
                }
                Err(error) => return Err(error),
            }
        }
        let fields: Vec<_> = known.fen.split_whitespace().collect();
        if fields.len() != 6 || fields[1] != color.fen() {
            return Err(PlayError::HistoryMismatch);
        }
        known.fen.clone()
    } else {
        update_fen_castling_rights(color, true, true, &original.board.fen)
            .map_err(PlayError::Detection)?
    };
    let fen = {
        let mut fields: Vec<_> = canonical_fen.split_whitespace().collect();
        // Preferences restrict analysis; the confirmed position keeps its actual rights.
        let rights: String = fields[2]
            .chars()
            .filter(|ch| match (color, *ch) {
                (Color::White, 'K') | (Color::Black, 'k') => settings.kingside,
                (Color::White, 'Q') | (Color::Black, 'q') => settings.queenside,
                _ => true,
            })
            .collect();
        fields[2] = if rights.is_empty() { "-" } else { &rights };
        fields.join(" ")
    };
    check(cancelled)?;
    let analysis = engine
        .analyze(settings.depth, &fen, cancelled, &mut |depth, score| {
            progress(Progress::Analysis(depth, score))
        })
        .map_err(PlayError::Engine)?;
    check(cancelled)?;
    progress(Progress::Candidate(analysis.clone()));
    let Some(value) = analysis.best_move.as_deref() else {
        return Ok(MoveOutcome {
            analysis,
            confirmed_fen: None,
            geometry: original.board.geometry,
            source: original.source,
        });
    };
    let mv = Move::parse(value).map_err(PlayError::Engine)?;
    let predicted = analysis
        .updated_fen
        .as_deref()
        .ok_or_else(|| PlayError::Engine("Missing updated position".into()))?;
    let canonical_expected = if canonical_fen != fen {
        engine
            .reconcile_reply(&canonical_fen, predicted, cancelled)
            .map_err(PlayError::Engine)?
            .ok_or_else(|| {
                PlayError::Engine("Best move could not be applied to the canonical position".into())
            })?
    } else {
        predicted.to_owned()
    };
    check(cancelled)?;
    let expected = canonical_expected.as_str();
    let side = is_two_square_king_move(value, &fen, color).map_err(PlayError::Engine)?;
    let valid = if let Some(side) = side {
        if !(if side == CastleSide::Kingside {
            settings.kingside
        } else {
            settings.queenside
        }) {
            return Err(PlayError::Engine(
                "Engine requested disabled castling".into(),
            ));
        }
        let rook = rook_move(color, side);
        did_castling_move(color, &fen, expected, value, rook)
    } else {
        did_my_piece_move(color, &fen, expected, value)
    }
    .map_err(PlayError::Engine)?;
    if !valid {
        return Err(PlayError::Engine(
            "Best move and updated position disagree".into(),
        ));
    }
    let checkmate = analysis.score == Some(Score::Mate(1))
        && !engine
            .has_legal_moves(expected, cancelled)
            .map_err(PlayError::Engine)?;
    progress(Progress::Status("Checking board before input..."));
    let current = observe(source, input, color, cancelled)?;
    geometry(&original, &current)?;
    if placement(&original.board.fen) != placement(&current.board.fen) {
        return Err(PlayError::PositionChanged);
    }
    progress(Progress::Dispatching);
    dispatch(input, &current, color, mv, settings.move_mode, cancelled)?;
    let mut confirmed = false;
    if let Some(side) = side {
        confirmed = match castle(
            source,
            input,
            &current,
            color,
            CastleMove {
                king: value,
                side,
                expected,
            },
            settings.move_mode,
            cancelled,
        ) {
            Ok(value) => value,
            Err(PlayError::VerificationFailed) => false,
            Err(error) => return Err(error),
        };
    } else {
        settle(input, settings.move_mode, cancelled)?;
    }
    if mv.promotion.is_some() {
        progress(Progress::Status("Checking promotion..."));
        confirmed = promote(source, input, &current, color, mv, expected, cancelled)?;
    }
    let confirmed_fen = if !confirmed {
        progress(Progress::Status("Verifying move..."));
        verify(
            source,
            input,
            engine,
            &current,
            Verification {
                color,
                expected,
                promotion: mv.promotion.is_some(),
                checkmate,
            },
            cancelled,
        )?
    } else {
        expected.to_owned()
    };
    check(cancelled)?;
    Ok(MoveOutcome {
        confirmed_fen: Some(confirmed_fen),
        geometry: current.board.geometry,
        source: current.source,
        analysis,
    })
}
fn validate_known(known: &KnownPosition, current: &Observation) -> Result<(), PlayError> {
    if known.source != current.source || !same_geometry(known.geometry, current.board.geometry) {
        return Err(PlayError::GeometryChanged);
    }
    fresh(current.captured_at)
}
fn wait_for_reply(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    engine: &mut impl History,
    request: &AutoRequest<'_>,
    cancelled: &AtomicBool,
    keep_waiting: bool,
) -> Result<KnownPosition, PlayError> {
    let known = request
        .position
        .as_ref()
        .ok_or(PlayError::HistoryMismatch)?;
    let mut failures = 0;
    loop {
        check(cancelled)?;
        let observation = (|| {
            let current = observe(source, input, request.color, cancelled)?;
            validate_known(known, &current)?;
            if placement(&current.board.fen) == placement(&known.fen) {
                return Ok(None);
            }
            input.wait(
                Duration::from_secs_f64(
                    config::OPPONENT_MOVE_SETTLE_DELAY + request.settings.screenshot_delay,
                ),
                cancelled,
            )?;
            let stable = observe(source, input, request.color, cancelled)?;
            validate_known(known, &stable)?;
            if placement(&current.board.fen) != placement(&stable.board.fen) {
                return Err(PlayError::PositionChanged);
            }
            let fen = engine
                .reconcile_reply(&known.fen, &stable.board.fen, cancelled)
                .map_err(PlayError::Engine)?
                .ok_or(PlayError::HistoryMismatch)?;
            if fen.split_whitespace().nth(1) != Some(request.color.fen()) {
                return Err(PlayError::HistoryMismatch);
            }
            Ok(Some(KnownPosition {
                fen,
                geometry: stable.board.geometry,
                source: stable.source,
            }))
        })();
        match observation {
            Ok(Some(position)) => return Ok(position),
            Ok(None) if !keep_waiting => return Err(PlayError::OpponentToMove),
            Ok(None) => {
                failures = 0;
                input.wait(
                    Duration::from_secs_f64(config::AUTO_MODE_POLL_INTERVAL),
                    cancelled,
                )?;
            }
            Err(error)
                if matches!(
                    error,
                    PlayError::Detection(_)
                        | PlayError::HistoryMismatch
                        | PlayError::PositionChanged
                        | PlayError::GeometryChanged
                ) =>
            {
                failures += 1;
                if failures >= config::MAX_CONSECUTIVE_FAILURES {
                    return Err(error);
                }
                input.wait(Duration::from_millis(200), cancelled)?;
            }
            Err(error) => return Err(error),
        }
    }
}
pub fn auto_play(
    source: &mut impl BoardSource,
    input: &mut impl Automation,
    engine: &mut impl History,
    mut request: AutoRequest<'_>,
    cancelled: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<(), PlayError> {
    loop {
        check(cancelled)?;
        if let Some(position) = request.position.as_ref() {
            let active = Color::parse(
                position
                    .fen
                    .split_whitespace()
                    .nth(1)
                    .ok_or(PlayError::HistoryMismatch)?,
            )
            .map_err(|_| PlayError::HistoryMismatch)?;
            if active != request.color {
                if !engine
                    .has_legal_moves(&position.fen, cancelled)
                    .map_err(PlayError::Engine)?
                {
                    progress(Progress::Terminal);
                    return Ok(());
                }
                progress(Progress::Status("Waiting for opponent..."));
                let reply = wait_for_reply(source, input, engine, &request, cancelled, true)?;
                check(cancelled)?;
                progress(Progress::Observed(reply.clone()));
                request.position = Some(reply);
            }
        }
        let outcome = play_position(
            source,
            input,
            engine,
            PlayRequest {
                settings: request.settings,
                color: request.color,
                known_position: request.position.as_ref(),
            },
            cancelled,
            &mut progress,
        )?;
        let position = outcome.position();
        progress(Progress::Played(outcome));
        let Some(position) = position else {
            progress(Progress::Terminal);
            return Ok(());
        };
        request.position = Some(position);
        input.wait(
            Duration::from_secs_f64(config::MIN_MOVE_INTERVAL),
            cancelled,
        )?;
    }
}
