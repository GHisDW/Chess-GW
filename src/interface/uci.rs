//! A minimal UCI (Universal Chess Interface) loop.
//!
//! Implemented commands: `uci`, `isready`, `ucinewgame`, `position`,
//! `go` (supports `depth N` and `movetime N`), `stop`, `quit`.
//!
//! NOT IMPLEMENTED: full `go` option set (wtime/btime/winc/binc clock-based
//! time management, `go infinite`, `ponder`), `setoption`. These are
//! reasonable near-term follow-ups once the foundational search is proven
//! correct (project spec Section 9: "If a feature is too large for the
//! first prototype, implement its interface and clearly mark it as NOT
//! IMPLEMENTED").

use crate::chess::board::Board;
use crate::chess::types::*;
use crate::memory::MatchMemory;
use crate::search::{SearchLimits, Searcher};
use std::io::{self, BufRead, Write};
use std::time::Duration;

pub fn run() {
    let stdin = io::stdin();
    let mut board = Board::startpos();
    // Default match memory budget: 64 MB. A real launch flow would collect
    // this from the user via the "match memory configuration" screen
    // (project spec Section 4/7) before sending `ucinewgame`; a `setoption`
    // hook to accept it over UCI is NOT IMPLEMENTED yet.
    let mut mem = MatchMemory::new(64, crate::hardware::detect_system_memory_available_mb());

    println!("id name ChessGW 0.1.0 (prototype)");
    println!("id author ChessGW Project");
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
                println!("id name ChessGW 0.1.0 (prototype)");
                println!("id author ChessGW Project");
                println!("uciok");
            }
            Some("isready") => println!("readyok"),
            Some("ucinewgame") => {
                board = Board::startpos();
                mem.tt.clear();
            }
            Some("position") => handle_position(&mut board, parts.collect::<Vec<_>>()),
            Some("go") => handle_go(&board, &mut mem, parts.collect::<Vec<_>>()),
            Some("stop") => { /* Cooperative stop between iterative-deepening depths only; see Searcher. */ }
            Some("quit") => break,
            Some("d") => println!("{}", board.to_fen()), // debug helper, not part of UCI proper
            _ => {}
        }
        io::stdout().flush().ok();
    }
}

fn handle_position(board: &mut Board, args: Vec<&str>) {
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
    if idx < args.len() && args[idx] == "moves" {
        idx += 1;
        for mv_str in &args[idx..] {
            if let Some(mv) = parse_uci_move(board, mv_str) {
                board.make_move(mv);
            } else {
                eprintln!("info string illegal or unparseable move: {mv_str}");
                break;
            }
        }
    }
}

fn parse_uci_move(board: &Board, text: &str) -> Option<Move> {
    let legal = crate::chess::movegen::generate_legal_moves(board);
    legal.into_iter().find(|m| m.to_uci() == text)
}

fn handle_go(board: &Board, mem: &mut MatchMemory, args: Vec<&str>) {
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

    let mut searcher = Searcher::new(&mut mem.tt);
    let result = searcher.search(board, SearchLimits { max_depth, move_time });
    match result.best_move {
        Some(mv) => println!("bestmove {}", mv.to_uci()),
        None => println!("bestmove 0000"),
    }
}
