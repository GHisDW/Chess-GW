# Making ChessGW stronger without neural networks or heavy CPU use

## Status in 0.2.0 (implemented)

Done in this round: quiescence in-check fix; repetition + fifty-move draw
awareness in search (with per-game position memory even when the GUI sends
only a FEN); fixed-size transposition table with age/depth replacement and
mate-score normalisation; killer moves + history heuristic; PVS; late move
reductions; null-move pruning; capped check extensions; tapered evaluation
using the endgame king table; one-scan evaluation without board cloning for
mobility; position plan (offensive / defensive / balanced) from material and
attack pressure; built-in opening book with seeded variety; top-5 MultiPV
root search with predicted reply lines; tabular learning from reviewed games
(`data/learning/experience.tsv`).

Still open from this note: static exchange evaluation (SEE), aspiration
windows, opening lookup from the JSON knowledge library, a pawn-structure
cache, clock-based time management, and larger-scale strength testing
(SPRT). Strength notes below are kept as background research.

---

This note is research for the next engine work. It lists what the current
engine does, the highest-value classical improvements (plain search and
evaluation, no neural networks, no multi-threading, no large learned
weights), and a safe order to add them.

Code references: `src/search/mod.rs`, `src/evaluation/mod.rs`,
`src/interface/uci.rs`.

**About Elo numbers:** gains depend heavily on the baseline engine, time
control and hardware. The figures below are rough expectations, not
promises. Measure every change against the unchanged engine (see
"Testing" at the end).

## What the engine has now

Search (`src/search/mod.rs`):

- Negamax alpha-beta with iterative deepening and a transposition table
  (a `HashMap<u64, TTEntry>` capped by entry count).
- Quiescence search over captures only (no check evasions, no stand-pat
  guard when in check).
- Move ordering: transposition-table move first, then captures via MVV-LVA,
  then promotions; quiet moves are unordered.
- No null-move pruning, no late move reductions, no principal variation
  search (PVS), no aspiration windows, no killer or history heuristics, no
  check extensions, no static exchange evaluation (SEE).
- Search ignores repetition and fifty-move draws internally; it relies on
  game end checks elsewhere.

Evaluation (`src/evaluation/mod.rs`):

- Material values, piece-square tables (the king uses the middlegame table
  for the whole game; the endgame king table exists but is unused — the
  build even warns about it).
- Doubled, isolated and passed pawns; mobility; a small pawn-shield king
  score; bishop pair.
- Every `evaluate()` call does a full 64-square scan, locks a `RwLock` for
  the parameters, and computes mobility by generating pseudo-legal moves for
  both sides (cloning the board for the side not to move). This makes leaf
  evaluation expensive.

The desktop app no longer sends `ucinewgame` before every move, so the
transposition table now survives across a whole game. That is free strength
compared with the old localhost UI.

## Priority 1 — Search changes (largest gain per line of code)

These make the same CPU time buy much more depth. They are the techniques
every strong classical engine uses.

1. **Null-move pruning (NMP).** At non-PV nodes, not in check, with enough
   depth and non-pawn material, make a "null move" (pass the turn) and search
   with a reduced depth and zero-width window. If the score still beats beta,
   cut off. Typical reduction R = 2 + depth/6. Do not allow two null moves in
   a row; skip in pawn endings/zugzwang-prone positions. Often one of the
   biggest single gains for a baseline engine.
2. **Late move reductions (LMR).** After the first few well-ordered moves,
   search quiet non-check moves at reduced depth; if the reduced search beats
   alpha, re-search at full depth. Never reduce the first move, captures,
   promotions or checks. Reduce more with depth and move index; reduce less
   for history/killer moves. Strong gain, but needs decent move ordering and
   conservative constants at first.
3. **PVS (principal variation search).** Search the first ordered move with
   the full window, later moves with a null window (`-alpha-1, -alpha`) and
   re-search with the full window only when one improves alpha. Same result
   as alpha-beta at fixed depth, usually a modest node saving when ordering
   is good.
4. **Killer moves and history heuristic.** For quiet beta cutoffs, store two
   killer moves per ply and reward the cutoff move (and penalise tried quiet
   moves that failed) in a history table indexed by from/to. Order quiet
   moves by killers, then history. Cheap and makes LMR work better.
5. **Aspiration windows.** At each new iterative-deepening iteration, search
   with a narrow window around the previous score (e.g. ±25 cp) and widen on
   fail-low/fail-high. Saves nodes at the root; keep windows conservative
   until the search is stable.
6. **Check extension with a budget.** Add one ply when a move gives check or
   when the side to move is in check, limited by a total extension cap (e.g.
   ply + extensions < 2 × root depth).
7. **Transposition table upgrades.** Fixed-size table (or keep the HashMap
   but cap by bytes), store age, replace shallow/old entries instead of only
   inserting when empty, normalise mate scores by ply on store/probe, and
   use the stored move for ordering even when the entry is too shallow to
   cut off.
8. **Repetition / fifty-move awareness inside search.** Treat a twice-seen
   position in the current line as a draw score so the engine does not walk
   into draw loops when winning.
9. **Static exchange evaluation (SEE).** Estimate whether a capture wins
   material before searching it. Use it to order captures and to skip clearly
   losing captures in quiescence.

Quiescence correctness first: when the side to move is in check, there is no
"stand pat" — search all legal evasions (or at least all moves). Right now
`quiescence()` always takes a stand-pat score and only tries captures, so in
check it can miss forced escapes and evaluate an illegal quiet position.

## Priority 2 — Evaluation changes (cheap and meaningful)

1. **Tapered evaluation (middlegame/endgame blend).** Keep a phase value from
   remaining non-pawn material and interpolate between a middlegame and an
   endgame score. This unlocks the already-written `king_endgame_pst` (the
   compiler currently warns it is unused) and lets passed pawns and king
   safety be weighted differently by phase.
2. **Make evaluation cheap.** Remove the per-call `RwLock` reads and the
   board clone inside mobility. A simple two-pass scan can count material,
   piece-square values, pawn facts and mobility for both sides without
   cloning. Faster leaves = more depth = more strength than many eval tweaks.
3. **Pawn structure cache.** Compute pawn-only facts once per pawn
   structure (keyed by a Zobrist hash of pawns) if profiling shows pawn
   scanning is hot. This is a classic low-CPU speedup.
4. **Passed pawn refinement.** Increase value with rank; add a bonus for the
   king being close to the promotion square; discount passers blocked by an
   enemy piece. In the endgame, passed pawns matter far more than in the
   opening.
5. **King safety by phase.** Keep the pawn shield, add a small bonus for
   castled king / open files near the king, and fade the whole term out in
   the endgame.
6. **Mobility refinements.** Count safe destination squares (exclude squares
   attacked by enemy pawns) for knights and bishops and weight them by
   phase. Keep weights modest and test.
7. **Small terms worth testing one at a time:** tempo (side-to-move bonus),
   bishop pair larger in open positions, rook on open/semi-open file, minor
   piece development penalty for early queen moves. Test each; do not add
   them all at once.

## Priority 3 — Non-search ways to win more games

1. **Use the knowledge libraries that are already loaded.** `data/openings`
   and the loader in `src/knowledge/` exist but search never asks them.
   A small hand-curated opening book (even 20–50 mainline positions) removes
   early opening blunders. The training subsystem also records learned
   openings in `training/knowledge/openings.json`; wiring the top-level
   opening lookup into the UCI `position startpos` path is cheap and avoids
   losing to book moves.
2. **Time management.** Add `go wtime/btime/winc/binc` with a budget per move
   (e.g. remaining time / 30 + increment) so the engine does not play
   instantly at depth 6 and flag on time in real games.
3. **Opening variety.** In self-play and testing, randomise the first few
   moves (or use a fixed set of starting positions) so games are not all the
   same line.

## What NOT to do for "stronger without heavy CPU"

- **No NNUE / neural evaluation.** It is the modern strength jump, but it
  needs training infrastructure and a much larger binary; it contradicts the
  constraint.
- **No multi-threaded search (SMP/lazy SMP).** Small gain for this engine on
  a 2-core machine, large complexity and race-condition risk.
- **Do not copy Stockfish's exact pruning constants or history tables.**
  They are tuned for Stockfish's evaluation and search size; on a small
  engine they can hurt. Start conservative and measure.
- **Do not add many evaluation terms before search is fixed.** Search gains
  dominate at this level; a simple evaluation with a much deeper search beats
  a clever evaluation with a shallow one.

## Suggested implementation order

1. Fix quiescence check handling + add repetition/fifty-move detection in
   search. Add tests.
2. TT improvements (replacement/age, mate normalisation).
3. Killers + history ordering, then LMR (conservative), then NMP, then PVS and
   aspiration windows — one change at a time, each measured.
4. Evaluation speedups, then tapered evaluation using the existing endgame
   king table, then passed-pawn and king-safety refinements.
5. Opening book lookup in the UCI layer, then clock-based time management.

## Testing and tuning

- **Correctness first:** `cargo test --release` and perft positions against
  known counts (the current `perft(4) = 197281` from the start position is
  verified in `tests/`).
- **Speed and behavior:** log nodes per second, completed depth, TT hits and
  time per depth from the existing `info` lines. A change that increases
  depth at fixed time is promising; one that just increases node speed
  without depth is still useful.
- **Strength measurement:** play the candidate engine against the unchanged
  engine in self-play at a fixed time control (e.g. 100 ms per move) with
  colours reversed and a small set of varied opening positions. Record wins,
  draws and losses as Elo with error bars; a few dozen games can only detect
  large changes.
- **SPRT:** for small expected gains, run games sequentially and stop when
  the likelihood ratio crosses accept/reject bounds (Stockfish's Fishtest
  documents the method). Expect to need many games (hundreds) for small
  changes.
- **Change one thing at a time.** Search features interact: better ordering
  makes LMR safer; aggressive NMP plus LMR together can introduce tactical
  losses.

## Sources

- Chessprogramming wiki: Iterative Deepening, Transposition Table, Move
  Ordering, Killer Heuristic, History Heuristic, Quiescence Search, SEE, PVS,
  Aspiration Windows, Null Move Pruning, Late Move Reductions, Check
  Extensions, Tapered Eval, Tempo.
  - https://www.chessprogramming.org/Null_Move_Pruning
  - https://www.chessprogramming.org/Late_Move_Reductions
  - https://www.chessprogramming.org/Quiescence_Search
  - https://www.chessprogramming.org/Principal_Variation_Search
  - https://www.chessprogramming.org/Aspiration_Windows
  - https://www.chessprogramming.org/Transposition_Table
  - https://www.chessprogramming.org/Killer_Heuristic
  - https://www.chessprogramming.org/History_Heuristic
  - https://www.chessprogramming.org/Static_Exchange_Evaluation
  - https://www.chessprogramming.org/Tapered_Eval
- Stockfish search / history sources (architecture reference only):
  - https://github.com/official-stockfish/Stockfish/blob/master/src/search.cpp
  - https://github.com/official-stockfish/Stockfish/blob/master/src/history.h
- Fishtest SPRT FAQ:
  - https://official-stockfish.github.io/docs/fishtest-wiki/Fishtest-FAQ.html
- MadChess development posts (example engine-specific reported gains):
  - https://www.madchess.net/2015/01/04/madchess-2-0-beta-build-40-history-heuristics/
  - https://www.madchess.net/2015/01/10/madchess-2-0-beta-build-44-late-move-pruning/
