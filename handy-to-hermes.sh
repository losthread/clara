#!/bin/bash
# Handy paste target: types the transcript into the Hermes CLI session in Terminal.app.
# Handy runs this with the transcript as $1 (Settings -> Paste Method = External Script).
set -euo pipefail

text="${1:-}"
[[ -n "$text" ]] || exit 0

pid=$(pgrep -nf 'bin/hermes' || true)
[[ -n "$pid" ]] || { osascript -e 'display notification "Hermes not running" with title "Handy"'; exit 1; }
tty="/dev/$(ps -o tty= -p "$pid" | tr -d ' ')"

prev_app=$(osascript -e 'tell application "System Events" to get name of first process whose frontmost is true')
prev_clip=$(pbpaste)   # ponytail: text clipboard only; image/file clipboards are not preserved

printf '%s' "$text" | pbcopy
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
printf '%s' "$prev_clip" | pbcopy

osascript -e "tell application \"$prev_app\" to activate" >/dev/null 2>&1 || true
