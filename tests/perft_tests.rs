//! Validates move generation against perft counts for the standard starting
//! position. These exact counts (1, 20, 400, 8902, 197281, 4865609, ...) are
//! widely published and independently reproducible reference values for
//! chess move generators (e.g. the Chess Programming Wiki's "Perft Results"
//! page) — they are not specific to this engine. A mismatch here means a
//! move-generation bug, which is exactly what perft is designed to catch.
//!
//! Depths 5+ are CPU-expensive for a mailbox-based, make/unmake-filtered
//! generator; they are included but ignored by default so the normal test
//! suite stays fast. Run them explicitly with:
//!   cargo test --release -- --ignored

use chessgw::chess::board::Board;
use chessgw::chess::perft::perft;

#[test]
fn perft_startpos_depth_1() {
    let board = Board::startpos();
    assert_eq!(perft(&board, 1), 20);
}

#[test]
fn perft_startpos_depth_2() {
    let board = Board::startpos();
    assert_eq!(perft(&board, 2), 400);
}

#[test]
fn perft_startpos_depth_3() {
    let board = Board::startpos();
    assert_eq!(perft(&board, 3), 8_902);
}

#[test]
fn perft_startpos_depth_4() {
    let board = Board::startpos();
    assert_eq!(perft(&board, 4), 197_281);
}

#[test]
#[ignore] // expensive; run with `cargo test --release -- --ignored`
fn perft_startpos_depth_5() {
    let board = Board::startpos();
    assert_eq!(perft(&board, 5), 4_865_609);
}

/// "Kiwipete" — a well-known perft stress position exercising castling,
/// en passant, and promotions all at once (also from the Chess Programming
/// Wiki's standard perft test suite).
#[test]
fn perft_kiwipete_depth_1() {
    let board =
        Board::from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1").unwrap();
    assert_eq!(perft(&board, 1), 48);
}

#[test]
fn perft_kiwipete_depth_2() {
    let board =
        Board::from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1").unwrap();
    assert_eq!(perft(&board, 2), 2_039);
}

#[test]
#[ignore]
fn perft_kiwipete_depth_3() {
    let board =
        Board::from_fen("r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1").unwrap();
    assert_eq!(perft(&board, 3), 97_862);
}
