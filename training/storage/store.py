"""Persistent training storage with validation, append-only JSONL, PGNs, and backups."""

from __future__ import annotations

import datetime
import json
import os
import shutil
from typing import Any, Dict, Iterator, List, Optional


class ValidationError(ValueError):
    """Raised when a training record fails schema validation before writing."""


REQUIRED_MATCH_FIELDS = {
    "match_id",
    "session_id",
    "workflow",
    "engine_version",
    "white",
    "black",
    "chessgw_color",
    "result",
    "termination",
    "moves",
    "pgn",
    "timestamp_utc",
}

REQUIRED_MOVE_FIELDS = {
    "ply",
    "move_number",
    "side_to_move",
    "fen_before",
    "uci",
    "san",
    "eval_source",
}


def validate_match_record(record: Dict[str, Any]) -> None:
    missing = REQUIRED_MATCH_FIELDS - set(record.keys())
    if missing:
        raise ValidationError(f"Match record missing required fields: {sorted(missing)}")
    if record["result"] not in ("1-0", "0-1", "1/2-1/2", "*"):
        raise ValidationError(f"Invalid game result: {record['result']}")
    if record["chessgw_color"] not in ("w", "b", "both"):
        raise ValidationError(f"Invalid chessgw_color: {record['chessgw_color']}")
    if not isinstance(record["moves"], list):
        raise ValidationError("Match 'moves' must be a list")
    for idx, mv in enumerate(record["moves"]):
        if not isinstance(mv, dict):
            raise ValidationError(f"Move {idx} must be a dict")
        mv_missing = REQUIRED_MOVE_FIELDS - set(mv.keys())
        if mv_missing:
            raise ValidationError(f"Move {idx} missing required fields: {sorted(mv_missing)}")
        if mv["side_to_move"] not in ("w", "b"):
            raise ValidationError(f"Move {idx} invalid side_to_move: {mv['side_to_move']}")


def atomic_write_json(path: str, data: Any) -> None:
    os.makedirs(os.path.dirname(path), exist_ok=True)
    tmp_path = f"{path}.tmp"
    with open(tmp_path, "w", encoding="utf-8") as f:
        json.dump(data, f, indent=2)
    os.replace(tmp_path, path)


def safe_load_json(path: str, default: Any, archive_dir: Optional[str] = None) -> Any:
    if not os.path.exists(path):
        return default
    try:
        with open(path, "r", encoding="utf-8") as f:
            return json.load(f)
    except Exception:
        # Attempt recovery from latest backup in archive_dir
        if archive_dir and os.path.isdir(archive_dir):
            basename = os.path.basename(path)
            backups = sorted(
                (
                    os.path.join(archive_dir, name)
                    for name in os.listdir(archive_dir)
                    if name.startswith(basename)
                ),
                reverse=True,
            )
            for bpath in backups:
                try:
                    with open(bpath, "r", encoding="utf-8") as f:
                        return json.load(f)
                except Exception:
                    continue
        return default


class TrainingStorage:
    """Manages append-only match storage, PGN files, chesstraininghistory.json, checkpoints, and backups."""

    def __init__(self, base_dir: str = "training", history_json_file: Optional[str] = "chesstraininghistory.json") -> None:
        self.base_dir = base_dir
        self.matches_dir = os.path.join(base_dir, "matches")
        self.pgn_dir = os.path.join(self.matches_dir, "pgns")
        self.archive_dir = os.path.join(self.matches_dir, "archive")
        self.knowledge_dir = os.path.join(base_dir, "knowledge")
        self.analysis_dir = os.path.join(base_dir, "analysis")
        self.reports_dir = os.path.join(base_dir, "reports")

        self.games_jsonl = os.path.join(self.matches_dir, "games.jsonl")
        self.all_pgn_path = os.path.join(self.pgn_dir, "all_games.pgn")
        self.checkpoint_path = os.path.join(self.matches_dir, "checkpoint.json")
        self.mistakes_jsonl = os.path.join(self.analysis_dir, "mistakes.jsonl")
        self.performance_path = os.path.join(self.analysis_dir, "performance.json")
        self.history_json_path = history_json_file if history_json_file else os.path.join(base_dir, "chesstraininghistory.json")

        for d in (
            self.matches_dir,
            self.pgn_dir,
            self.archive_dir,
            self.knowledge_dir,
            self.analysis_dir,
            self.reports_dir,
        ):
            os.makedirs(d, exist_ok=True)

    def append_match(self, record: Dict[str, Any]) -> str:
        """Validate and append a completed match to JSONL and PGN storage."""
        validate_match_record(record)
        line = json.dumps(record, separators=(",", ":"))
        with open(self.games_jsonl, "a", encoding="utf-8") as f:
            f.write(line + "\n")

        # Write individual PGN file
        match_id = str(record["match_id"]).replace("/", "_").replace("\\", "_")
        pgn_path = os.path.join(self.pgn_dir, f"{match_id}.pgn")
        with open(pgn_path, "w", encoding="utf-8") as f:
            f.write(record["pgn"].rstrip() + "\n")

        # Append to combined PGN log
        with open(self.all_pgn_path, "a", encoding="utf-8") as f:
            f.write(record["pgn"].rstrip() + "\n\n")

        # Append compact PGN + metadata entry to chesstraininghistory.json without loading full file into RAM
        self._append_to_history_json(record)

        return pgn_path

    def _append_to_history_json(self, record: Dict[str, Any]) -> None:
        entry = {
            "match_id": record["match_id"],
            "session_id": record["session_id"],
            "workflow": record["workflow"],
            "white": record["white"],
            "black": record["black"],
            "chessgw_color": record["chessgw_color"],
            "result": record["result"],
            "termination": record["termination"],
            "plies": len(record["moves"]),
            "timestamp_utc": record["timestamp_utc"],
            "pgn": record["pgn"],
        }
        entry_json = json.dumps(entry, indent=2)
        indented = "\n".join("  " + line for line in entry_json.splitlines())

        parent = os.path.dirname(os.path.abspath(self.history_json_path))
        if parent:
            os.makedirs(parent, exist_ok=True)

        if not os.path.exists(self.history_json_path) or os.path.getsize(self.history_json_path) == 0:
            with open(self.history_json_path, "w", encoding="utf-8") as f:
                f.write("[\n" + indented + "\n]\n")
            return

        with open(self.history_json_path, "rb+") as f:
            f.seek(0, os.SEEK_END)
            pos = f.tell() - 1
            while pos >= 0:
                f.seek(pos)
                ch = f.read(1)
                if ch == b"]":
                    break
                pos -= 1
            if pos < 0:
                # Corrupted or non-array file; overwrite cleanly
                f.seek(0)
                f.truncate()
                f.write(("[\n" + indented + "\n]\n").encode("utf-8"))
                return

            # Check if array is empty ("[]")
            check_pos = pos - 1
            has_items = False
            while check_pos >= 0:
                f.seek(check_pos)
                c = f.read(1)
                if c in (b" ", b"\t", b"\r", b"\n"):
                    check_pos -= 1
                    continue
                has_items = c != b"["
                break

            f.seek(pos)
            prefix = ",\n" if has_items else "\n"
            f.write((prefix + indented + "\n]\n").encode("utf-8"))
            f.truncate()

    def append_mistake(self, mistake: Dict[str, Any]) -> None:
        required = {"fen", "side_to_move", "played_uci", "best_uci", "centipawn_loss", "severity"}
        missing = required - set(mistake.keys())
        if missing:
            raise ValidationError(f"Mistake record missing fields: {sorted(missing)}")
        with open(self.mistakes_jsonl, "a", encoding="utf-8") as f:
            f.write(json.dumps(mistake, separators=(",", ":")) + "\n")

    def iter_matches(self) -> Iterator[Dict[str, Any]]:
        """Stream stored matches from JSONL without loading all into RAM."""
        if not os.path.exists(self.games_jsonl):
            return
        with open(self.games_jsonl, "r", encoding="utf-8") as f:
            for line in f:
                s = line.strip()
                if not s:
                    continue
                try:
                    yield json.loads(s)
                except json.JSONDecodeError:
                    continue

    def count_matches(self) -> int:
        if not os.path.exists(self.games_jsonl):
            return 0
        count = 0
        with open(self.games_jsonl, "r", encoding="utf-8") as f:
            for line in f:
                if line.strip():
                    count += 1
        return count

    def load_checkpoint(self) -> Optional[Dict[str, Any]]:
        return safe_load_json(self.checkpoint_path, None, self.archive_dir)

    def save_checkpoint(self, checkpoint: Dict[str, Any]) -> None:
        atomic_write_json(self.checkpoint_path, checkpoint)

    def create_backup(self) -> str:
        """Backup key knowledge, checkpoint, and performance files to archive/."""
        stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
        targets = [
            self.checkpoint_path,
            self.performance_path,
            os.path.join(self.knowledge_dir, "openings.json"),
            os.path.join(self.knowledge_dir, "tactical-patterns.json"),
            os.path.join(self.knowledge_dir, "position-evaluations.json"),
            os.path.join(self.knowledge_dir, "learned-moves.json"),
        ]
        backed_up = 0
        for src in targets:
            if os.path.exists(src):
                dst = os.path.join(self.archive_dir, f"{os.path.basename(src)}.{stamp}.bak")
                shutil.copy2(src, dst)
                backed_up += 1
        return f"Backed up {backed_up} files at {stamp}"

    def export_pgn(self, out_path: str, limit: Optional[int] = None) -> int:
        os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)
        written = 0
        with open(out_path, "w", encoding="utf-8") as out:
            for match in self.iter_matches():
                if limit is not None and written >= limit:
                    break
                out.write(match["pgn"].rstrip() + "\n\n")
                written += 1
        return written

    def export_jsonl(self, out_path: str, limit: Optional[int] = None) -> int:
        os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)
        written = 0
        with open(out_path, "w", encoding="utf-8") as out:
            for match in self.iter_matches():
                if limit is not None and written >= limit:
                    break
                out.write(json.dumps(match, separators=(",", ":")) + "\n")
                written += 1
        return written
