#!/usr/bin/env bash
# Proves drive.sh's secret path leaves no copy of a key behind. A throwaway scenario (outside
# scripts/scenarios, so a plain drive.sh never runs it) has its prep print a made-up agent key,
# which the scenario types into the connect dialog. drive.sh runs it traced (`bash -x`), the way
# a debugging run would, with the trace saved under target/verify. Then:
#   - the key reached the app: it was checked with Hyperliquid (or the check was refused),
#     not rejected as malformed;
#   - no file under target/verify holds the key: not the trace, the replies or the app's stderr;
#   - drive.sh and every prep read secrets without a here-string or heredoc, which bash 3.2
#     writes to a temp file.
set -euo pipefail
set +x
cd "$(dirname "$0")/.."
out="$PWD/target/verify"
mkdir -p "$out"
# A valid key no account has approved: 32 bytes of 0x5e. Never a real one.
sentinel=0x$(printf '5e%.0s' {1..32})
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
cat >"$dir/sentinel.prep" <<PREP
#!/usr/bin/env bash
printf 'HT_DRIVE_AGENT_KEY=%s\n' "$sentinel"
PREP
chmod +x "$dir/sentinel.prep"
printf '{"network":"testnet"}\n' >"$dir/sentinel.settings.json"
cat >"$dir/sentinel.drive" <<'DRIVE'
windows
wait 4000
click id:account-button
wait 500
click id:connect-mode-key
wait 300
click id:connect-address
type 0x0000000000000000000000000000000000000001
click id:connect-key
type $HT_DRIVE_AGENT_KEY
click id:connect-submit
wait 5000
find id:connect-error
quit
DRIVE

HT_SCENARIOS_DIR="$dir" bash -x scripts/drive.sh sentinel 2>"$out/sentinel.trace" || true
fail=0
# Either answer means the key parsed; a malformed one reads "Enter the API wallet's private key".
if ! grep -qE 'no approval for this key|Could not check with Hyperliquid' "$out/sentinel.replies"; then
	echo "secret-sentinel: the made-up key never reached the app (see $out/sentinel.replies)" >&2
	fail=1
fi
if leaks=$(grep -rlF -- "${sentinel#0x}" "$out"); then
	echo "secret-sentinel: the key was written to: $leaks" >&2
	fail=1
fi
if grep -nE '<<' scripts/drive.sh scripts/scenarios/*.prep; then
	echo "secret-sentinel: a here-string or heredoc in drive.sh or a prep (bash 3.2 writes it to a temp file)" >&2
	fail=1
fi
((fail == 0)) && echo "secret-sentinel: the key reached the app and left no copy under target/verify"
exit $fail
