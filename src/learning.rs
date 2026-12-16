//! Game experience: move-quality results saved from reviewed games.
//!
//! The file `data/learning/experience.tsv` has one line per
//! (position key, move):
//!
//! ```text
//! <position key>\t<uci move>\t<good count>\t<bad count>
//! ```
//!
//! The position key is the first three FEN fields (piece placement, side to
//! move, castling rights). The training tool (`matches/train_engine.py`)
//! reviews every saved game, labels the engine's moves and updates these
//! counts. At the root, the UCI layer adds a small bonus for moves that
//! were good in this position before and a larger penalty for moves that
//! were mistakes or blunders. This is plain tabular experience, not a
//! neural network.

use std::collections::HashMap;
use std::path::Path;

pub const DEFAULT_PATH: &str = "data/learning/experience.tsv";

pub struct LearningStore {
    stats: HashMap<String, HashMap<String, (i32, i32)>>,
    entries: usize,
}

impl LearningStore {
    pub fn empty() -> Self {
        LearningStore { stats: HashMap::new(), entries: 0 }
    }

    /// Look for the experience file relative to the working directory and
    /// to the engine binary, so it is found from the repo root (matches),
    /// from `electron-app/` (desktop app) and from `target/release/`.
    pub fn load_default() -> Self {
        let mut candidates: Vec<std::path::PathBuf> = vec![
            std::path::PathBuf::from(DEFAULT_PATH),
            std::path::PathBuf::from("../data/learning/experience.tsv"),
            std::path::PathBuf::from("Chess-GW/data/learning/experience.tsv"),
        ];
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("../../data/learning/experience.tsv"));
                candidates.push(dir.join("data/learning/experience.tsv"));
            }
        }
        for path in candidates {
            if path.exists() {
                return Self::load(path);
            }
        }
        Self::empty()
    }

    pub fn load<P: AsRef<Path>>(path: P) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::empty();
        };
        let mut store = Self::empty();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let parts: Vec<&str> = line.split('\t').collect();
            if parts.len() < 4 {
                continue;
            }
            let key = parts[0].to_string();
            let mv = parts[1].to_ascii_lowercase();
            let good: i32 = parts[2].parse().unwrap_or(0);
            let bad: i32 = parts[3].parse().unwrap_or(0);
            if good == 0 && bad == 0 {
                continue;
            }
            store.stats.entry(key).or_default().insert(mv, (good, bad));
            store.entries += 1;
        }
        store
    }

    pub fn len(&self) -> usize {
        self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries == 0
    }

    /// Root score adjustment in centipawns for a move in a position.
    pub fn bonus(&self, key: &str, move_uci: &str) -> i32 {
        let Some(moves) = self.stats.get(key) else { return 0 };
        let Some(&(good, bad)) = moves.get(move_uci) else { return 0 };
        (good * 8 - bad * 24).clamp(-120, 40)
    }
}
