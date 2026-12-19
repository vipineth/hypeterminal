#!/usr/bin/env bash
# Keep packaged builds and UI captures in target/bundle and target/verify.
set -euo pipefail
cd "$(dirname "$0")/.."

if (( $# > 1 )) || [[ $# == 1 && ${1:-} != --dry-run ]]; then
	echo "usage: scripts/clean.sh [--dry-run]" >&2
	exit 2
fi

# Avoid creating .rustc_info.json during a dry run.
export CARGO_CACHE_RUSTC_INFO=0

# Cargo cleans the host profile even with --target. Each Mac slice needs its own root.
for root in target target/aarch64-apple-darwin target/x86_64-apple-darwin; do
	if [[ -L "$root" || -L "$root/debug" || -L "$root/release" ]]; then
		echo "Refusing to clean through a symlink in $root" >&2
		exit 1
	fi
	[[ -f "$root/CACHEDIR.TAG" ]] || continue
	export CARGO_BUILD_BUILD_DIR="$root"
	if [[ -d "$root/debug" ]]; then
		echo "$root/debug"
		cargo clean --frozen --target-dir "$root" --profile dev "$@"
	fi
	if [[ -d "$root/release" ]]; then
		echo "$root/release"
		cargo clean --frozen --target-dir "$root" --release "$@"
	fi
done
