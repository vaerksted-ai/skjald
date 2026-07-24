"""Wrapper around the cua-driver CLI, exposed as a dict of functions matching
the shape cua_agent.computers.custom.CustomComputerHandler expects (only
'screenshot' is required; everything else is optional).

Known simplification: type_text/press_key require a target pid on Windows,
but a desktop-scope vision loop only knows screen pixel coordinates. We
resolve pid by finding the topmost on-screen window whose bounds contain the
last-clicked point. This is good enough for a v0 demo, not robust for every
app (XAML/WinUI3 hosts need element_index for reliable typing, which this
heuristic does not attempt to resolve).
"""

import base64
import json
import os
import shutil
import subprocess
import tempfile
from pathlib import Path
from typing import Any, Dict, List, Optional, Union

_DEFAULT_WINDOWS_DRIVER_PATH = (
    Path(os.environ.get("LOCALAPPDATA", ""))
    / "Programs" / "Cua" / "cua-driver" / "bin" / "cua-driver.exe"
)


def _resolve_driver_path() -> str:
    env_path = os.environ.get("CUA_DRIVER_PATH")
    if env_path:
        return env_path
    on_path = shutil.which("cua-driver")
    if on_path:
        return on_path
    if _DEFAULT_WINDOWS_DRIVER_PATH.exists():
        return str(_DEFAULT_WINDOWS_DRIVER_PATH)
    raise RuntimeError(
        "cua-driver executable not found. Set CUA_DRIVER_PATH or ensure "
        "cua-driver is on PATH."
    )


CUA_DRIVER_EXE = _resolve_driver_path()

_last_click_xy: Optional[tuple] = None


def _call(tool: str, args: Dict[str, Any]) -> Dict[str, Any]:
    proc = subprocess.run(
        [CUA_DRIVER_EXE, "call", tool, "--args", json.dumps(args)],
        capture_output=True,
        text=True,
        timeout=30,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"cua-driver call {tool} failed: {proc.stderr.strip() or proc.stdout.strip()}")
    out = proc.stdout.strip()
    try:
        return json.loads(out)
    except json.JSONDecodeError:
        raise RuntimeError(f"cua-driver call {tool} returned non-JSON: {out!r}")


def _pid_at(x: float, y: float) -> Optional[int]:
    result = _call("list_windows", {"on_screen_only": True})
    windows = result.get("windows", [])
    candidates = [
        w for w in windows
        if w["bounds"]["x"] <= x <= w["bounds"]["x"] + w["bounds"]["width"]
        and w["bounds"]["y"] <= y <= w["bounds"]["y"] + w["bounds"]["height"]
    ]
    if not candidates:
        return None
    candidates.sort(key=lambda w: w.get("z_index", 0), reverse=True)
    return candidates[0]["pid"]


def capture_screenshot_bytes() -> bytes:
    """Capture the desktop and return raw PNG bytes (used by the propose step)."""
    with tempfile.NamedTemporaryFile(suffix=".png", delete=False) as tmp:
        out_path = Path(tmp.name)
    try:
        _call("get_desktop_state", {"screenshot_out_file": str(out_path).replace("\\", "/")})
        return out_path.read_bytes()
    finally:
        out_path.unlink(missing_ok=True)


def screenshot() -> bytes:
    return capture_screenshot_bytes()


def get_dimensions() -> tuple:
    result = _call("get_screen_size", {})
    return (result["width"], result["height"])


def get_environment() -> str:
    return "windows"


def click(x: float, y: float, button: str = "left") -> None:
    global _last_click_xy
    _last_click_xy = (x, y)
    _call("click", {"x": x, "y": y, "button": button})


def double_click(x: float, y: float) -> None:
    global _last_click_xy
    _last_click_xy = (x, y)
    _call("click", {"x": x, "y": y, "count": 2})


def move(x: float, y: float) -> None:
    _call("move_cursor", {"x": x, "y": y})


def type_text(text: str) -> None:
    pid = _pid_at(*_last_click_xy) if _last_click_xy else None
    if pid is None:
        raise RuntimeError("type_text: no known target pid (click somewhere first)")
    _call("type_text", {"pid": pid, "text": text})


def keypress(keys: Union[List[str], str]) -> None:
    pid = _pid_at(*_last_click_xy) if _last_click_xy else None
    if isinstance(keys, str):
        keys = [keys]
    if len(keys) == 1:
        args = {"key": keys[0]}
        if pid is not None:
            args["pid"] = pid
        _call("press_key", args)
    else:
        args = {"keys": keys}
        if pid is not None:
            args["pid"] = pid
        _call("hotkey", args)


def scroll(x: float, y: float, scroll_x: float, scroll_y: float) -> None:
    pid = _pid_at(x, y)
    args = {"x": x, "y": y, "delta_x": scroll_x, "delta_y": scroll_y}
    if pid is not None:
        args["pid"] = pid
    _call("scroll", args)


def wait(ms: int = 1000) -> None:
    import time
    time.sleep(ms / 1000.0)


FUNCTIONS: Dict[str, Any] = {
    "screenshot": screenshot,
    "get_dimensions": get_dimensions,
    "get_environment": get_environment,
    "click": click,
    "double_click": double_click,
    "move": move,
    "type": type_text,
    "keypress": keypress,
    "scroll": scroll,
    "wait": wait,
}
