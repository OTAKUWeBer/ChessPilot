//! Model class mappings and detection-to-board conversion.
use crate::{board::BoardGeometry, fen::flip_board, Color};

pub const CHESSBOARD_CLASS_ID: u8 = 12;
pub const CLASS_TO_FEN: [char; 12] = ['p', 'r', 'n', 'b', 'q', 'k', 'P', 'R', 'N', 'B', 'Q', 'K'];
pub const PROMOTION_PIECE_IDS: [u8; 4] = [10, 7, 9, 8];
pub const PROMOTION_PIECE_IDS_BLACK: [u8; 4] = [4, 1, 3, 2];

#[derive(Debug, Clone, Copy)]
pub struct Detection {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub confidence: f64,
    pub class_id: u8,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DetectedBoard {
    pub geometry: BoardGeometry,
    pub fen: String,
}

pub fn get_fen_from_position(
    color: Color,
    boxes: &[Detection],
) -> Result<Option<DetectedBoard>, String> {
    let Some(board) = boxes.iter().find(|b| b.class_id == CHESSBOARD_CLASS_ID) else {
        return Ok(None);
    };
    let geometry = BoardGeometry::new(board.x, board.y, board.width / 8.0)?;
    let mut grid = [[' '; 8]; 8];
    let mut confidence = [[0.0; 8]; 8];
    for b in boxes.iter().filter(|b| b.class_id != CHESSBOARD_CLASS_ID) {
        if [b.x, b.y, b.width, b.height, b.confidence]
            .iter()
            .any(|v| !v.is_finite())
            || b.width < 0.0
            || b.height < 0.0
        {
            return Err("Invalid detection coordinates".into());
        }
        let col = ((b.x + b.width / 2.0 - board.x) / geometry.square_size).floor();
        let row = ((b.y + b.height / 2.0 - board.y) / geometry.square_size).floor();
        if !(0.0..8.0).contains(&col) || !(0.0..8.0).contains(&row) {
            continue;
        }
        let (col, row) = (col as usize, row as usize);
        if b.confidence > confidence[row][col] {
            grid[row][col] = *CLASS_TO_FEN
                .get(b.class_id as usize)
                .ok_or("Unknown piece class")?;
            confidence[row][col] = b.confidence;
        }
    }
    if grid.iter().flatten().filter(|&&p| p == 'K').count() != 1
        || grid.iter().flatten().filter(|&&p| p == 'k').count() != 1
    {
        return Ok(None);
    }
    let mut rows = Vec::new();
    for row in grid {
        let mut text = String::new();
        let mut empty = 0u8;
        for cell in row {
            if cell == ' ' {
                empty += 1;
            } else {
                if empty > 0 {
                    text.push(char::from(b'0' + empty));
                    empty = 0;
                }
                text.push(cell);
            }
        }
        if empty > 0 {
            text.push(char::from(b'0' + empty));
        }
        rows.push(text);
    }
    // The caller supplies active color; pixels alone do not establish move history.
    let mut fen = format!("{} {} - - 0 1", rows.join("/"), color.fen());
    if color == Color::Black {
        fen = flip_board(&fen)?;
    }
    Ok(Some(DetectedBoard { geometry, fen }))
}

/// Whose pieces sit at the bottom of the screen. Chess sites and apps show the board
/// from the player's side, so this is the player's color. `None` when the board cannot
/// tell, such as a late endgame with the kings in the middle.
pub fn bottom_color(boxes: &[Detection]) -> Result<Option<Color>, String> {
    // Reading as White keeps the rows in screen order: row 0 is the top.
    let Some(board) = get_fen_from_position(Color::White, boxes)? else {
        return Ok(None);
    };
    let placement = board.fen.split(' ').next().unwrap_or_default();
    let (mut white, mut black) = ((0.0, 0u32), (0.0, 0u32));
    for (row, rank) in placement.split('/').enumerate() {
        for piece in rank.chars().filter(char::is_ascii_alphabetic) {
            let side = if piece.is_ascii_uppercase() {
                &mut white
            } else {
                &mut black
            };
            side.0 += row as f64;
            side.1 += 1;
        }
    }
    if white.1 < MIN_PIECES_FOR_COLOR || black.1 < MIN_PIECES_FOR_COLOR {
        return Ok(None);
    }
    // Rows the White army sits below the Black one: 6 at the start, 3 to 5 in most
    // middlegames, near 0 once the pieces mix.
    let gap = white.0 / f64::from(white.1) - black.0 / f64::from(black.1);
    Ok(if gap >= MIN_ROW_GAP {
        Some(Color::White)
    } else if gap <= -MIN_ROW_GAP {
        Some(Color::Black)
    } else {
        None
    })
}
const MIN_PIECES_FOR_COLOR: u32 = 3;
const MIN_ROW_GAP: f64 = 2.0;

#[cfg(test)]
mod tests {
    use super::*;
    fn boxes(rows: [&str; 8]) -> Vec<Detection> {
        let mut out = vec![Detection {
            x: 0.0,
            y: 0.0,
            width: 800.0,
            height: 800.0,
            confidence: 0.9,
            class_id: CHESSBOARD_CLASS_ID,
        }];
        for (row, text) in rows.iter().enumerate() {
            for (col, piece) in text.chars().enumerate() {
                if let Some(class) = CLASS_TO_FEN.iter().position(|&p| p == piece) {
                    out.push(Detection {
                        x: col as f64 * 100.0 + 10.0,
                        y: row as f64 * 100.0 + 10.0,
                        width: 80.0,
                        height: 80.0,
                        confidence: 0.9,
                        class_id: class as u8,
                    });
                }
            }
        }
        out
    }
    #[test]
    fn finds_the_side_at_the_bottom() {
        let white = boxes([
            "rnbqkbnr", "pppppppp", "........", "........", "........", "........", "PPPPPPPP",
            "RNBQKBNR",
        ]);
        assert_eq!(bottom_color(&white).unwrap(), Some(Color::White));
        let black = boxes([
            "RNBKQBNR", "PPPPPPPP", "........", "........", "........", "........", "pppppppp",
            "rnbkqbnr",
        ]);
        assert_eq!(bottom_color(&black).unwrap(), Some(Color::Black));
        // A middlegame seen from Black's side.
        let middlegame = boxes([
            "..KR...R", "PPP..PPP", "..N.B...", "...P....", "...pn...", "..n..p..", "pp...bpp",
            "r..q.rk.",
        ]);
        assert_eq!(bottom_color(&middlegame).unwrap(), Some(Color::Black));
    }
    #[test]
    fn asks_when_the_board_cannot_tell() {
        let endgame = boxes([
            "........", "........", "...k.p..", "..P.....", ".....K..", "........", "........",
            "........",
        ]);
        assert_eq!(bottom_color(&endgame).unwrap(), None);
        let mixed = boxes([
            "........", "..r..K..", ".p...P..", "...N.p..", "..P.n...", ".k...R..", "........",
            "........",
        ]);
        assert_eq!(bottom_color(&mixed).unwrap(), None);
        assert_eq!(bottom_color(&[]).unwrap(), None);
    }
    #[test]
    fn kings_orientation_confidence_and_missing_board() {
        let detection = |x, y, width, height, class_id| Detection {
            x,
            y,
            width,
            height,
            class_id,
            confidence: 0.95,
        };
        let mut boxes = vec![
            detection(0.0, 0.0, 800.0, 800.0, 12),
            detection(410.0, 10.0, 80.0, 80.0, 5),
            detection(410.0, 710.0, 80.0, 80.0, 11),
        ];
        assert_eq!(
            get_fen_from_position(Color::White, &boxes)
                .unwrap()
                .unwrap()
                .fen,
            "4k3/8/8/8/8/8/8/4K3 w - - 0 1"
        );
        assert_eq!(
            get_fen_from_position(Color::Black, &boxes)
                .unwrap()
                .unwrap()
                .fen,
            "3K4/8/8/8/8/8/8/3k4 b - - 0 1"
        );
        assert!(get_fen_from_position(Color::White, &[]).unwrap().is_none());
        boxes.push(Detection {
            confidence: 0.99,
            ..detection(410.0, 10.0, 80.0, 80.0, 4)
        });
        assert!(get_fen_from_position(Color::White, &boxes)
            .unwrap()
            .is_none());
    }
}
