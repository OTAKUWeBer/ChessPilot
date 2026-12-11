//! Human mode: Maia-2 chooses the move a player at the chosen rating would make; Stockfish
//! supplies legal moves and vetoes moves that throw away a piece or walk into mate.
use crate::{
    controller::{Analyzer, History},
    engine::{Analysis, EngineService, Score},
    maia::{sample, MaiaModel, Random},
};
use std::sync::atomic::AtomicBool;

/// A move is a big blunder when it loses at least this much (centipawns) against Stockfish's
/// best move and does not leave the player clearly winning anyway.
pub const BLUNDER_LOSS: i32 = 300;
/// How many of Maia's likeliest moves to try before falling back to Stockfish's move.
const CANDIDATES: usize = 4;
/// Maia-2 was not trained on the first ten plies, so there its odds are only a guide:
/// ChessPilot picks among its top moves that Stockfish rates as sound openings.
pub const OPENING_PLIES: u32 = 10;
const OPENING_CANDIDATES: usize = 8;
pub const OPENING_LOSS: i32 = 50;

/// Plies played so far, from the FEN's full-move number and side to move.
pub fn ply(fen: &str) -> u32 {
    let mut fields = fen.split_whitespace().skip(1);
    let black = fields.next() == Some("b");
    let full: u32 = fields
        .nth(3)
        .and_then(|n| n.parse().ok())
        .unwrap_or(1)
        .max(1);
    2 * (full - 1) + u32::from(black)
}

/// True only for positions that really look like the first ten plies. A captured board
/// has no move history (its FEN says move 1), so a full-move count alone would treat
/// a captured middlegame as an opening; also require nearly all pieces on the board.
pub fn in_opening(fen: &str) -> bool {
    let pieces = fen
        .split_whitespace()
        .next()
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_alphabetic)
        .count();
    ply(fen) < OPENING_PLIES && pieces >= 30
}

/// One number per score from the mover's view; mates rank above any material.
pub fn value(score: Option<Score>) -> i32 {
    match score {
        None => 0,
        Some(Score::Centipawns(n)) => n,
        Some(Score::Mate(n)) if n > 0 => 100_000 - n,
        Some(Score::Mate(n)) => -100_000 - n,
    }
}
/// Turn the opponent's score after our move into our score for that move.
pub fn after_our_move(reply: Option<Score>) -> Option<Score> {
    reply.map(|score| match score {
        Score::Centipawns(n) => Score::Centipawns(-n),
        // The opponent is mated now (0) or later (-n): we mate in n + 1.
        Score::Mate(n) if n <= 0 => Score::Mate(1 - n),
        Score::Mate(n) => Score::Mate(-n),
    })
}
pub fn is_blunder(best: i32, chosen: i32) -> bool {
    best.saturating_sub(chosen) >= BLUNDER_LOSS && chosen < BLUNDER_LOSS
}

pub fn rating_label(rating: u32) -> String {
    match rating {
        0..=1099 => "under 1100".into(),
        2000.. => "2000+".into(),
        r => r.to_string(),
    }
}

pub struct HumanPlayer<'a> {
    pub engine: &'a mut EngineService,
    pub model: &'a mut MaiaModel,
    pub rating: u32,
    /// Depth of the Stockfish safety check (kept low: it is a veto, not the move choice).
    pub check_depth: u32,
    pub random: Random,
    /// Receives a one-line summary of each choice for the move details.
    pub report: &'a mut dyn FnMut(String),
}
impl HumanPlayer<'_> {
    /// The position after `mv` and Stockfish's score for it from our side.
    fn after(
        &mut self,
        fen: &str,
        mv: &str,
        best: &Analysis,
        cancelled: &AtomicBool,
    ) -> Result<(String, Option<Score>), String> {
        if best.best_move.as_deref() == Some(mv) {
            if let Some(after) = &best.updated_fen {
                return Ok((after.clone(), best.score));
            }
        }
        let after = self
            .engine
            .position_after(fen, mv, cancelled)
            .map_err(|e| e.to_string())?;
        let reply = self
            .engine
            .get_best_move(
                self.check_depth.saturating_sub(1).max(1),
                &after,
                cancelled,
                |_, _| {},
            )
            .map_err(|e| e.to_string())?;
        Ok((after, after_our_move(reply.score)))
    }
}
impl Analyzer for HumanPlayer<'_> {
    fn analyze(
        &mut self,
        _depth: u32,
        fen: &str,
        cancelled: &AtomicBool,
        progress: &mut dyn FnMut(u32, Option<Score>),
    ) -> Result<Analysis, String> {
        let legal = self
            .engine
            .legal_moves(fen, cancelled)
            .map_err(|e| e.to_string())?;
        let best = self
            .engine
            .get_best_move(self.check_depth, fen, cancelled, &mut *progress)
            .map_err(|e| e.to_string())?;
        if legal.is_empty() || best.best_move.is_none() {
            // Mate or stalemate on the board: Stockfish's result says which.
            return Ok(best);
        }
        let prediction = self.model.predict(fen, &legal, self.rating, self.rating)?;
        let odds = prediction.odds;
        let best_value = value(best.score);
        let top: Vec<_> = odds
            .iter()
            .take(3)
            .map(|(m, p)| format!("{m} {:.0}%", p * 100.0))
            .collect();
        let summary = format!("Maia {}: {}", rating_label(self.rating), top.join(", "));
        let chosen = |mv: &str, after: String, score: Option<Score>| Analysis {
            best_move: Some(mv.to_owned()),
            updated_fen: Some(after),
            score,
            depth: best.depth,
            stopped: false,
        };
        if in_opening(fen) {
            let mut pool = Vec::new();
            let favourites = (0..odds.len().min(OPENING_CANDIDATES)).chain(
                odds.iter()
                    .position(|m| best.best_move.as_deref() == Some(&m.0)),
            );
            let mut seen = Vec::new();
            for i in favourites {
                if seen.contains(&i) {
                    continue;
                }
                seen.push(i);
                let (after, score) = self.after(fen, &odds[i].0, &best, cancelled)?;
                if best_value.saturating_sub(value(score)) <= OPENING_LOSS {
                    // Square roots flatten Maia's untrained opening odds a little.
                    pool.push((i, after, score, f64::from(odds[i].1).sqrt()));
                }
            }
            if pool.is_empty() {
                (self.report)(summary);
                return Ok(best);
            }
            let total: f64 = pool.iter().map(|c| c.3).sum();
            let mut target = self.random.uniform() * total;
            let pick = pool
                .iter()
                .position(|c| {
                    target -= c.3;
                    target < 0.0
                })
                .unwrap_or(0);
            let (i, after, score, _) = pool.swap_remove(pick);
            (self.report)(format!("{summary} (opening)"));
            return Ok(chosen(&odds[i].0, after, score));
        }
        let first = sample(&odds, self.random.uniform());
        let order = std::iter::once(first)
            .chain((0..odds.len()).filter(|&i| i != first))
            .take(CANDIDATES);
        for i in order {
            let mv = &odds[i].0;
            if best.best_move.as_deref() == Some(mv.as_str()) {
                (self.report)(summary);
                return Ok(best);
            }
            let (after, score) = self.after(fen, mv, &best, cancelled)?;
            if is_blunder(best_value, value(score)) {
                log::info!(target:"maia","Skipped {mv}: Stockfish {best_value} vs {}", value(score));
                continue;
            }
            (self.report)(summary);
            return Ok(chosen(mv, after, score));
        }
        (self.report)(format!(
            "{summary}. Its likely moves lost material, so Stockfish's move was played."
        ));
        Ok(best)
    }
    fn reconcile_reply(
        &mut self,
        before: &str,
        observed: &str,
        cancelled: &AtomicBool,
    ) -> Result<Option<String>, String> {
        Analyzer::reconcile_reply(&mut *self.engine, before, observed, cancelled)
    }
}
impl History for HumanPlayer<'_> {
    fn has_legal_moves(&mut self, fen: &str, cancelled: &AtomicBool) -> Result<bool, String> {
        History::has_legal_moves(&mut *self.engine, fen, cancelled)
    }
}

/// Lets the move loop drive either engine through one type.
pub enum Player<'a, 'b> {
    Stockfish(&'a mut EngineService),
    Human(&'a mut HumanPlayer<'b>),
}
impl Analyzer for Player<'_, '_> {
    fn analyze(
        &mut self,
        depth: u32,
        fen: &str,
        cancelled: &AtomicBool,
        progress: &mut dyn FnMut(u32, Option<Score>),
    ) -> Result<Analysis, String> {
        match self {
            Player::Stockfish(e) => Analyzer::analyze(&mut **e, depth, fen, cancelled, progress),
            Player::Human(h) => h.analyze(depth, fen, cancelled, progress),
        }
    }
    fn reconcile_reply(
        &mut self,
        before: &str,
        observed: &str,
        cancelled: &AtomicBool,
    ) -> Result<Option<String>, String> {
        match self {
            Player::Stockfish(e) => {
                Analyzer::reconcile_reply(&mut **e, before, observed, cancelled)
            }
            Player::Human(h) => h.reconcile_reply(before, observed, cancelled),
        }
    }
}
impl History for Player<'_, '_> {
    fn has_legal_moves(&mut self, fen: &str, cancelled: &AtomicBool) -> Result<bool, String> {
        match self {
            Player::Stockfish(e) => History::has_legal_moves(&mut **e, fen, cancelled),
            Player::Human(h) => h.has_legal_moves(fen, cancelled),
        }
    }
}
