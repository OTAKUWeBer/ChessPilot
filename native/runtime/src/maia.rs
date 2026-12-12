//! Human-like move choice with Maia-2 (MIT, CSSLab), run through the bundled ONNX Runtime.
//!
//! The model sees the position from the side to move as White: Black-to-move boards are
//! mirrored, and chosen moves are mirrored back. Stockfish supplies the legal moves.
use ort::{
    session::Session,
    tensor::TensorElementType,
    value::{Tensor, ValueType},
};
use std::{
    collections::HashMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub const MODEL_FILE: &str = "maia2-rapid.onnx";
pub const MODEL_URL: &str =
    "https://github.com/OTAKUWeBer/ChessPilot/releases/download/maia2-model-v1/maia2-rapid.onnx";
pub const MODEL_SHA256: &str = "07f9eb965fa4c07aa5311d55f4173efa30dca13daed721ac25d1e5f3c3c3d352";
pub const MODEL_SIZE: u64 = 42_524_681;
/// Ratings the slider offers; 1000 means "under 1100" and 2000 means "2000 and above".
pub const MIN_RATING: u32 = 1000;
pub const MAX_RATING: u32 = 2000;
pub const DEFAULT_RATING: u32 = 1500;
const PLANES: usize = 18 * 64;

fn vocabulary() -> &'static (Vec<&'static str>, HashMap<&'static str, usize>) {
    static VOCAB: OnceLock<(Vec<&'static str>, HashMap<&'static str, usize>)> = OnceLock::new();
    VOCAB.get_or_init(|| {
        let moves: Vec<_> = include_str!("maia2_moves.txt").lines().collect();
        let index = moves.iter().enumerate().map(|(i, m)| (*m, i)).collect();
        (moves, index)
    })
}
pub fn vocabulary_size() -> usize {
    vocabulary().0.len()
}

/// Maia-2's eleven rating bands: under 1100, then 100-point bands, then 2000 and above.
pub fn rating_category(rating: u32) -> i64 {
    match rating {
        0..=1099 => 0,
        2000.. => 10,
        r => 1 + i64::from((r - 1100) / 100),
    }
}

fn square(name: &str) -> Option<(usize, usize)> {
    let b = name.as_bytes();
    if b.len() != 2 || !(b'a'..=b'h').contains(&b[0]) || !(b'1'..=b'8').contains(&b[1]) {
        return None;
    }
    Some(((b[0] - b'a') as usize, (b[1] - b'1') as usize))
}

/// Flip ranks (1 becomes 8) on both squares, keeping any promotion letter.
pub fn mirror_move(uci: &str) -> String {
    uci.chars()
        .map(|c| match c {
            '1'..='8' => (b'1' + (b'8' - c as u8)) as char,
            other => other,
        })
        .collect()
}

pub struct Encoded {
    pub planes: Vec<f32>,
    pub mirrored: bool,
}

/// Encode a FEN as Maia-2's 18x8x8 planes. `legal` (UCI, real orientation) decides whether
/// the en-passant square counts: training positions only carried it when a capture was legal.
pub fn encode(fen: &str, legal: &[String]) -> Result<Encoded, String> {
    let fields: Vec<_> = fen.split_whitespace().collect();
    if fields.len() < 4 {
        return Err("FEN needs placement, side, castling and en-passant fields".into());
    }
    let mirrored = match fields[1] {
        "w" => false,
        "b" => true,
        _ => return Err("FEN side to move must be w or b".into()),
    };
    // board[rank][file], rank 0 = rank 1, from the real position.
    let mut board = [[None::<char>; 8]; 8];
    let rows: Vec<_> = fields[0].split('/').collect();
    if rows.len() != 8 {
        return Err("FEN placement needs eight ranks".into());
    }
    for (i, row) in rows.iter().enumerate() {
        let rank = 7 - i;
        let mut file = 0;
        for c in row.chars() {
            if let Some(n) = c.to_digit(10) {
                file += n as usize;
            } else if "pnbrqkPNBRQK".contains(c) && file < 8 {
                board[rank][file] = Some(c);
                file += 1;
            } else {
                return Err(format!("Invalid FEN placement character {c}"));
            }
        }
        if file != 8 {
            return Err("FEN rank does not have eight files".into());
        }
    }
    // Seen from the side to move as White.
    let at = |file: usize, rank: usize| -> Option<char> {
        if mirrored {
            board[7 - rank][file].map(|c| {
                if c.is_ascii_uppercase() {
                    c.to_ascii_lowercase()
                } else {
                    c.to_ascii_uppercase()
                }
            })
        } else {
            board[rank][file]
        }
    };
    let mut planes = vec![0.0f32; PLANES];
    for rank in 0..8 {
        for file in 0..8 {
            if let Some(c) = at(file, rank) {
                let kind = "pnbrqk"
                    .find(c.to_ascii_lowercase())
                    .expect("checked above");
                let channel = kind + if c.is_ascii_uppercase() { 0 } else { 6 };
                planes[channel * 64 + rank * 8 + file] = 1.0;
            }
        }
    }
    planes[12 * 64..13 * 64].fill(1.0);
    let rights: String = if mirrored {
        fields[2]
            .chars()
            .map(|c| {
                if c.is_ascii_uppercase() {
                    c.to_ascii_lowercase()
                } else {
                    c.to_ascii_uppercase()
                }
            })
            .collect()
    } else {
        fields[2].into()
    };
    // Like python-chess, a right counts only with the king and that rook on their home squares.
    let castling = [
        ('K', 'K', 0, 7),
        ('Q', 'K', 0, 0),
        ('k', 'k', 7, 7),
        ('q', 'k', 7, 0),
    ];
    for (i, (right, king, rank, rook_file)) in castling.into_iter().enumerate() {
        let rook = if king == 'K' { 'R' } else { 'r' };
        if rights.contains(right) && at(4, rank) == Some(king) && at(rook_file, rank) == Some(rook)
        {
            planes[(13 + i) * 64..(14 + i) * 64].fill(1.0);
        }
    }
    if let Some((file, rank)) = square(fields[3]) {
        let target = fields[3];
        let pawn = if mirrored { 'p' } else { 'P' };
        let capture_legal = legal.iter().any(|m| {
            m.len() >= 4
                && &m[2..4] == target
                && square(&m[0..2])
                    .is_some_and(|(f, r)| f.abs_diff(file) == 1 && board[r][f] == Some(pawn))
        });
        if capture_legal {
            let rank = if mirrored { 7 - rank } else { rank };
            planes[17 * 64 + rank * 8 + file] = 1.0;
        }
    }
    Ok(Encoded { planes, mirrored })
}

/// Turn the model's move logits into odds over the legal moves, best first.
pub fn legal_odds(
    logits: &[f32],
    legal: &[String],
    mirrored: bool,
) -> Result<Vec<(String, f32)>, String> {
    let (_, index) = vocabulary();
    let mut scored = Vec::with_capacity(legal.len());
    for real in legal {
        let seen = if mirrored {
            mirror_move(real)
        } else {
            real.clone()
        };
        let i = *index
            .get(seen.as_str())
            .ok_or_else(|| format!("Move {real} is not in the Maia-2 vocabulary"))?;
        scored.push((real.clone(), *logits.get(i).ok_or("Short Maia-2 output")?));
    }
    if scored.is_empty() {
        return Err("No legal moves".into());
    }
    let max = scored.iter().map(|m| m.1).fold(f32::NEG_INFINITY, f32::max);
    let total: f32 = scored.iter().map(|m| (m.1 - max).exp()).sum();
    for m in &mut scored {
        m.1 = (m.1 - max).exp() / total;
    }
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    Ok(scored)
}

/// Pick a move the way a player at this level would: by its odds, ignoring moves Maia rates
/// under a tenth as likely as its favourite. `random` is uniform in [0, 1).
pub fn sample(odds: &[(String, f32)], random: f64) -> usize {
    let floor = odds.first().map_or(0.0, |m| m.1 * 0.1);
    let total: f64 = odds
        .iter()
        .filter(|m| m.1 >= floor)
        .map(|m| f64::from(m.1))
        .sum();
    let mut target = random.clamp(0.0, 1.0) * total;
    for (i, m) in odds.iter().enumerate().filter(|(_, m)| m.1 >= floor) {
        target -= f64::from(m.1);
        if target < 0.0 {
            return i;
        }
    }
    0
}

pub struct Prediction {
    pub odds: Vec<(String, f32)>,
    /// White's expected score, 0 (Black wins) to 1 (White wins).
    pub white_score: f32,
}

pub struct MaiaModel {
    session: Session,
}
impl MaiaModel {
    /// ONNX Runtime must already be initialized (board detection does it first).
    pub fn load(model: &Path, runtime: &Path) -> Result<Self, String> {
        crate::vision::ensure_onnx_runtime(runtime)?;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let session = Session::builder()
                .map_err(|e| e.to_string())?
                .commit_from_file(model)
                .map_err(|e| e.to_string())?;
            let tensor = |v: &ValueType, ty: TensorElementType| matches!(v, ValueType::Tensor { ty: t, .. } if *t == ty);
            let ok = session.inputs.len() == 3
                && session.outputs.len() == 2
                && tensor(&session.inputs[0].input_type, TensorElementType::Float32)
                && tensor(&session.inputs[1].input_type, TensorElementType::Int64)
                && tensor(&session.inputs[2].input_type, TensorElementType::Int64)
                && tensor(&session.outputs[0].output_type, TensorElementType::Float32);
            if !ok {
                return Err("This file is not the expected Maia-2 model".to_string());
            }
            Ok(Self { session })
        }));
        result.unwrap_or_else(|_| Err("Maia-2 model could not be loaded".into()))
    }
    pub fn predict(
        &mut self,
        fen: &str,
        legal: &[String],
        rating: u32,
        opponent: u32,
    ) -> Result<Prediction, String> {
        let encoded = encode(fen, legal)?;
        let boards = Tensor::from_array(([1usize, 18, 8, 8], encoded.planes.into_boxed_slice()))
            .map_err(|e| e.to_string())?;
        let own = Tensor::from_array(([1usize], vec![rating_category(rating)].into_boxed_slice()))
            .map_err(|e| e.to_string())?;
        let other =
            Tensor::from_array(([1usize], vec![rating_category(opponent)].into_boxed_slice()))
                .map_err(|e| e.to_string())?;
        let inputs = ort::inputs![boards, own, other].map_err(|e| e.to_string())?;
        let outputs = self.session.run(inputs).map_err(|e| e.to_string())?;
        let (_, logits) = outputs[0]
            .try_extract_raw_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        let (_, value) = outputs[1]
            .try_extract_raw_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        if logits.len() != vocabulary_size() || value.is_empty() {
            return Err("Unexpected Maia-2 output size".into());
        }
        let odds = legal_odds(logits, legal, encoded.mirrored)?;
        let mover = (value[0] / 2.0 + 0.5).clamp(0.0, 1.0);
        Ok(Prediction {
            odds,
            white_score: if encoded.mirrored { 1.0 - mover } else { mover },
        })
    }
}

/// Where the model is kept: Android passes its app-private folder; desktops use app data.
pub fn model_path(android_folder: Option<&Path>) -> Result<PathBuf, String> {
    match android_folder {
        Some(folder) => Ok(folder.join(MODEL_FILE)),
        None => crate::resources::user_data_directory()
            .map(|d| d.join("models").join(MODEL_FILE))
            .map_err(|e| e.to_string()),
    }
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

pub const LICENSE: &str = include_str!("../third_party/Maia2-LICENSE.txt");

/// Accept the model at `path`, or a finished download at `path.part`, only if its checksum
/// matches. Returns false when neither is there yet (the app then downloads it).
pub fn install_downloaded(path: &Path) -> Result<bool, String> {
    let installed = install_verified(path)?;
    if installed {
        // The MIT notice travels with every copy of the weights. Write it whole (temp file
        // then rename) so a full disk never leaves a partial notice that looks complete.
        let notice = path.with_file_name("Maia2-LICENSE.txt");
        if fs::read_to_string(&notice).ok().as_deref() != Some(LICENSE) {
            let temp = path.with_file_name("Maia2-LICENSE.txt.part");
            fs::write(&temp, LICENSE)
                .and_then(|_| fs::rename(&temp, &notice))
                .map_err(|e| {
                    let _ = fs::remove_file(&temp);
                    format!("Cannot save the Maia license notice: {e}")
                })?;
        }
    }
    Ok(installed)
}
/// The file last checked against MODEL_SHA256 in this process, with its size and
/// modification time. Reloading an unchanged file skips the 42 MB hash; any change to
/// the file (size or time) makes it hash again.
static VERIFIED: std::sync::Mutex<Option<(PathBuf, u64, std::time::SystemTime)>> =
    std::sync::Mutex::new(None);
fn fingerprint(path: &Path) -> Option<(PathBuf, u64, std::time::SystemTime)> {
    let metadata = fs::metadata(path).ok()?;
    Some((
        path.to_path_buf(),
        metadata.len(),
        metadata.modified().ok()?,
    ))
}
fn install_verified(path: &Path) -> Result<bool, String> {
    let known = fingerprint(path);
    if known.is_some() && *VERIFIED.lock().unwrap_or_else(|e| e.into_inner()) == known {
        return Ok(true);
    }
    let installed = check_and_install(path)?;
    *VERIFIED.lock().unwrap_or_else(|e| e.into_inner()) =
        if installed { fingerprint(path) } else { None };
    Ok(installed)
}
fn check_and_install(path: &Path) -> Result<bool, String> {
    let verified = |p: &Path| -> Result<bool, String> {
        if fs::metadata(p).map(|m| m.len()).unwrap_or(0) != MODEL_SIZE {
            return Ok(false);
        }
        Ok(sha256_file(p)? == MODEL_SHA256)
    };
    if path.is_file() {
        if verified(path)? {
            return Ok(true);
        }
        log::warn!(target:"maia","Removing a Maia-2 model that failed its checksum");
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    let part = part_path(path);
    if part.is_file() {
        if verified(&part)? {
            fs::rename(&part, path).map_err(|e| e.to_string())?;
            return Ok(true);
        }
        if fs::metadata(&part).map(|m| m.len()).unwrap_or(0) >= MODEL_SIZE {
            let _ = fs::remove_file(&part);
            return Err("The Maia download was damaged. Try again.".into());
        }
    }
    Ok(false)
}
pub fn part_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

/// Small xorshift generator; move choice needs variety, not cryptographic randomness.
pub struct Random(u64);
impl Random {
    pub fn from_clock() -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9e37_79b9_7f4a_7c15);
        Self(seed | 1)
    }
    pub fn uniform(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
}
