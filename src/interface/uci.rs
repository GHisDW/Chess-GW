//! A minimal UCI (Universal Chess Interface) loop.
//!
//! Implemented commands: `uci`, `isready`, `ucinewgame`, `setoption`,
//! `position`, `go` (supports `depth N` and `movetime N`), `stop`, `quit`.
//!
//! Options:
//! - `OwnBook` (default true): use the built-in opening book, with variety.
//! - `MultiPV` (default 5): number of candidate move branches to report.
//! - `BookVariety` (default 40): centipawn window for picking among
//!   near-equal book moves.
//! - `Learning` (default true): use saved game experience at the root.

use crate::chess::board::Board;
use crate::chess::types::*;
use crate::evaluation::game_phase;
use crate::learning::LearningStore;
use crate::memory::MatchMemory;
use crate::opening_book::OpeningBook;
use crate::search::{SearchLimits, SearchOptions, Searcher};
use std::io::{self, BufRead, Write};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct Options {
    own_book: bool,
    multi_pv: usize,
    book_variety: i32,
    learning: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { own_book: true, multi_pv: 10, book_variety: 40, learning: true }
    }
}

pub fn run() {
    let stdin = io::stdin();
    let mut board = Board::startpos();
    // Default match memory budget: 256 MB.
    let mut mem = MatchMemory::new(256, crate::hardware::detect_system_memory_available_mb());
    let book = OpeningBook::builtin();
    let learning = LearningStore::load_default();
    let mut opts = Options::default();
    let mut history: Vec<u64> = vec![board.hash];
    // Positions of the current game, remembered even when the GUI only
    // sends `position fen ...` (no move list). This lets the engine avoid
    // repeating positions and drawing by threefold repetition.
    let mut session: Vec<u64> = vec![board.hash];
    let mut rng_state = seed_rng();

    eprintln!(
        "[chessgw] book positions: {}, experience entries: {}",
        book.len(),
        learning.len()
    );

    println!("id name ChessGW 0.8.0");
    println!("id author ChessGW Project");
    println!("option name OwnBook type check default true");
    println!("option name MultiPV type spin default 10 min 1 max 10");
    println!("option name BookVariety type spin default 40 min 0 max 200");
    println!("option name Learning type check default true");
    println!("uciok");
    io::stdout().flush().ok();

    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split_whitespace();
        match parts.next() {
            Some("uci") => {
                println!("id name ChessGW 0.8.0");
                println!("id author ChessGW Project");
                println!("option name OwnBook type check default true");
                println!("option name MultiPV type spin default 10 min 1 max 10");
                println!("option name BookVariety type spin default 40 min 0 max 200");
                println!("option name Learning type check default true");
                println!("uciok");
            }
            Some("isready") => println!("readyok"),
            Some("setoption") => {
                let tokens: Vec<&str> = line.split_whitespace().collect();
                let value = tokens
                    .iter()
                    .position(|t| *t == "value")
                    .map(|i| tokens[i + 1..].join(" "))
                    .unwrap_or_default();
                let name = tokens
                    .iter()
                    .position(|t| *t == "name")
                    .and_then(|i| {
                        let end = tokens[i + 1..].iter().position(|t| *t == "value").map(|o| i + 1 + o).unwrap_or(tokens.len());
                        Some(tokens[i + 1..end].join(" ").to_ascii_lowercase())
                    })
                    .unwrap_or_default();
                match name.as_str() {
                    "ownbook" => opts.own_book = !matches!(value.as_str(), "false" | "0"),
                    "multipv" => opts.multi_pv = value.parse::<usize>().unwrap_or(5).clamp(1, 10),
                    "bookvariety" => opts.book_variety = value.parse::<i32>().unwrap_or(40).clamp(0, 200),
                    "learning" => opts.learning = !matches!(value.as_str(), "false" | "0"),
                    _ => {}
                }
            }
            Some("ucinewgame") => {
                board = Board::startpos();
                history = vec![board.hash];
                session = vec![board.hash];
                mem.tt.clear();
                rng_state = seed_rng();
            }
            Some("position") => {
                handle_position(&mut board, &mut history, &mut session, parts.collect::<Vec<_>>());
            }
            Some("go") => {
                handle_go(&board, &history, &mut session, &mut mem, &book, &learning, &opts, &mut rng_state, parts.collect::<Vec<_>>());
                rng_state ^= rng_state << 13;
                rng_state ^= rng_state >> 7;
                rng_state ^= rng_state << 17;
            }
            Some("stop") => { /* searches are bounded by depth or movetime */ }
            Some("quit") => break,
            Some("d") => println!("{}", board.to_fen()), // debug helper, not part of UCI proper
            _ => {}
        }
        io::stdout().flush().ok();
    }
}

fn seed_rng() -> u64 {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0x9E3779B97F4A7C15);
    let pid = std::process::id() as u64;
    let mut s = nanos ^ (pid.wrapping_mul(0x9E3779B97F4A7C15));
    if s == 0 {
        s = 0x9E3779B97F4A7C15;
    }
    s
}

fn handle_position(board: &mut Board, history: &mut Vec<u64>, session: &mut Vec<u64>, args: Vec<&str>) {
    if args.is_empty() {
        return;
    }
    let mut idx = 0;
    if args[idx] == "startpos" {
        *board = Board::startpos();
        idx += 1;
    } else if args[idx] == "fen" {
        idx += 1;
        let fen_parts: Vec<&str> = args[idx..].iter().take_while(|a| **a != "moves").copied().collect();
        idx += fen_parts.len();
        match Board::from_fen(&fen_parts.join(" ")) {
            Ok(b) => *board = b,
            Err(e) => {
                eprintln!("info string invalid FEN: {e}");
                return;
            }
        }
    }
    history.clear();
    history.push(board.hash);
    let mut has_moves = false;
    if idx < args.len() && args[idx] == "moves" {
        has_moves = true;
        idx += 1;
        for mv_str in &args[idx..] {
            if let Some(mv) = parse_uci_move(board, mv_str) {
                board.make_move(mv);
                history.push(board.hash);
            } else {
                eprintln!("info string illegal or unparseable move: {mv_str}");
                break;
            }
        }
    }
    if has_moves {
        *session = history.clone();
    } else {
        let start_hash = Board::startpos().hash;
        if session.is_empty() || board.hash == start_hash {
            // New game from the standard start position.
            *session = vec![board.hash];
        } else if session.last() != Some(&board.hash) {
            session.push(board.hash);
        }
    }
}

fn parse_uci_move(board: &Board, text: &str) -> Option<Move> {
    let legal = crate::chess::movegen::generate_legal_moves(board);
    legal.into_iter().find(|m| m.to_uci() == text)
}

#[allow(clippy::too_many_arguments)]
fn handle_go(
    board: &Board,
    history: &[u64],
    session: &mut Vec<u64>,
    mem: &mut MatchMemory,
    book: &OpeningBook,
    learning: &LearningStore,
    opts: &Options,
    rng_state: &mut u64,
    args: Vec<&str>,
) {
    let mut max_depth = 6;
    let mut move_time = None;
    let mut i = 0;
    while i < args.len() {
        match args[i] {
            "depth" => {
                if let Some(d) = args.get(i + 1).and_then(|s| s.parse().ok()) {
                    max_depth = d;
                }
                i += 2;
            }
            "movetime" => {
                if let Some(ms) = args.get(i + 1).and_then(|s| s.parse().ok()) {
                    move_time = Some(Duration::from_millis(ms));
                }
                i += 2;
            }
            _ => i += 1,
        }
    }

    // Advance the seeded generator once per search so book variety changes.
    *rng_state ^= *rng_state << 13;
    *rng_state ^= *rng_state >> 7;
    *rng_state ^= *rng_state << 17;

    // Use the move list history when the GUI sent one; otherwise use the
    // per-game position session for repetition detection.
    let mut game_history: Vec<u64> = if history.len() > 1 {
        history.iter().copied().take(history.len().saturating_sub(1)).collect()
    } else {
        session.iter().copied().take(session.len().saturating_sub(1)).collect()
    };
    if game_history.is_empty() {
        game_history = session.iter().copied().take(session.len().saturating_sub(1)).collect();
    }
    // Never pass the current root position as an earlier history entry.
    while game_history.last() == Some(&board.hash) {
        game_history.pop();
    }
    let mut search_opts = SearchOptions {
        multi_pv: opts.multi_pv,
        history: game_history,
        rng_state: *rng_state,
        ..SearchOptions::default()
    };

    if opts.own_book {
        let candidates = book.candidates(board);
        if !candidates.is_empty() {
            let mut names: Vec<String> = Vec::new();
            for (_mv, name) in &candidates {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
            println!("info string book {}", names.join(" | "));
            search_opts.book_moves = candidates.iter().map(|(m, _)| *m).collect();
            search_opts.variety = opts.book_variety;
        }
    }

    if opts.learning && !learning.is_empty() {
        let key = board.key3();
        let legal = crate::chess::movegen::generate_legal_moves(board);
        let mut bonuses = Vec::new();
        for mv in legal {
            let b = learning.bonus(&key, &mv.to_uci());
            if b != 0 {
                bonuses.push((mv, b));
            }
        }
        if !bonuses.is_empty() {
            search_opts.root_bonus = bonuses;
        }
    }

    println!(
        "info string plan {} phase {}/24 experience {}",
        crate::evaluation::choose_plan(board).as_str(),
        game_phase(board),
        learning.len()
    );

    let mut searcher = Searcher::new(&mut mem.tt);
    let result = searcher.search_with_options(board, SearchLimits { max_depth, move_time }, search_opts);
    println!("info string plan_used {}", result.plan.as_str());
    match result.best_move {
        Some(mv) => {
            let mut scratch = board.clone();
            scratch.make_move(mv);
            if session.last() != Some(&scratch.hash) {
                session.push(scratch.hash);
            }
            println!("bestmove {}", mv.to_uci())
        }
        None => println!("bestmove 0000"),
    }
}
