"""Command-line interface for the Chess-GW Continuous Training Subsystem."""

from __future__ import annotations

import argparse
import json
import os
import sys
from typing import Any, Dict

from .benchmarks.runner import BenchmarkRunner
from .orchestrator.runner import TrainingOrchestrator
from .storage.store import TrainingStorage, atomic_write_json, safe_load_json


DEFAULT_CONFIG_PATH = "training/config/training.json"


def load_config(path: str) -> Dict[str, Any]:
    if not os.path.exists(path):
        raise FileNotFoundError(f"Training config not found: {path}")
    with open(path, "r", encoding="utf-8") as f:
        return json.load(f)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="python -m training.cli", description="Chess-GW Training CLI")
    parser.add_argument("--config", default=DEFAULT_CONFIG_PATH, help="Path to training.json")
    sub = parser.add_subparsers(dest="command", required=True)

    # start
    p_start = sub.add_parser("start", help="Start a new training session")
    p_start.add_argument("--workflow", choices=["vs_stockfish", "self_play"], help="Training workflow")
    p_start.add_argument("--max-matches", type=int, help="Maximum matches to play")
    p_start.add_argument("--continuous", action="store_true", help="Run continuously until stopped")
    p_start.add_argument("--provider", help="Override Stockfish provider (chessvox, stockfish_online, stockfishapi, mock)")
    p_start.add_argument(
        "--resume-if-exists",
        action="store_true",
        help="Resume from existing checkpoint if one exists for the selected workflow",
    )

    # resume
    p_resume = sub.add_parser("resume", help="Resume an interrupted training session")
    p_resume.add_argument("--max-matches", type=int, help="Override max matches")
    p_resume.add_argument("--continuous", action="store_true", help="Run continuously until stopped")

    # stop
    sub.add_parser("stop", help="Request graceful stop of a running training session")

    # status
    sub.add_parser("status", help="View current/last session status and completed match count")

    # stats
    sub.add_parser("stats", help="View cumulative training performance statistics")

    # inspect
    p_inspect = sub.add_parser("inspect", help="Inspect stored games")
    p_inspect.add_argument("--limit", type=int, default=5, help="Number of recent games to show")
    p_inspect.add_argument("--pgn", action="store_true", help="Print full PGN for each shown game")

    # export
    p_export = sub.add_parser("export", help="Export match history")
    p_export.add_argument("--format", choices=["pgn", "jsonl"], default="pgn")
    p_export.add_argument("--out", required=True, help="Output file path")
    p_export.add_argument("--limit", type=int, help="Max games to export")

    # knowledge
    p_know = sub.add_parser("knowledge", help="Enable or disable learned knowledge integration")
    grp = p_know.add_mutually_exclusive_group(required=True)
    grp.add_argument("--enable", action="store_true")
    grp.add_argument("--disable", action="store_true")

    # benchmark
    p_bench = sub.add_parser("benchmark", help="Compare baseline vs knowledge-enabled Chess-GW")
    p_bench.add_argument("--games", type=int, default=2, help="Games per configuration")

    args = parser.parse_args(argv)
    cfg = load_config(args.config)
    st_cfg = cfg.get("storage", {})
    base_dir = st_cfg.get("base_dir", "training")
    history_file = st_cfg.get("history_json_file", "chesstraininghistory.json")
    storage = TrainingStorage(base_dir=base_dir, history_json_file=history_file)

    if args.command == "start":
        if args.provider:
            cfg.setdefault("stockfish", {})["provider"] = args.provider
        should_resume = False
        if args.resume_if_exists:
            cp = storage.load_checkpoint()
            target_wf = args.workflow or cfg.get("training", {}).get("workflow", "vs_stockfish")
            if cp and cp.get("workflow") == target_wf:
                should_resume = True
        orch = TrainingOrchestrator(cfg, storage=storage)
        summary = orch.run_session(
            workflow=args.workflow,
            max_matches=args.max_matches,
            continuous=True if args.continuous else None,
            resume=should_resume,
        )
        print(json.dumps(summary, indent=2))
        return 1 if summary["status"] == "abruptly_stopped" else 0

    if args.command == "resume":
        orch = TrainingOrchestrator(cfg, storage=storage)
        summary = orch.run_session(
            max_matches=args.max_matches,
            continuous=True if args.continuous else None,
            resume=True,
        )
        print(json.dumps(summary, indent=2))
        return 1 if summary["status"] == "abruptly_stopped" else 0

    if args.command == "stop":
        sentinel = os.path.join(storage.matches_dir, ".stop")
        with open(sentinel, "w", encoding="utf-8") as f:
            f.write("stop\n")
        print(f"Stop signal written to {sentinel}. Active session will halt after current match.")
        return 0

    if args.command == "status":
        cp = storage.load_checkpoint()
        total = storage.count_matches()
        print(f"Total stored matches: {total}")
        if not cp:
            print("No checkpoint found.")
            return 0
        print(json.dumps(cp, indent=2))
        if cp.get("status") == "abruptly_stopped":
            print(f"WARNING: Last workflow stopped abruptly: {cp.get('abrupt_stop_reason')}")
        return 0

    if args.command == "stats":
        perf = safe_load_json(storage.performance_path, {}, storage.archive_dir)
        print(json.dumps(perf, indent=2))
        return 0

    if args.command == "inspect":
        matches = list(storage.iter_matches())
        shown = matches[-args.limit :] if args.limit > 0 else matches
        for m in shown:
            print(
                f"{m['match_id']} | {m['workflow']} | {m['white']} vs {m['black']} | "
                f"{m['result']} ({m['termination']}) | {len(m['moves'])} plies"
            )
            if args.pgn:
                print(m["pgn"])
        return 0

    if args.command == "export":
        if args.format == "pgn":
            count = storage.export_pgn(args.out, limit=args.limit)
        else:
            count = storage.export_jsonl(args.out, limit=args.limit)
        print(f"Exported {count} matches to {args.out} ({args.format}).")
        return 0

    if args.command == "knowledge":
        enabled = bool(args.enable)
        cfg.setdefault("knowledge_integration", {})["enabled"] = enabled
        atomic_write_json(args.config, cfg)
        print(f"Knowledge integration {'enabled' if enabled else 'disabled'} in {args.config}.")
        return 0

    if args.command == "benchmark":
        runner = BenchmarkRunner(cfg, storage=storage)
        report = runner.run(games_per_config=args.games)
        print(json.dumps(report, indent=2))
        return 0

    return 0


if __name__ == "__main__":
    sys.exit(main())
