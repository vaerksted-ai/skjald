#!/bin/bash
# Sourced by the dev run scripts. Defines `run_logged <command...>`: runs the command with
# its output on the terminal AND in frontend/logs/dev.log (the previous run is kept as
# dev.log.prev), and returns the command's own exit status. The file has no colour codes,
# so it can be read or pasted as it is.
DEV_LOG_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/logs"
DEV_LOG="$DEV_LOG_DIR/dev.log"

run_logged() {
    mkdir -p "$DEV_LOG_DIR"
    [ -f "$DEV_LOG" ] && mv "$DEV_LOG" "$DEV_LOG.prev"
    echo "Logging to $DEV_LOG"
    NO_COLOR=1 "$@" 2>&1 | tee "$DEV_LOG"
    return "${PIPESTATUS[0]}"
}
