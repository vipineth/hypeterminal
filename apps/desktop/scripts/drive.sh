#!/usr/bin/env bash
# Launch the real app under the gpui-kit driver and run scenario files.
# Each scenario in scripts/scenarios/*.drive is one driver command per line ('#' comments allowed).
# $OUT in a scenario expands to target/verify. Every reply must be {"ok":true...}.
# A line `expect-exit` is not sent: the app must have quit by then, so no command after it may answer. An executable
# scripts/scenarios/<name>.check then gets the replies file and must exit 0.
#   drive.sh                 run every scenario
#   drive.sh shell market    run named scenarios
set -euo pipefail
cd "$(dirname "$0")/.."
out="$PWD/target/verify"
mkdir -p "$out"
bin=target/debug/hypeterminal
# Always rebuild with the driver: a plain `cargo test` can leave a driver-less binary behind.
cargo build --features ht-desktop/driver --quiet

if (($#)); then
	scenarios=()
	for name in "$@"; do scenarios+=("scripts/scenarios/$name.drive"); done
else
	scenarios=(scripts/scenarios/*.drive)
fi

fail=0
for file in "${scenarios[@]}"; do
	name=$(basename "$file" .drive)
	lines=$(grep -v '^\s*#' "$file" | grep -v '^\s*$' | sed "s#\$OUT#$out#g")
	commands=$(printf '%s\n' "$lines" | grep -vx 'expect-exit')
	expected=$(printf '%s\n' "$lines" | sed '/^expect-exit$/,$d' | wc -l | tr -d ' ')
	replies=$(printf '%s\n' "$commands" |
		GPUI_KIT_DRIVER=stdin GPUI_KIT_DRIVER_SIZE="${HT_DRIVE_SIZE:-1440x900}" HT_PROFILE="${HT_PROFILE:-verify}" \
			perl -e 'alarm shift; exec @ARGV' "${HT_DRIVE_TIMEOUT:-120}" "$bin" 2>"$out/$name.stderr" | grep '^{' || true)
	printf '%s\n' "$replies" >"$out/$name.replies"
	got=$(printf '%s\n' "$replies" | grep -c '"ok":true' || true)
	answered=$(printf '%s\n' "$replies" | grep -c '^{' || true)
	[[ "$answered" == "$got" ]] || got=-1
	check="scripts/scenarios/$name.check"
	if [[ "$got" == "$expected" ]] && { [[ ! -x "$check" ]] || "$check" "$out/$name.replies"; }; then
		echo "drive $name: $got/$expected ok"
	else
		echo "drive $name: FAIL $got/$expected ok (see $out/$name.replies, $out/$name.stderr)" >&2
		fail=1
	fi
done
exit $fail
