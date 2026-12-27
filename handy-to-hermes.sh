#!/bin/bash
# Handy paste target (Settings -> Paste Method = External Script).
# Handy runs this with the transcript as $1.
# Triggered by Clara (stamp fresh) -> paste into the Hermes session in Terminal.app.
# Otherwise -> paste into the focused app, like Handy normally would.
set -euo pipefail

text="${1:-}"
[[ -n "$text" ]] || exit 0

STAMP="$HOME/.cache/clara/last_wake"
WAKE_WINDOW=120
wake=0
[[ -f "$STAMP" ]] && wake=$(stat -f %m "$STAMP")
to_hermes=$(( $(date +%s) - wake <= WAKE_WINDOW ))

prev_app=""
if (( to_hermes )); then
  prev_app=$(osascript -e 'tell application "System Events" to get name of first process whose frontmost is true')
fi
prev_clip=$(pbpaste)   # ponytail: text clipboard only; image/file clipboards are not preserved

printf '%s' "$text" | pbcopy

if (( to_hermes )); then
  pid=$(pgrep -nf 'bin/hermes' || true)
  [[ -n "$pid" ]] || { osascript -e 'display notification "Hermes not running" with title "Handy"'; printf '%s' "$prev_clip" | pbcopy; exit 1; }
  tty="/dev/$(ps -o tty= -p "$pid" | tr -d ' ')"
  osascript - "$tty" <<'APPLESCRIPT'
on run argv
  set targetTTY to item 1 of argv
  tell application "Terminal"
    activate
    repeat with w in windows
      if (tty of selected tab of w) is targetTTY then
        set frontmost of w to true
        exit repeat
      end if
    end repeat
  end tell
  delay 0.15
  tell application "System Events"
    keystroke "v" using command down
    delay 0.1
    key code 36
  end tell
end run
APPLESCRIPT
else
  osascript -e 'tell application "System Events" to keystroke "v" using command down'
fi

sleep 0.4
printf '%s' "$prev_clip" | pbcopy
[[ -n "$prev_app" ]] && osascript -e "tell application \"$prev_app\" to activate" >/dev/null 2>&1 || true
