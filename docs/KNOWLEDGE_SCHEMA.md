# ChessGW Knowledge Library Schema (v1)

All knowledge library files are JSON, loaded by `src/knowledge/mod.rs`
through the dependency-free parser in `src/knowledge/json.rs`. Every file
has a top-level `schema_version` integer field; loaders reject any file
missing it.

These sample files are small, legitimate, hand-written examples that prove
the loading/validation architecture. **They are not comprehensive chess
knowledge bases** and should not be presented as such (project spec,
Section 6).

## Openings — `data/openings/*.json`

```json
{
  "schema_version": 1,
  "openings": [
    { "name": "Italian Game", "eco": "C50", "moves_uci": ["e2e4", "e7e5", "g1f3", "b8c6", "f1c4"] }
  ]
}
```

| Field        | Type            | Required | Notes                              |
|--------------|-----------------|----------|-------------------------------------|
| `name`       | string          | yes      | Human-readable opening name.         |
| `eco`        | string          | yes      | ECO classification code.             |
| `moves_uci`  | array of string | yes      | Moves in UCI long algebraic form.    |

## Tactics — `data/tactics/*.json`

```json
{
  "schema_version": 1,
  "tactics": [
    { "id": "tactic-0001", "fen": "...", "theme": "back_rank_mate", "solution_uci": ["d1d8"] }
  ]
}
```

| Field           | Type            | Required | Notes                                   |
|-----------------|-----------------|----------|-------------------------------------------|
| `id`            | string          | yes      | Unique identifier within the file.         |
| `fen`           | string          | yes      | Starting position.                         |
| `theme`         | string          | yes      | Descriptive label only — see note below.   |
| `solution_uci`  | array of string | yes      | Correct move sequence, UCI notation.       |

**Important:** per project spec Section 5, a `theme` label is descriptive
metadata (for UI/training display), never a substitute for validating the
tactic against actual search output. The engine does not "trust" these
labels when evaluating a live position.

## Endgames — `data/endgames/*.json`

```json
{
  "schema_version": 1,
  "endgames": [
    { "id": "endgame-0001", "fen": "...", "category": "king_and_pawn", "description": "..." }
  ]
}
```

| Field          | Type   | Required | Notes                                  |
|----------------|--------|----------|------------------------------------------|
| `id`           | string | yes      | Unique identifier within the file.        |
| `fen`          | string | yes      | Position.                                 |
| `category`     | string | yes      | e.g. `king_and_pawn`, `rook_endgame`.      |
| `description`  | string | yes      | Short human-readable explanation.         |

## Versioning and validation

- `schema_version` must be present and numeric; loaders error out (rather
  than silently guessing) if it is missing.
- Every required field above is checked by `src/knowledge/mod.rs`; a
  missing or wrong-typed field produces a `KnowledgeError::Schema` with a
  file path and field name, not a panic or a silently-empty result.
- Knowledge library files are kept entirely separate from match-specific
  runtime data (which lives only in `src/memory/` structures and is never
  written to `data/`).
