#!/usr/bin/env bash
# usage: cleanup.sh [port] [session]   stops only the server this skill started; tabs are closed by id by the agent that opened them; evidence in .verify/runs is kept
ROOT=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
PORT=${1:-4320}
SESSION=${2:-verify-hypeterminal}
PIDF="$ROOT/.verify/state/server-$PORT.pid"
if [ -f "$PIDF" ]; then
	pid=$(cat "$PIDF")
	pkill -P "$pid" 2>/dev/null; kill "$pid" 2>/dev/null
	rm -f "$PIDF"; echo "stopped server pid $pid"
fi
echo "close your own tab by id: ab tab close <id> (the id ab tab new printed); this script never closes tabs"
echo "evidence kept in $ROOT/.verify/runs"
