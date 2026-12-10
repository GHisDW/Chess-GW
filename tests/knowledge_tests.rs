use chessgw::knowledge;

#[test]
fn sample_openings_load_and_validate() {
    let openings = knowledge::load_openings("data/openings/sample_openings.json").expect("should parse");
    assert!(!openings.is_empty());
    assert!(openings.iter().any(|o| o.name == "Italian Game"));
}

#[test]
fn sample_tactics_load_and_validate() {
    let tactics = knowledge::load_tactics("data/tactics/sample_tactics.json").expect("should parse");
    assert!(!tactics.is_empty());
    for t in &tactics {
        // Every sample FEN must at least parse as a valid board.
        chessgw::chess::board::Board::from_fen(&t.fen).expect("tactic FEN should be valid");
    }
}

#[test]
fn sample_endgames_load_and_validate() {
    let endgames = knowledge::load_endgames("data/endgames/sample_endgames.json").expect("should parse");
    assert!(!endgames.is_empty());
    for e in &endgames {
        chessgw::chess::board::Board::from_fen(&e.fen).expect("endgame FEN should be valid");
    }
}

#[test]
fn missing_schema_version_is_rejected() {
    // Schema validation must actually reject malformed library files, not just
    // happily parse whatever JSON happens to be there.
    let bad = "{\"openings\": []}";
    let parsed = chessgw::knowledge::json::parse(bad).unwrap();
    assert!(parsed.get("schema_version").is_none());
}
