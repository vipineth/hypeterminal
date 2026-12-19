#!/usr/bin/env bash
# Launch the real app under the gpui-kit driver and run scenario files.
# Each scenario in scripts/scenarios/*.drive is one driver command per line ('#' comments allowed).
# $OUT in a scenario expands to target/verify. Every reply must be {"ok":true...}.
# A line `expect-exit` is not sent: the app must have exited cleanly by then. The quit shortcut
# may exit before the driver thread writes its reply. No command after the marker may answer. An executable
# scripts/scenarios/<name>.check then gets the replies file and must exit 0.
# Optional per scenario:
#   <name>.settings.json  the app starts from a fresh data dir holding it as settings.json (e.g. testnet)
#   <name>.prep           executable; prints KEY=VALUE lines, and each $KEY in the scenario becomes VALUE.
#                         Values (keys among them) are substituted in bash and piped to the app: they never
#                         reach argv, a file or the replies.
#   <name>.after          executable; always runs after the app quits, with the out dir (redaction, cleanup)
#   drive.sh shell layout connect    check the UI without sending orders
#   drive.sh                         run every scenario, including testnet orders
set -euo pipefail
# Prep values can be keys: a trace (`bash -x drive.sh`) would print them, so tracing stays off.
set +x
cd "$(dirname "$0")/.."
out="$PWD/target/verify"
mkdir -p "$out"
# Testnet keys live in the main checkout's web app env file, as for verify.sh --live.
main_checkout=$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")
export HT_TESTNET_ENV_FILE="${HT_TESTNET_ENV_FILE:-$main_checkout/apps/terminal/.env.local}"
bin=target/debug/hypeterminal
# Always rebuild with the driver: a plain `cargo test` can leave a driver-less binary behind.
cargo build --features ht-desktop/driver --quiet

# secret-sentinel.sh points this at a throwaway scenario.
dir=${HT_SCENARIOS_DIR:-scripts/scenarios}
if (($#)); then
	scenarios=()
	for name in "$@"; do scenarios+=("$dir/$name.drive"); done
else
	scenarios=("$dir"/*.drive)
fi

fail=0
for file in "${scenarios[@]}"; do
	name=$(basename "$file" .drive)
	lines=$(grep -v '^\s*#' "$file" | grep -v '^\s*$' | sed "s#\$OUT#$out#g")
	base="$dir/$name"
	if [[ -x "$base.prep" ]]; then
		prep=$("$base.prep") || { echo "drive $name: FAIL prep" >&2; fail=1; continue; }
		while IFS= read -r pair; do
			[[ "$pair" == *=* ]] || continue
			lines=${lines//\$${pair%%=*}/${pair#*=}}
		# Process substitution, not a here-string: bash 3.2 writes a here-string to a temp file.
		done < <(printf '%s\n' "$prep")
		unset prep pair
	fi
	data_env=()
	if [[ -f "$base.settings.json" ]]; then
		data=$(mktemp -d)
		cp "$base.settings.json" "$data/settings.json"
		data_env=(HT_DATA_DIR="$data")
	fi
	commands=$(printf '%s\n' "$lines" | grep -vx 'expect-exit')
	expected=$(printf '%s\n' "$lines" | sed '/^expect-exit$/,$d' | wc -l | tr -d ' ')
	expect_exit=0
	if printf '%s\n' "$lines" | grep -qx 'expect-exit'; then expect_exit=1; fi
	status=0
	replies=$(printf '%s\n' "$commands" |
		env ${data_env[@]+"${data_env[@]}"} GPUI_KIT_DRIVER=stdin GPUI_KIT_DRIVER_SIZE="${HT_DRIVE_SIZE:-1440x900}" HT_PROFILE="${HT_PROFILE:-verify}" \
			perl -e 'alarm shift; exec @ARGV' "${HT_DRIVE_TIMEOUT:-120}" "$bin" 2>"$out/$name.stderr" | grep '^{') || status=$?
	unset lines commands
	printf '%s\n' "$replies" >"$out/$name.replies"
	[[ -x "$base.after" ]] && { "$base.after" "$out" || fail=1; }
	[[ ${#data_env[@]} -gt 0 ]] && rm -rf "$data"
	got=$(printf '%s\n' "$replies" | grep -c '"ok":true' || true)
	answered=$(printf '%s\n' "$replies" | grep -c '^{' || true)
	[[ "$answered" == "$got" ]] || got=-1
	check="$dir/$name.check"
	if ((status == 0 && (got == expected || (expect_exit && expected > 1 && got == expected - 1)))) &&
		{ [[ ! -x "$check" ]] || "$check" "$out/$name.replies"; }; then
		if ((expect_exit)); then
			echo "drive $name: $got replies, clean exit"
			continue
		fi
		echo "drive $name: $got/$expected ok"
	else
		echo "drive $name: FAIL $got/$expected ok, exit $status (see $out/$name.replies, $out/$name.stderr)" >&2
		fail=1
	fi
done
exit $fail
