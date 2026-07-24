# agent-sidecar

Experimental, throwaway-quality Python sidecar for the "Agent Command" HUD
button prototype (see the plan doc for full context). Not bundled or
packaged -- set up manually and point Rust at it via an env var.

## Setup

```bash
cd agent-sidecar
python -m venv .venv

# Windows
.venv\Scripts\pip install -r requirements.txt

# macOS/Linux
.venv/bin/pip install -r requirements.txt
```

Pull a local vision model via Ollama if you haven't already:

```bash
ollama pull qwen3-vl:8b
```

Install [Cua's driver](https://github.com/trycua/cua) (`cua-driver`) and make
sure it's discoverable -- either on `PATH`, or set `CUA_DRIVER_PATH` to its
full binary path.

Point the Tauri app at this sidecar:

```bash
# Windows (PowerShell)
$env:SKJALD_AGENT_SIDECAR = "C:\path\to\agent-sidecar\.venv\Scripts\python.exe;C:\path\to\agent-sidecar\main.py"

# macOS/Linux
export SKJALD_AGENT_SIDECAR=/path/to/agent-sidecar/.venv/bin/python:/path/to/agent-sidecar/main.py
```

(Rust splits on the first `:`/`;` to get `[interpreter, script]` -- see
`agent_command::sidecar::AgentSidecarManager::spawn`.)

## Protocol

Line-delimited JSON over stdin/stdout, mirroring the existing summary
sidecar's shape:

```
{"type":"ping"}                          -> {"type":"pong"}
{"type":"propose","transcript":"..."}    -> {"type":"proposal","text":"1. ...\n2. ..."}
                                          or {"type":"error","message":"..."}
{"type":"execute","plan":"1. ...\n2. ..."} -> repeated {"type":"progress","data":{...}}
                                          -> terminal {"type":"done"} or {"type":"error",...}
{"type":"shutdown"}                      -> {"type":"shutdown_ack"}, process exits
```

## Manual smoke test

```bash
echo '{"type":"ping"}' | .venv/Scripts/python.exe main.py --vision-model qwen3-vl:8b
```

## Known limitations (from the Phase 0 spike)

- **Latency is GPU-VRAM-dependent.** A single vision call took ~7 minutes
  when the GPU had <500MB free VRAM (contended by another running app). With
  headroom, this should be dramatically faster, but hasn't been benchmarked
  clean. If `propose` feels unusably slow, check `ollama ps` for the
  CPU/GPU split before assuming the model itself is the problem.
- **qwen3-vl is a reasoning model.** When it doesn't emit a tool call, its
  answer sometimes lands entirely in `reasoning_content` while `content`
  stays empty. `_extract_text()` in `main.py` already falls back to
  `reasoning_content`, but if you swap models, re-check this still applies.
- **`type_text`/`press_key` need a target pid on Windows**, resolved in
  `driver_functions.py` via a "topmost window under the last click point"
  heuristic. Not robust for XAML/WinUI3-hosted apps -- see that file's
  docstring.
- Routes through `model="openai/<model>"` + an explicit `api_base`, not
  `model="ollama/<model>"`, because `cua_agent.agent` hard-blocks any
  `ollama/`/`ollama_chat/` model string once the conversation contains image
  content. This is intentional, not a workaround to "fix" later.
