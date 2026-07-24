"""Agent Command sidecar: stdio JSON-line protocol for propose/execute.

Reads one JSON object per line from stdin, writes one or more JSON objects
per line to stdout.

  {"type":"ping"}
    -> {"type":"pong"}

  {"type":"propose","transcript":"..."}
    -> {"type":"proposal","text":"1. ...\\n2. ..."}
    or {"type":"error","message":"..."}

  {"type":"execute","plan":"1. ...\\n2. ..."}
    -> zero or more {"type":"progress","data":{...}} lines
    -> terminal {"type":"done"} or {"type":"error","message":"..."}

  {"type":"shutdown"}
    -> {"type":"shutdown_ack"}, then the process exits

v0 prototype: requests are handled one at a time (no concurrency), no
bundling/packaging -- run manually inside a venv per README.md.
"""

import argparse
import asyncio
import base64
import json
import sys
import traceback

import litellm

from driver_functions import FUNCTIONS, capture_screenshot_bytes

PROPOSE_SYSTEM_PROMPT = (
    "You control a desktop-automation agent. Given a spoken command and a "
    "screenshot of the current desktop, output a short numbered plain-text "
    "list of concrete UI actions (e.g. 'Click the \"Todo\" column', 'Drag "
    "the \"testing\" card to the \"In Progress\" column', 'Double-click the "
    "card title and type \"e2e testing\"'). Output ONLY the numbered list, "
    "nothing else."
)


def _emit(obj: dict) -> None:
    try:
        line = json.dumps(obj)
    except TypeError:
        line = json.dumps({"type": obj.get("type", "progress"), "text": str(obj)})
    sys.stdout.write(line + "\n")
    sys.stdout.flush()


def _extract_text(message: dict) -> str:
    """qwen3-vl is a reasoning model: when it doesn't emit a tool call, its
    answer sometimes lands entirely in reasoning_content while content stays
    empty. Prefer content; fall back to reasoning_content so propose never
    silently returns an empty plan."""
    content = (message.get("content") or "").strip()
    if content:
        return content
    return (message.get("reasoning_content") or "").strip()


async def handle_propose(req: dict, vision_model: str, api_base: str) -> dict:
    transcript = req.get("transcript", "")
    try:
        screenshot_bytes = capture_screenshot_bytes()
    except Exception as e:
        return {"type": "error", "message": f"screenshot failed: {e}"}

    data_uri = "data:image/png;base64," + base64.b64encode(screenshot_bytes).decode("ascii")

    try:
        resp = await litellm.acompletion(
            model=f"openai/{vision_model}",
            api_base=api_base,
            api_key="ollama",
            messages=[
                {"role": "system", "content": PROPOSE_SYSTEM_PROMPT},
                {
                    "role": "user",
                    "content": [
                        {"type": "text", "text": f"Spoken command: {transcript}"},
                        {"type": "image_url", "image_url": {"url": data_uri}},
                    ],
                },
            ],
        )
    except Exception as e:
        return {"type": "error", "message": f"vision model call failed: {e}"}

    message = resp.model_dump()["choices"][0]["message"]
    text = _extract_text(message)
    if not text:
        return {"type": "error", "message": "model returned an empty plan"}
    return {"type": "proposal", "text": text}


async def handle_execute(req: dict, vision_model: str, api_base: str) -> None:
    from cua_agent import ComputerAgent

    plan = req.get("plan", "")
    prompt = (
        "Execute the following plan on the current desktop, step by step. "
        "Take a screenshot before your first action to ground yourself.\n\n"
        f"{plan}"
    )

    try:
        agent = ComputerAgent(
            model=f"openai/{vision_model}",
            api_base=api_base,
            api_key="ollama",
            tools=[FUNCTIONS],
        )
        async for chunk in agent.run(prompt):
            _emit({"type": "progress", "data": chunk})
        _emit({"type": "done"})
    except Exception as e:
        _emit({"type": "error", "message": f"{e}\n{traceback.format_exc()}"})


async def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--ollama-endpoint", default="http://localhost:11434")
    parser.add_argument("--vision-model", default="qwen3-vl:8b")
    args = parser.parse_args()

    api_base = args.ollama_endpoint.rstrip("/") + "/v1"

    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            req = json.loads(line)
        except json.JSONDecodeError:
            _emit({"type": "error", "message": f"invalid JSON: {line!r}"})
            continue

        req_type = req.get("type")
        if req_type == "ping":
            _emit({"type": "pong"})
        elif req_type == "propose":
            _emit(await handle_propose(req, args.vision_model, api_base))
        elif req_type == "execute":
            await handle_execute(req, args.vision_model, api_base)
        elif req_type == "shutdown":
            _emit({"type": "shutdown_ack"})
            break
        else:
            _emit({"type": "error", "message": f"unknown request type: {req_type!r}"})


if __name__ == "__main__":
    asyncio.run(main())
