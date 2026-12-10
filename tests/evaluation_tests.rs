use chessgw::chess::board::Board;
use chessgw::evaluation::evaluate_white_perspective;

#[test]
fn startpos_is_materially_balanced() {
    let board = Board::startpos();
    // Startpos is symmetric, so White's perspective score should be exactly zero:
    // material, piece-square tables, mobility, and pawn structure all cancel out.
    assert_eq!(evaluate_white_perspective(&board), 0);
}

#[test]
fn missing_black_queen_strongly_favors_white() {
    let board = Board::from_fen("rnb1kbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1").unwrap();
    assert!(evaluate_white_perspective(&board) > 800, "removing a queen should swing the evaluation heavily");
}

#[test]
fn bishop_pair_bonus_is_applied() {
    let with_pair = Board::from_fen("4k3/8/8/8/8/8/8/2B1KB2 w - - 0 1").unwrap();
    let without_pair = Board::from_fen("4k3/8/8/8/8/8/8/3BK3 w - - 0 1").unwrap();
    let diff = evaluate_white_perspective(&with_pair) - evaluate_white_perspective(&without_pair);
    // Should be roughly one bishop's material (330) plus the 30cp bishop-pair bonus,
    // modulated by piece-square table placement differences.
    assert!(diff > 330, "two bishops should be worth more than one bishop plus a flat difference");
}
