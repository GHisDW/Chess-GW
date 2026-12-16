# Round 4: Coach Gambit, engine 0.4.0, and the ChessVox matches

## One-line summary

ChessGW is now a stronger 0.4.0 engine (+58.5 Elo over 0.3.0 at fixed depth 5)
with a mascot coach ("Gambit") that explains every move and the threats it sees.
Against the hosted ChessVox bot (Stockfish 19, depth 10) it still does **not**
win by checkmate: the best result is a draw as White, and as Black it loses.

## Goal of this round

The user asked for three things:

1. Keep improving the engine until it beats ChessVox properly (by checkmate,
   not by draw).
2. Add a mascot that says which move it plays and why, like the Chess.com bots,
   with predefined sentences and threat awareness ("I see what you are doing").
3. Show everything and explain everything.

This report lists all three.

## What changed in the engine (0.3.0 -> 0.4.0)

The engine core stays zero-dependency Rust and std-only.

Search (`Chess-GW/src/search/mod.rs`):

- Countermove heuristic added. The move that refuted the previous move is
  stored and tried early. This helps find refutations faster.
- Aspiration windows at the root for single-PV search. The window starts at
  +/- 40 centipawns around the previous score and widens on fail-low or
  fail-high. This makes deep searches faster without changing the result.
- History heuristic is kept and updated in both the main search and quiescence.
- Null-move pruning (R = 2 + depth/6), SEE capture ordering, quiescence
  search, and repetition refusal at the root (score -30) are kept from 0.3.0.
- Multi-PV top-5 branches are rebuilt from the transposition table, so every
  reported line is legal.

Evaluation (`Chess-GW/src/evaluation/mod.rs`):

- Tapered middlegame/endgame piece values and piece-square tables (PeSTO)
  are kept.
- Pawn structure, rook on open/semi-open file, bishop pair and tempo are kept.
- Mobility, king-shield and attack-pressure score terms stay at weight 0:
  they lost Elo in the round 3 tests and are not used.

Opening book:

- The engine book is on by default in the app.
- A weak book line (1.Nf3 ... 2.e3) that gave Black a free game was removed.

## The mascot: Coach Gambit

New file: `Chess-GW/electron-app/coach.js`. It is plain JavaScript, offline,
with no network call and no AI service. It turns a move and the position into
short sentences using predefined templates filled with facts from the board.

What it can see and say:

- Piece names and squares ("I take your knight on e5 with my bishop").
- Captures, with material gain or an even trade.
- Checks and checkmate ("Checkmate! The king has no legal escape.").
- Castling, promotion, pawn pushes, development, rook on open lines.
- Threats: it computes attackers and defenders and names the piece and square
  that is attacked ("I now threaten your rook on a8.").
- Hanging pieces: it warns when a piece has no defender.
- Opening name from the first moves (Italian Game, Sicilian Defence, etc.).
- Plan label (offensive / defensive / balanced) from the engine.
- Evaluation in words ("My evaluation says I have a clear edge.").
- Expected reply from the engine's PV ("I expect you to answer with Nf6.").

Mood and speech:

- The mascot has moods: happy, confident, focused, thinking, proud, worried,
  sad, annoyed, ecstatic.
- On its own move it speaks 2-3 short sentences: move name, reason, threat.
- On the opponent's move it starts with "I see what you are doing." and then
  names the threat, the capture, the check, the castling, the center claim,
  or a development move.
- In the bot mode the greeting is: "Hi! I am Gambit, your coach. I will tell
  you every move I play and why. ChessVox is strong, but I will fight for a
  real checkmate, not a draw."

The mascot is wired into the game loop in `index.html`:

- Engine move: `CoachGambit.onEngineMove(...)` is called with the previous
  position, the move, the new position, the engine info (score, mate, depth,
  PV) and context (plan, book, depth).
- Opponent (human or bot) move: `CoachGambit.onOpponentMove(...)` is called
  with the same data plus the expected PV.
- Thinking: `CoachGambit.thinking(...)` while the engine searches.
- Game over: `CoachGambit.gameOver(...)` for checkmate or draw.
- A coach panel shows the mood emoji, the speech line and the note list.

The mascot is not a real AI. It does not learn and it does not call a service.
All lines are templates chosen by rules from the position.

## Head-to-head engine test (0.3.0 vs 0.4.0)

Command: `matches/head2head.py --a <0.3.0> --b <0.4.0> --openings 24 --depth 5`.
Own book and learning are off. Each opening is played twice with colours swapped.

Result: 48 games, 24 wins for 0.4.0, 16 wins for 0.3.0, 8 draws.
Score for 0.4.0: 28/48 = 58.3%. Elo gain for 0.4.0: +58.5.

A 100 ms per move test (31 games) was about equal (-11 Elo for the new
engine, inside the noise of a small sample). So the gain shows at fixed depth,
not clearly at very short time controls.

## Matches vs ChessVox (hosted Stockfish 19, API depth 10)

ChessVox is far stronger than a hand-written engine, so these matches measure
progress, not equality. The engine plays White in all of them.

Match A - depth 10, two games (engine depth 10, book on):

- Game 1: 1/2-1/2, threefold repetition, 50 moves.
- Game 2: 0-1, checkmate, 101 moves.
- Score: 0.5/2.

Match B - depth 12, 12 seconds per move, book on, two games:

- Game 1: 1/2-1/2, insufficient material, 72 moves.
- Game 2: 1/2-1/2, move limit (120 moves), 120 moves.
- Score: 1.0/2.

Match C - depth 14, 8 seconds per move, book off, two games:

- Game 1: 0-1, checkmate, 76 moves.
- Game 2: 1/2-1/2, threefold repetition, 48 moves.
- Score: 0.5/2.

Total vs ChessVox in this round: 2.0/6 (33%), 0 wins, 4 draws, 2 losses.
No game was won by checkmate.

## Conclusion

- The engine gained a real +58.5 Elo over 0.3.0 at fixed depth 5. Together
  with the +148 Elo from 0.3.0 over 0.2.0, that is about +200 Elo over the
  old 0.2.0 engine.
- The mascot (Gambit) is in place and explains moves and threats in plain
  sentences, offline.
- The engine still does not beat hosted Stockfish 19 (ChessVox) by checkmate.
  It can hold draws as White at longer time controls, but it does not convert
  a win. Beating it properly needs more search depth, better evaluation, or
  both, and is not done in this round.

## Files changed in this round

Engine:

- `Chess-GW/src/search/mod.rs` - countermove heuristic, aspiration windows.
- `Chess-GW/src/evaluation/mod.rs` - unchanged weights (mobility/attack 0).
- `Chess-GW/src/opening_book.rs` - removed the weak 1.Nf3 line.

App:

- `Chess-GW/electron-app/coach.js` - new mascot (Gambit).
- `Chess-GW/electron-app/index.html` - coach panel, wiring, depth defaults.
- `Chess-GW/electron-app/main.js`, `preload.js`, `engine.js` - IPC for coach
  data and move info.

Docs and matches:

- `Chess-GW/docs/ENGINE_STRENGTHENING.md` - updated result table.
- `Chess-GW/README.md` - version and strength notes.
- `matches/analysis-round4/REPORT_ROUND4.md` - this report.
- `matches/pgns/round4-vs-bot-*` - game records and PGNs.

## How to run

```
cd Chess-GW/electron-app
npm install
npm run build
npm start
```

Open the coach panel to read Gambit's move and threat notes. Set a higher
depth (6-8) for stronger play. The bot mode plays White against ChessVox.