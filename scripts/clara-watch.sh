#!/bin/sh
# Start Clara only while the Hermes TUI is running in a terminal.
set -u
BIN="${CLARA_BIN:-/Users/parth/Desktop/bots/clara/target/release/clara}"

hermes_running() {
    ps -axo tty=,command= | awk '$1 !~ /^\?/ && /hermes_cli\.main/ { found=1 } END { exit !found }'
}

child=""
trap 'kill "$child" 2>/dev/null; exit 0' TERM INT
while true; do
    if hermes_running; then
        if [ -z "$child" ] || ! kill -0 "$child" 2>/dev/null; then
            "$BIN" &
            child=$!
        fi
    elif [ -n "$child" ]; then
        kill "$child" 2>/dev/null
        wait "$child" 2>/dev/null
        child=""
    fi
    sleep 2
done
