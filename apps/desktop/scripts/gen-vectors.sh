#!/usr/bin/env bash
# Regenerates fixtures/vectors/*.json by running the web app's TS code (see gen-vectors.ts).
set -euo pipefail
exec node "$(dirname "$0")/gen-vectors.mjs"
