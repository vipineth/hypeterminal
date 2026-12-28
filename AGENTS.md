# Native desktop work

For the Mac app, check `git worktree list` and `git status --short` before starting. Reuse the checkout for your branch. For a new one, `apps/desktop/scripts/worktree.sh <branch>` clones the compiled dependencies of the checkout that built last. Each checkout keeps its own `apps/desktop/target`: with a shared `CARGO_TARGET_DIR`, a test can run another checkout’s code and pass.

Run desktop commands from `apps/desktop`.

- Choose `ht-core` for market rules, order calculations and signing, `ht-hl` for HTTP and WebSockets, or `ht-desktop` for GPUI panels and state.
- Check the affected crate with `cargo check --locked -p <crate>`. Launch the app with temporary settings using `HT_PROFILE=verify cargo run --locked -p ht-desktop`.
- Before handoff, run `scripts/verify.sh`. For UI changes, also run `scripts/drive.sh shell layout connect`. Compare screenshots in `target/verify` with the web terminal at the same market and window size.
- To reclaim space, preview with `scripts/clean.sh --dry-run` before running `scripts/clean.sh`. The [desktop guide](apps/desktop/README.md#develop) covers setup, web fixtures, cleanup and Mac packaging.

Keep mainnet read-only during tests. Only run `scripts/verify.sh --live`, `--ui`, `--all` or the full `scripts/drive.sh` suite with approval to trade on testnet. These commands can place orders.
