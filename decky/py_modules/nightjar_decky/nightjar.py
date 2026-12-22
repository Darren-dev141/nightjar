"""Asks the installed Nightjar in JSON (`nightjar json`, docs/json-interface.md)."""

from __future__ import annotations

import json
import subprocess
import threading
import time
from typing import Any, Callable, Mapping, Sequence

from .copies import Copy, Runner, run

# The interface this plugin was written for. A higher number may mean something else.
INTERFACE = 1
# A command line Nightjar does not know: one from before `nightjar json`.
EXIT_USAGE = 64

ASK_TIMEOUT = 30.0
# Loads the covers that are missing.
COVERS_TIMEOUT = 60.0
# The PC answers once the game has closed.
QUIT_TIMEOUT = 90.0


def refusal(code: str, message: str) -> dict[str, Any]:
    return {"ok": False, "error": {"code": code, "message": message}}


def _object(line: str) -> dict[str, Any] | None:
    try:
        value = json.loads(line)
    except ValueError:
        return None
    return value if isinstance(value, dict) and isinstance(value.get("ok"), bool) else None


def ask(
    copy: Copy | None,
    env: Mapping[str, str],
    args: Sequence[str],
    timeout: float = ASK_TIMEOUT,
    runner: Runner = run,
) -> dict[str, Any]:
    """One request. Always an object with `ok`, and `error` when that is false."""
    if copy is None:
        return refusal("not_installed", "Nightjar is not installed yet.")
    try:
        done = runner(copy.argv("json", *args), env, timeout)
    except subprocess.TimeoutExpired:
        return refusal("timeout", "Nightjar did not answer in time. Try again.")
    except OSError as error:
        return refusal("failed", f"Nightjar did not start: {error}")
    if done.returncode == EXIT_USAGE:
        return refusal("too_old", "This Nightjar is too old for the plugin. Update it below.")
    lines = [line for line in done.stdout.splitlines() if line.strip()]
    answer = _object(lines[-1]) if lines else None
    if answer is None:
        words = (done.stderr or "").strip().splitlines()
        return refusal("failed", words[-1] if words else "Nightjar gave no answer.")
    if answer.get("interface") != INTERFACE:
        return refusal("too_new", "This plugin is too old for your Nightjar. Update the plugin.")
    return answer


class StateWatch:
    """Follows what Nightjar streams, in one process, while the panel is on screen.

    The panel renews it. A panel that went away without a word lets it run out.
    """

    LEASE = 45.0

    def __init__(self, tell: Callable[[dict[str, Any]], None]) -> None:
        self._tell = tell
        self._lock = threading.Lock()
        self._until = 0.0
        self._process: subprocess.Popen[str] | None = None

    def renew(self, copy: Copy, env: Mapping[str, str]) -> None:
        with self._lock:
            self._until = time.monotonic() + self.LEASE
            if self._process is not None:
                return
            process = subprocess.Popen(
                copy.argv("json", "state", "--watch"),
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.DEVNULL,
                text=True,
                encoding="utf-8",
                errors="replace",
                env=dict(env),
            )
            self._process = process
        threading.Thread(target=self._follow, args=(process,), name="nightjar-state", daemon=True).start()

    def _follow(self, process: subprocess.Popen[str]) -> None:
        last = None
        assert process.stdout is not None
        # Nightjar writes a line a second, so the lease is looked at as often.
        for line in process.stdout:
            with self._lock:
                if self._process is not process or time.monotonic() > self._until:
                    break
            if line != last and (state := _object(line)) is not None:
                last = line
                self._tell(state)
        with self._lock:
            if self._process is process:
                self._process = None
        self._end(process)

    @staticmethod
    def _end(process: subprocess.Popen[str]) -> None:
        # Inside a Flatpak, Nightjar itself ends at its next line: nobody reads it any more.
        if process.stdout is not None:
            process.stdout.close()
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()

    def stop(self) -> None:
        with self._lock:
            process, self._process = self._process, None
        if process is not None:
            process.terminate()
