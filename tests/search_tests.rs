use chessgw::chess::board::Board;
use chessgw::search::{SearchLimits, Searcher, TranspositionTable};

#[test]
fn finds_back_rank_mate_in_one() {
    // White to move: Rd8 is mate (black king boxed in by its own pawns).
    let board = Board::from_fen("6k1/5ppp/8/8/8/8/8/3R2K1 w - - 0 1").unwrap();
    let mut tt = TranspositionTable::with_capacity_entries(1 << 14);
    let mut searcher = Searcher::new(&mut tt);
    let result = searcher.search(&board, SearchLimits { max_depth: 3, move_time: None });
    assert_eq!(result.best_move.map(|m| m.to_uci()), Some("d1d8".to_string()));
}

#[test]
fn search_does_not_panic_with_very_few_legal_moves() {
    let board = Board::from_fen("7k/8/6K1/8/8/8/8/7R w - - 0 1").unwrap();
    let mut tt = TranspositionTable::with_capacity_entries(1 << 10);
    let mut searcher = Searcher::new(&mut tt);
    let result = searcher.search(&board, SearchLimits { max_depth: 2, move_time: None });
    assert!(result.best_move.is_some());
}
