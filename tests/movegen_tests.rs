use chessgw::chess::board::Board;
use chessgw::chess::movegen::{game_status, generate_legal_moves, in_check, GameStatus};
use chessgw::chess::types::Color;

#[test]
fn startpos_has_twenty_legal_moves() {
    let board = Board::startpos();
    assert_eq!(generate_legal_moves(&board).len(), 20);
}

#[test]
fn fools_mate_is_detected_as_checkmate() {
    // 1. f3 e5 2. g4 Qh4#
    let mut board = Board::startpos();
    let moves = ["f2f3", "e7e5", "g2g4", "d8h4"];
    for mv_str in moves {
        let legal = generate_legal_moves(&board);
        let mv = legal.into_iter().find(|m| m.to_uci() == mv_str).expect("move should be legal");
        board.make_move(mv);
    }
    assert_eq!(game_status(&board), GameStatus::Checkmate(Color::White));
}

#[test]
fn stalemate_position_is_detected() {
    // Classic stalemate study: Black to move, no legal moves, not in check.
    let board = Board::from_fen("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1").unwrap();
    assert!(!in_check(&board, Color::Black));
    assert_eq!(game_status(&board), GameStatus::Stalemate);
}

#[test]
fn en_passant_capture_is_legal_and_executes_correctly() {
    // White pawn e5, Black plays d7-d5, White may capture en passant e5xd6.
    let mut board = Board::from_fen("4k3/3p4/8/4P3/8/8/8/4K3 b - - 0 1").unwrap();
    let mv = generate_legal_moves(&board).into_iter().find(|m| m.to_uci() == "d7d5").unwrap();
    board.make_move(mv);
    assert_eq!(board.en_passant.map(|s| chessgw::chess::types::square_name(s)), Some("d6".to_string()));

    let ep = generate_legal_moves(&board).into_iter().find(|m| m.to_uci() == "e5d6").expect("en passant capture should be legal");
    board.make_move(ep);
    // The captured black pawn (which was on d5) must be gone.
    let d5 = chessgw::chess::types::parse_square("d5").unwrap();
    assert!(board.squares[d5 as usize].is_none());
}

#[test]
fn castling_kingside_moves_both_king_and_rook() {
    let mut board = Board::from_fen("4k3/8/8/8/8/8/8/4K2R w K - 0 1").unwrap();
    let mv = generate_legal_moves(&board).into_iter().find(|m| m.to_uci() == "e1g1").expect("kingside castle should be legal");
    board.make_move(mv);
    let g1 = chessgw::chess::types::parse_square("g1").unwrap();
    let f1 = chessgw::chess::types::parse_square("f1").unwrap();
    assert!(board.squares[g1 as usize].is_some());
    assert!(board.squares[f1 as usize].is_some());
}

#[test]
fn cannot_castle_through_check() {
    // Black rook on f8 attacks f1, which the king must pass through to castle kingside.
    let board = Board::from_fen("4k3/8/8/8/8/8/8/4K2R w K - 0 1").unwrap();
    // Sanity baseline (no attacker) already covered above; now add the attacker:
    let board2 = Board::from_fen("5r1k/8/8/8/8/8/8/4K2R w K - 0 1").unwrap();
    let can_castle_without_attacker = generate_legal_moves(&board).iter().any(|m| m.to_uci() == "e1g1");
    let can_castle_with_attacker = generate_legal_moves(&board2).iter().any(|m| m.to_uci() == "e1g1");
    assert!(can_castle_without_attacker);
    assert!(!can_castle_with_attacker);
}

#[test]
fn pawn_promotes_to_all_four_piece_choices() {
    let board = Board::from_fen("4k3/P7/8/8/8/8/8/4K3 w - - 0 1").unwrap();
    let promos: Vec<String> = generate_legal_moves(&board)
        .into_iter()
        .filter(|m| m.from == chessgw::chess::types::parse_square("a7").unwrap())
        .map(|m| m.to_uci())
        .collect();
    assert!(promos.contains(&"a7a8q".to_string()));
    assert!(promos.contains(&"a7a8r".to_string()));
    assert!(promos.contains(&"a7a8b".to_string()));
    assert!(promos.contains(&"a7a8n".to_string()));
}

#[test]
fn fen_round_trip_preserves_position() {
    let fen = "r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1";
    let board = Board::from_fen(fen).unwrap();
    assert_eq!(board.to_fen(), fen);
}

#[test]
fn king_cannot_move_into_check() {
    // Black king on e8, white rook on e1 controls the entire e-file.
    let board = Board::from_fen("4k3/8/8/8/8/8/8/4R1K1 b - - 0 1").unwrap();
    let illegal = generate_legal_moves(&board).iter().any(|m| m.to_uci() == "e8e7");
    assert!(!illegal, "king must not be able to move into a square attacked by the rook");
}
