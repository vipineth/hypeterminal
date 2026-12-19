#!/usr/bin/env bash
# The single gate for apps/desktop. Exit code is the verdict.
#   verify.sh            static checks, unit and parity tests, build
#   verify.sh --vectors  also regenerate golden vectors from the TS code and fail on drift
#   verify.sh --live     also run live network tests (read-only mainnet, testnet for orders)
#   verify.sh --ui       also run the real app through every scenario, including testnet orders,
#                        and check that the driver leaves no copy of the key
#   verify.sh --bundle   also build the macOS .app and .dmg, check them, and launch the bundled binary
#   verify.sh --all      everything
set -euo pipefail
cd "$(dirname "$0")/.."

vectors=0 live=0 ui=0 bundle=0
for arg in "$@"; do
	case "$arg" in
	--vectors) vectors=1 ;;
	--live) live=1 ;;
	--ui) ui=1 ;;
	--bundle) bundle=1 ;;
	--all) vectors=1 live=1 ui=1 bundle=1 ;;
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
	step secret-sentinel
	scripts/secret-sentinel.sh
fi

if ((bundle)); then
	step bundle
	scripts/bundle.sh --dmg
	app=target/bundle/HypeTerminal.app
	contents=$app/Contents
	bin=$contents/MacOS/hypeterminal
	plutil -lint "$contents/Info.plist"
	codesign --verify --deep --strict --verbose=1 "$app"
	lipo -info "$bin"
	archs=$(lipo -archs "$bin")
	[[ "$archs" == *arm64* && "$archs" == *x86_64* ]] || { echo "not universal: $archs" >&2; exit 1; }
	plist_min=$(plutil -extract LSMinimumSystemVersion raw -o - "$contents/Info.plist")
	for arch in $archs; do
		minos=$(vtool -arch "$arch" -show-build "$bin" | awk '/minos/ {print $2}')
		[[ "$minos" == "$plist_min" ]] || { echo "$arch minos $minos != LSMinimumSystemVersion $plist_min" >&2; exit 1; }
	done
	[[ -s "$contents/Resources/HypeTerminal.icns" ]] || { echo "missing icon" >&2; exit 1; }
	du -sh "$app" target/bundle/*.dmg

	# Launch the bundled binary itself (never `open`: the Mac is driven remotely) with a throwaway
	# data dir and an in-memory keystore, so no Keychain dialog can block an unattended run.
	data=$(mktemp -d)
	HT_DATA_DIR="$data" HT_KEYSTORE=memory "$bin" >"$data/stdout" 2>"$data/stderr" &
	pid=$!
	sleep 5
	kill -0 "$pid" 2>/dev/null || { echo "bundled app exited within 5 s:" >&2; cat "$data/stderr" >&2; exit 1; }
	kill -TERM "$pid"
	for _ in {1..50}; do kill -0 "$pid" 2>/dev/null || break; sleep 0.1; done
	if kill -0 "$pid" 2>/dev/null; then
		kill -KILL "$pid"
		echo "bundled app ignored SIGTERM" >&2
		exit 1
	fi
	status=0
	wait "$pid" || status=$?
	echo "bundled app: alive after 5 s, exited on SIGTERM (status $status)"
	rm -rf "$data"
fi

printf '\nverify: PASS\n'
