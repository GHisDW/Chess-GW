# ChessGW

An offline, formula-driven chess engine written in Rust, with a desktop app
(Electron) that opens as one window. No web server, no browser tab.

- **Play** the engine as White.
- **Watch** the engine play itself live, move by move.
- **Challenge** ChessVox, a hosted Stockfish bot, and watch ChessGW play it.
- **Copy or save the PGN** at any time, even mid-game. Finished games are
also saved automatically under the app's user-data `games/` folder.
- **See the engine think:** the side panel shows its top 5 branches (candidate
move, predicted reply, score), the opening book line and the plan
(offensive / defensive / balanced).
- **Different openings each game:** the built-in opening book picks among
near-equal book moves with a seeded random choice.
- **No draw loops:** the engine remembers game positions and avoids threefold
repetition; it plays on instead of repeating when it is not winning.
- **Learns from saved games:** `matches/train_engine.py` reviews every PGN,
labels the engine's moves (brilliant, great, best, excellent, good,
inaccuracy, mistake, blunder) and saves move experience to
`data/learning/experience.tsv`. The engine loads this at startup.

## Requirements

- **Rust** (stable toolchain, `cargo` in PATH) — https://rustup.rs
- **Node.js 18+ and npm** — https://nodejs.org
- Internet only for the ChessVox mode. The other two modes work offline.

## Quick start (desktop app)

```bash
cd electron-app
npm install        # installs Electron
npm run build      # builds target/release/chessgw-engine (Rust, release)
npm start          # opens the ChessGW window
```

`npm run dev` runs `build` and `start` together.

The app finds the engine at `../target/release/chessgw-engine` (or `.exe` on
Windows). Set `CHESSGW_ENGINE=/path/to/chessgw-engine` to use another build.
If the engine is missing, the launch screen shows "not built — run npm run build".

### Modes

| Mode | White | Black | Notes |
|---|---|---|---|
| You vs ChessGW | You | ChessGW | Click a piece, then a highlighted square. Undo removes your last move and the engine's reply. |
| Engine vs Engine | ChessGW | ChessGW | Self-play. Pause/Resume and a move delay slider let you follow the game live. |
| ChessGW vs ChessVox | ChessGW | ChessVox (Stockfish) | Needs internet. Uses the public ChessVox API (https://chessvox.com/developers), no API key. |

- **Search depth** (1–8 ply, default 6) applies to ChessGW in the two-player
  modes. In **ChessGW vs ChessVox** the engine switches to match mode by itself:
  one line (MultiPV 1), best opening-book move, depth up to 12 and a 12 s budget
  per move. ChessVox is queried at depth 10. Higher depth = stronger but slower.
- **Coach Gambit (mascot):** the game screen has a small pawn coach. After every
  move it says what was played and why (short predefined sentences filled from
  the board), warns about threats, says "I see what you are doing" on opponent
  moves, and shows extra notes under the speech bubble. The coach is offline
  and uses `electron-app/coach.js`; it needs no network and no AI service.
- **ChessVox pacing:** the public API has a rate limit, so bot requests are
  spaced about 3 seconds apart. On HTTP 429 the app waits and retries a few
  times before showing an error.
- **PGN:** the PGN panel updates after every move. Result is `*` while a game
  is in progress. "Copy PGN" puts it on the clipboard; "Save .pgn" opens a
  save dialog.
- Game-end detection: checkmate, stalemate, fifty-move rule, threefold
  repetition and insufficient material.

## Engine (command line)

The engine binary speaks UCI over stdin/stdout, so any UCI-compatible chess
GUI can also drive it.

```bash
cargo build --release

# UCI session
printf 'uci\nisready\nposition startpos moves e2e4 e7e5\ngo depth 4\nquit\n' \
  | ./target/release/chessgw-engine

# Move-generation check (expected: perft(4) = 197281)
./target/release/chessgw-engine perft 4

# Hardware summary, and the training entry point
./target/release/chessgw-engine hardware
./target/release/chessgw-engine train 10 2
```

Tests:

```bash
cargo test --release
# The two #[ignore] perft tests are slower; run them with:
cargo test --release -- --ignored
```

## Project layout

```
Chess-GW/
  Cargo.toml                 # engine crate, zero external dependencies
  src/
    main.rs                  # chessgw-engine CLI: UCI loop, perft, hardware, train
    lib.rs
    chess/                   # board, move types, move generation, perft
    evaluation/              # handcrafted evaluation (material, PST, pawns, ...)
    search/                  # negamax + alpha-beta, iterative deepening, quiescence, TT
    memory/                  # match memory budget + cleanup
    hardware/                # RAM detection (Linux)
    knowledge/               # JSON parser + opening/tactic/endgame loaders
    interface/               # UCI protocol loop
  electron-app/
    main.js                  # Electron main: window, IPC, engine + ChessVox bridge
    engine.js                # spawns chessgw-engine, queues UCI requests
    chessvox.js              # ChessVox API client (retries, rate-limit pacing)
    preload.js               # small API exposed to the UI (no Node in renderer)
    index.html               # single-file UI: board, rules, SAN/PGN, modes
    scripts/ui-smoke.js      # dev helper: drives all modes and takes screenshots
    package.json
  assets/pieces/             # 12 original SVG chess pieces (unused by the UI)
  data/                      # sample opening / tactic / endgame libraries
  tests/                     # perft, movegen, search, evaluation, knowledge
  training/                  # Python self-play and vs-Stockfish training subsystem
  .github/workflows/         # training workflows (self-play, vs Stockfish)
  docs/
    ARCHITECTURE.md          # design notes and history
    KNOWLEDGE_SCHEMA.md      # schema for data/ libraries
    ENGINE_STRENGTHENING.md  # research: making the engine stronger without NN/heavy CPU
```

## What is implemented

| Area | Status |
|---|---|
| Legal move generation (castling, en passant, promotion), check/mate/stalemate | Implemented; perft(4) = 197281 verified; tests pass |
| FEN parsing/serialization, Zobrist hashing | Implemented |
| Search: negamax + alpha-beta, iterative deepening, quiescence (in-check fixed, SEE + delta pruning), PVS, late move reductions, null-move pruning, check extensions, killers/history, fixed-size hash-verified TT, repetition/fifty-move awareness, TT-based PV, top-5 MultiPV branches | Implemented |
| Evaluation: tapered midgame/endgame, material + piece-square tables (PeSTO base), pawn structure, rook open files, bishop pair, tempo; position plan (offensive/defensive/balanced) still reported (score weights 0) | Implemented |
| Opening book with variety (built-in 40 lines, 166 positions) | Implemented |
| Learning from reviewed games (`data/learning/experience.tsv`) | Implemented |
| Static exchange evaluation (SEE) | Implemented (capture ordering + quiescence pruning) |
| Aspiration windows, pawn structure cache, clock-based time management | Not implemented — see `docs/ENGINE_STRENGTHENING.md` |
| UCI: `uci`, `isready`, `setoption` (OwnBook, MultiPV, BookVariety, Learning), `ucinewgame`, `position`, `go depth`/`go movetime`, `stop`, `quit` | Implemented |
| UCI clock-based time management, pondering | Not implemented |
| Desktop app: modes, live board, pause/resume, move delay, PGN copy/save + auto-save, top-5 branches panel, plan label, threefold/fifty-move/insufficient-material draws | Implemented |
| ChessVox opponent | Implemented (HTTPS from Electron main process) |
| Training subsystem (Python): self-play and vs-Stockfish matches, PGN storage, GitHub workflows | Implemented |
| Game review + learning tool (`matches/train_engine.py`) | Implemented |
| RAM detection | Linux only (`/proc/meminfo`); Windows/macOS not implemented |
| GPU/VRAM detection | Not implemented (GPU is optional everywhere) |

## Known limitations

- **Engine strength is modest but clearly higher than 0.2.0.** In 72
  head-to-head games at fixed depth (4 and 5 ply, book off, learning off) the
  0.3.0 engine scored 70.1% against the 0.2.0 engine, about +150 Elo
  (`matches/h2h/`). The 0.4.0 work made the evaluation faster, added aspiration
  windows, a countermove heuristic and deeper book lines, and added match mode
  for the ChessVox game. 0.5.0 is faster (cached king squares and an
  allocation-free evaluation: depth 13 from the start position in 5.2 s
  instead of 6.3 s, same nodes and score).   0.6.0 is much faster: no heap
  allocation in the search tree, occupancy bitboards, an evaluation cache and
  stronger pruning; depth 15 with MultiPV 3 takes about 1.5-4.6 s on the test
  positions (it took hours before). 0.6.1 adds piece bitboards, bitboard move
  generation and a faster evaluation (start position depth 15: 0.30 s, about
  3x faster than 0.6.0). 0.6.2 speeds up 3-line search further: middlegame
  depth 17 MultiPV 3: 2.65 s, start position depth 20 MultiPV 3: 5.9 s.
  0.6.3 fixes a root-search beta-cutoff bug and removes reverse futility
  pruning; accuracy vs ChessVox depth 16 rose to 85.4 mean (from 81.8) in
  the round 10 retest, but the score is still 0 / 4. 0.6.4 stops using
  transposition-table scores at check nodes, which fixes false scores in
  check lines; it won a small 16-game self-play check 9-7, but the round 11
  depth 16 retest is still 0 / 4 (accuracy 83.4 vs 91.1). It is
  still below hosted Stockfish
  (ChessVox): the best result so far is a draw as White, not a checkmate win.
  It is single-threaded with no neural network; see
  `docs/ENGINE_STRENGTHENING.md`, `matches/analysis-round4/REPORT_ROUND4.md`
  and `matches/analysis-round5/REPORT_ROUND5.md`.
- **ChessVox needs internet** and is rate-limited. Bot moves are paced about
  3 seconds apart; heavy use can still get HTTP 429 responses (the app retries,
  then reports the error).
- **The UI's chess rules are a second implementation** (JavaScript) that
  mirrors the Rust move generator. Both are tested separately, but they are
  not shared code.
- **Knowledge libraries (JSON) are loaded but search uses the built-in book.**
- **Learning is tabular and small.** It only re-weights root moves for exact
  positions seen in reviewed games. It is not a neural network.
- **RAM detection only works on Linux**; GPU detection is a stub.
- **Packaging:** there is no installer/executable build config; the app runs
  from source with `npm install`, `npm run build`, `npm start`.
- On Windows, `npm run build` needs Rust installed and working in the same
  terminal. macOS and Linux behave the same way.

### Strength test (head-to-head)

```bash
# from the workspace root; A and B are two engine binaries
python3 matches/head2head.py --a /path/to/old-engine --b Chess-GW/target/release/chessgw-engine \
  --openings 24 --depth 4 --workers 2 --out matches/h2h/my-test --label mytest
```

Each opening is played twice with colours swapped; OwnBook and Learning are
off. The script prints wins/draws/losses and the Elo difference for A. Add
`--movetime 100 --depth 64` to compare two engines at equal time per move
instead of equal depth.

## Training subsystem (optional)

`training/` is a separate Python package for continuous training matches
(self-play and vs hosted Stockfish). The GitHub workflows
`.github/workflows/train-self-play.yml` and `train-vs-stockfish.yml` run it
and commit PGN/history artifacts back to the repository.

### Review saved games and learn

```bash
# from the workspace root (next to Chess-GW/)
python3 matches/train_engine.py matches/pgns/round2-selfplay matches/pgns/round2-vs-bot \
  --out matches/analysis-round2/training --depth 3
```

For every ChessGW move the tool asks the engine (book off) for the best move
and score, measures the centipawn loss of the played move, labels it, writes
one JSON review per game, and updates `Chess-GW/data/learning/experience.tsv`.
At the next start the engine loads that file and gives root moves a bonus
(see `src/learning.rs`).

## License

MIT — see `LICENSE`. The original SVG piece artwork in `assets/pieces/` is
released under the same license.
