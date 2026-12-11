//! ChessGW engine entry point.
//!
//! Usage:
//!   chessgw-engine                 Start the UCI loop (for use with any UCI-compatible GUI).
//!   chessgw-engine perft <depth>   Run perft from the standard starting position and print the count.
//!   chessgw-engine hardware        Print the hardware detection summary and exit.

use chessgw::chess::board::Board;
use chessgw::chess::perft::perft;
use chessgw::hardware;
use chessgw::interface;
use chessgw::training;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("perft") => {
            let depth: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(4);
            let board = Board::startpos();
            let start = std::time::Instant::now();
            let nodes = perft(&board, depth);
            println!("perft({depth}) = {nodes} nodes in {:?}", start.elapsed());
        }
        Some("hardware") => {
            println!("{}", hardware::summary());
        }
        Some("train") => {
            let iterations: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
            let games_per_match: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(2);
            training::train(iterations, games_per_match);
        }
        _ => {
            interface::uci::run();
        }
    }
}
