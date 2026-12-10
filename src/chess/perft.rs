//! Perft: counts the number of leaf nodes reachable in N plies from a
//! position. This is the standard way to validate a move generator — the
//! counts for the standard starting position are well known and published,
//! and any divergence pinpoints a move-generation bug. See
//! tests/perft_tests.rs for the actual assertions against known values.

use super::board::Board;
use super::movegen::generate_legal_moves;

pub fn perft(board: &Board, depth: u32) -> u64 {
    if depth == 0 {
        return 1;
    }
    let moves = generate_legal_moves(board);
    if depth == 1 {
        return moves.len() as u64;
    }
    let mut scratch = board.clone();
    let mut nodes = 0u64;
    for mv in moves {
        let undo = scratch.make_move(mv);
        nodes += perft(&scratch, depth - 1);
        scratch.unmake_move(undo);
    }
    nodes
}
