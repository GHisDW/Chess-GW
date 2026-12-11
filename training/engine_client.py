"""UCI client for the existing Chess-GW Rust engine binary."""

from __future__ import annotations

from dataclasses import dataclass
import os
import subprocess
from typing import Optional


@dataclass
class EngineMoveResult:
    best_move_uci: Optional[str]
    eval_cp_stm: Optional[int]  # Centipawns from side-to-move perspective
    depth_reached: Optional[int]


class ChessGWEngineClient:
    """Manages a persistent UCI subprocess for `chessgw-engine`."""

    def __init__(self, binary_path: str, fallback_binary_path: Optional[str] = None) -> None:
        self.binary_path = self._resolve_binary(binary_path, fallback_binary_path)
        self._proc: Optional[subprocess.Popen[str]] = None

    @staticmethod
    def _resolve_binary(primary: str, fallback: Optional[str]) -> str:
        if os.path.exists(primary):
            return primary
        if fallback and os.path.exists(fallback):
            return fallback
        # Also check debug build if release not yet built
        for candidate in (
            "target/release/chessgw-engine.exe",
            "target/release/chessgw-engine",
            "target/debug/chessgw-engine.exe",
            "target/debug/chessgw-engine",
        ):
            if os.path.exists(candidate):
                return candidate
        raise FileNotFoundError(
            f"Chess-GW engine binary not found at '{primary}' or fallback paths. Run `cargo build --release`."
        )

    def start(self) -> None:
        if self._proc is not None and self._proc.poll() is None:
            return
        self._proc = subprocess.Popen(
            [self.binary_path],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            bufsize=1,
        )
        self._send("uci")
        self._read_until("uciok")
        self._send("isready")
        self._read_until("readyok")

    def _send(self, cmd: str) -> None:
        if self._proc is None or self._proc.stdin is None:
            raise RuntimeError("Chess-GW engine process is not running")
        self._proc.stdin.write(cmd + "\n")
        self._proc.stdin.flush()

    def _read_until(self, prefix: str) -> list[str]:
        if self._proc is None or self._proc.stdout is None:
            raise RuntimeError("Chess-GW engine process is not running")
        lines: list[str] = []
        while True:
            line = self._proc.stdout.readline()
            if not line:
                raise RuntimeError("Chess-GW engine process terminated unexpectedly")
            s = line.strip()
            lines.append(s)
            if s.startswith(prefix):
                return lines

    def new_game(self) -> None:
        self.start()
        self._send("ucinewgame")
        self._send("isready")
        self._read_until("readyok")

    def get_best_move(
        self,
        fen: str,
        depth: int = 4,
        movetime_ms: Optional[int] = None,
    ) -> EngineMoveResult:
        self.start()
        self._send(f"position fen {fen}")
        if movetime_ms is not None and movetime_ms > 0:
            self._send(f"go depth {depth} movetime {movetime_ms}")
        else:
            self._send(f"go depth {depth}")

        lines = self._read_until("bestmove")
        best_uci: Optional[str] = None
        last_score: Optional[int] = None
        last_depth: Optional[int] = None

        for line in lines:
            tokens = line.split()
            if line.startswith("info "):
                if "depth" in tokens:
                    idx = tokens.index("depth")
                    if idx + 1 < len(tokens):
                        try:
                            last_depth = int(tokens[idx + 1])
                        except ValueError:
                            pass
                if "score" in tokens and "cp" in tokens:
                    idx = tokens.index("cp")
                    if idx + 1 < len(tokens):
                        try:
                            last_score = int(tokens[idx + 1])
                        except ValueError:
                            pass
            elif line.startswith("bestmove "):
                if len(tokens) >= 2 and tokens[1] != "0000":
                    best_uci = tokens[1]

        return EngineMoveResult(
            best_move_uci=best_uci,
            eval_cp_stm=last_score,
            depth_reached=last_depth,
        )

    def close(self) -> None:
        if self._proc is not None:
            try:
                if self._proc.poll() is None and self._proc.stdin is not None:
                    self._proc.stdin.write("quit\n")
                    self._proc.stdin.flush()
                self._proc.wait(timeout=2)
            except Exception:
                try:
                    self._proc.kill()
                except Exception:
                    pass
            finally:
                for stream in (self._proc.stdin, self._proc.stdout, self._proc.stderr):
                    if stream is not None:
                        try:
                            stream.close()
                        except Exception:
                            pass
                self._proc = None

    def __enter__(self) -> "ChessGWEngineClient":
        self.start()
        return self

    def __exit__(self, exc_type, exc, tb) -> None:
        self.close()
