use chessgw::chess::board::Board;
use chessgw::evaluation::{choose_plan, Plan};
use chessgw::learning::LearningStore;
use chessgw::opening_book::OpeningBook;
use chessgw::search::{SearchLimits, SearchOptions, Searcher, TranspositionTable};

#[test]
fn opening_book_has_startpos_choices_and_replies() {
    let book = OpeningBook::builtin();
    let start = Board::startpos();
    let first = book.candidates(&start);
    assert!(first.len() >= 3, "start position should have several book moves, got {}", first.len());
    let mut board = start.clone();
    let e4 = first.iter().find(|(m, _)| m.to_uci() == "e2e4").expect("e4 is in the book");
    board.make_move(e4.0);
    let replies = book.candidates(&board);
    assert!(replies.len() >= 3, "after 1.e4 black should have several book replies, got {}", replies.len());
}

#[test]
fn plan_follows_material_and_attack_pressure() {
    let start = Board::startpos();
    assert_eq!(choose_plan(&start), Plan::Balanced);

    // White is a queen up and the queen attacks the black king zone.
    let winning = Board::from_fen("6k1/5p1p/6Q1/8/8/8/5PPP/6K1 w - - 0 1").unwrap();
    assert_eq!(choose_plan(&winning), Plan::Offensive);

    // White is a queen down and the black queen attacks the white king.
    let losing = Board::from_fen("6k1/5ppp/8/8/8/6q1/5PPP/6K1 w - - 0 1").unwrap();
    assert_eq!(choose_plan(&losing), Plan::Defensive);
}

#[test]
fn learning_bonus_rewards_good_moves_and_penalises_bad_ones() {
    let dir = std::env::temp_dir().join("chessgw_learning_test");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("experience.tsv");
    let key = "6k1/5ppp/8/8/8/8/5PPP/R5K1 w - -";
    std::fs::write(&path, format!("{key}\ta1a8\t2\t0\n{key}\th2h4\t0\t3\n")).unwrap();
    let store = LearningStore::load(&path);
    assert!(store.bonus(key, "a1a8") > 0);
    assert!(store.bonus(key, "h2h4") < 0);
}

#[test]
fn search_reports_multiple_branches_with_replies() {
    let board = Board::startpos();
    let mut tt = TranspositionTable::with_capacity_entries(1 << 14);
    let mut searcher = Searcher::new(&mut tt);
    let opts = SearchOptions { multi_pv: 3, ..SearchOptions::default() };
    let result = searcher.search_with_options(&board, SearchLimits { max_depth: 2, move_time: None }, opts);
    assert!(result.lines.len() >= 2, "expected at least two branches");
    for line in &result.lines {
        assert!(!line.pv.is_empty(), "each branch needs a principal variation");
        assert_eq!(line.pv[0], line.mv);
    }
}

#[test]
fn root_avoids_repeating_a_previous_position() {
    // White is winning (rook up). Rd1-d8 is mate; the engine should not repeat.
    let board = Board::from_fen("6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1").unwrap();
    let mut tt = TranspositionTable::with_capacity_entries(1 << 14);
    let mut searcher = Searcher::new(&mut tt);
    let result = searcher.search(&board, SearchLimits { max_depth: 3, move_time: None });
    assert_eq!(result.best_move.map(|m| m.to_uci()), Some("d1d8".to_string()));
}
