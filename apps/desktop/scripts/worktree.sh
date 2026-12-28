#!/usr/bin/env bash
# A worktree on a new branch, beside the main checkout, that starts with compiled dependencies:
# `apps/desktop/scripts/worktree.sh feat/x` makes ../hypeterminal-feat-x from origin/main.
#
# The builds are APFS clones of the checkout that built last: seconds, and no disk until one side
# changes. The three ht-* crates are left out. Cargo names them alike in every checkout, so with a
# shared or copied build folder a test can run the other checkout's code and call it a pass.
set -euo pipefail
branch=${1:?usage: scripts/worktree.sh <branch> [<start point>]}
cd "$(dirname "$0")"
trees=$(git worktree list --porcelain | sed -n 's/^worktree //p')
main=${trees%%$'\n'*}
to=$main-${branch//\//-}
from=$(while read -r tree; do
	debug=$tree/apps/desktop/target/debug
	[[ ! -d "$debug/build" ]] || echo "$(stat -f %m "$debug") $debug"
done <<<"$trees" | sort -rn | sed -n '1s/^[0-9]* //p')
git worktree add --no-track -b "$branch" "$to" "${2:-origin/main}"

if [[ -n "$from" ]]; then
	cd "$to/apps/desktop"
	mkdir -p target/debug
	echo "Signature: 8a477f597d28d172789f06886806bc55" >target/CACHEDIR.TAG # or cargo won't clean it
	# Cargo 1.100 keeps everything in build/, older versions also use deps/ and .fingerprint/.
	built=("$from/build")
	for part in deps .fingerprint; do [[ ! -d "$from/$part" ]] || built+=("$from/$part"); done
	lockf -k "$from/.cargo-build-lock" cp -cRp "${built[@]}" target/debug/
	CARGO_TARGET_DIR=target cargo clean -q --locked -p ht-core -p ht-hl -p ht-desktop
fi
echo "$to"
