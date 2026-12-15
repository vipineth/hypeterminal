#!/usr/bin/env bash
# The single gate for apps/desktop. Exit code is the verdict.
#   verify.sh            static checks, unit and parity tests, build
#   verify.sh --vectors  also regenerate golden vectors from the TS code and fail on drift
#   verify.sh --live     also run live network tests (read-only mainnet, testnet for orders)
#   verify.sh --ui       also launch the real app and run every driver scenario
#   verify.sh --all      everything
set -euo pipefail
cd "$(dirname "$0")/.."

vectors=0 live=0 ui=0
for arg in "$@"; do
	case "$arg" in
	--vectors) vectors=1 ;;
	--live) live=1 ;;
	--ui) ui=1 ;;
	--all) vectors=1 live=1 ui=1 ;;
	*) echo "unknown flag: $arg" >&2; exit 2 ;;
	esac
done

step() { printf '\n== %s\n' "$*"; }

step fmt
cargo fmt --all --check

step clippy
cargo clippy --workspace --all-targets --features ht-desktop/driver -- -D warnings

step test
cargo test --workspace --quiet

step build
cargo build --features ht-desktop/driver --quiet

if ((vectors)); then
	step vectors
	scripts/gen-vectors.sh
	git diff --exit-code -- fixtures/vectors || { echo "golden vectors drifted from the TS code" >&2; exit 1; }
	untracked=$(git ls-files --others --exclude-standard -- fixtures/vectors)
	[[ -z "$untracked" ]] || { echo "untracked vectors: $untracked" >&2; exit 1; }
fi

if ((live)); then
	step live
	# Testnet keys live in the main checkout's web app env file, never in the repo or a worktree.
	main_checkout=$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")
	export HT_TESTNET_ENV_FILE="${HT_TESTNET_ENV_FILE:-$main_checkout/apps/terminal/.env.local}"
	cargo test --workspace --quiet -- --ignored live_
fi

if ((ui)); then
	step ui
	scripts/drive.sh
fi

printf '\nverify: PASS\n'
