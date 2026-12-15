# HypeTerminal desktop (GPUI Kit)

Goal: a native desktop trading terminal for Hyperliquid, built with Rust and GPUI Kit, that lives in this monorepo next to the web app and shares everything it can with it.

Branch `feat/desktop-app`, worktree `../hypeterminal-desktop`. Every module lands as its own commit and must pass `apps/desktop/scripts/verify.sh` first. Decision trail: `docs/plans/desktop-gpui-trail.tsv`.

## Stack

| Layer | Choice | Why |
|---|---|---|
| UI | `gpui-kit` 1.0 (GPUI + gpui-base + gpui-component) | Same split as the web stack (Base UI + our styled layer). Dock layout, virtual tables, charts and a headless UI test harness are included. Longbridge Pro, a trading app, ships on it. |
| Toolchain | Rust 1.100.1, pinned in `apps/desktop/rust-toolchain.toml` | gpui-macros 0.3 calls `str::trim_prefix`, which does not build on 1.99. |
| Async | tokio on a background thread, results sent to GPUI over channels | GPUI owns the main thread. Network code stays UI-free and testable. |
| HTTP / WS | `reqwest` + `tokio-tungstenite`, our own thin client | The info API is JSON POSTs and the WS protocol is a few JSON frames. A third-party SDK is not worth the trust for code that later signs orders. |
| Numbers | Strings from the API, `rust_decimal` only for math | Mirrors `.claude/rules/hyperliquid.md` (keep strings, big.js inline). |
| Signing | `k256` + `sha3` + `rmp-serde` (msgpack), EIP-712 by hand | Small audited primitives. Parity-tested byte for byte against `@nktkas/hyperliquid`. |
| Key storage | macOS Keychain (`keyring` crate) | Agent key never touches disk in plain text. |

## Crates

```
apps/desktop/
  Cargo.toml            workspace
  rust-toolchain.toml
  scripts/verify.sh     the single gate
  scripts/gen-vectors.ts  TS -> JSON golden vectors (runs the web app's own code)
  fixtures/vectors/     committed golden vectors
  crates/ht-core/       pure domain: market model, number rules, order building, signing. No IO.
  crates/ht-hl/         Hyperliquid IO: info client, WS client, reconnect, staleness.
  crates/ht-desktop/    GPUI app: theme, panels, state bridge.
```

`ht-core` stays IO-free so it can compile to wasm later if the web app ever wants it. That is not part of this plan.

## What is shared with the web app

Rust cannot import TS, so we share sources of truth and generated artifacts, never hand copies.

| Shared thing | Source of truth | How desktop uses it |
|---|---|---|
| Design tokens | `packages/ui/src/globals.css` | `ht-desktop/build.rs` parses `:root` and `.dark` custom properties at compile time. A token change on the web rebuilds the desktop theme. |
| Market rules | `apps/terminal/src/domain/market/*`, `domain/trade/orders.ts` | `gen-vectors.ts` runs the TS functions over shared fixtures and writes expected outputs. `ht-core` tests assert the same outputs. |
| Fixtures | `apps/terminal/fixtures/hl-mainnet-meta.json`, `domain/**/__fixtures__` | Read in place by Rust tests. |
| Signing | `@nktkas/hyperliquid` signing | Vectors: fixed throwaway key, fixed actions, expected hash and signature. |
| WS policy | `packages/hl-react/src/internal/websocket/reliability.ts` | Constants mirrored; vectors pin them. |
| Copy | `apps/terminal/src/locales/*/messages.po` | Later module. English strings first. |

## Verification layer

`apps/desktop/scripts/verify.sh [--live] [--ui] [--vectors]`. Exit code is the verdict.

| Tier | Flag | What it proves |
|---|---|---|
| Static | default | `cargo fmt --check`, `cargo clippy -D warnings`, `cargo build` |
| Unit and parity | default | `cargo test --workspace`, including golden vectors from the TS code |
| Vector drift | `--vectors` | Regenerates vectors from the TS code and fails on `git diff` |
| Live | `--live` | Read-only mainnet info and WS smoke (`#[ignore]` tests run with `--ignored`). Order placement is testnet only, hard-coded. |
| UI | `--ui` | GPUI headless tests that render panels and assert state, plus a real launch with a window screenshot saved to `apps/desktop/target/verify/` |

Rules
- A module is done only when `verify.sh` passes at that commit. Live and UI tiers are run for modules that touch the network or the screen.
- Order-placing code refuses mainnet unless a runtime flag the tests never set is passed.
- No keys in the repo. Testnet keys come from `apps/terminal/.env.local` in the main checkout.

## Modules, in order

Each line: what it builds, then its pass predicate.

- [x] **M0 scaffold.** Workspace, three crates, toolchain pin, `verify.sh`, committed `Cargo.lock`. Pass: `verify.sh` exits 0 and the binary opens a window (screenshot).
- [x] **M1 theme.** `build.rs` token parser, dark and light themes mapped onto gpui-kit's theme. Pass: unit test reads every semantic token from both blocks. Screenshot shows the HypeTerminal dark palette.
- [x] **M2 market model.** `ht-core::market` parses perpDexs, allPerpMetas, spotMeta, outcomeMeta into `Market`. Asset ids and decimals match. Pass: parity vectors from `parseMarkets` over the mainnet fixture, every market equal.
- [x] **M3 number rules.** Order price and size formatting (5 sig figs, `maxDecimals - szDecimals`, outcome rules, rounding direction). Pass: parity vectors from `formatPriceForOrder` and `formatSizeForOrder` over a generated input grid.
- [x] **M4 info client.** `ht-hl::info` typed requests for the meta endpoints and `metaAndAssetCtxs`. Pass: decode tests on fixtures. Live: mainnet meta parses into M2 with zero issues.
- [x] **M5 WS client.** Subscribe, unsubscribe, reconnect with backoff and jitter, staleness watchdog, typed frames for allMids, l2Book, trades, candle. Pass: replay tests on recorded frames and a fake server that drops connections. Live: l2Book for BTC delivers updates within 5 s.
- [x] **M6 app state bridge.** tokio runtime thread, GPUI entities for markets and selected market, updates flow into views. Pass: GPUI test drives a fake feed and the entity updates.
- [x] **M7 shell and market selector.** Dock layout, header, virtual market table with search and category tabs. Pass: UI test filters to BTC. Live launch screenshot lists real markets.
- [x] **M8 order book and trades.** Live book with tick aggregation (`lib/trade/orderbook.ts` parity), trades tape. Pass: parity vectors for aggregation. Live screenshot updates between two captures.
- [ ] **M9 chart.** Candles with live updates, pan and zoom. Starts with a prototype of kit charts vs a custom canvas element. Pass: frame timing under load measured, screenshot.
- [ ] **M10 account, read-only.** Enter an address, see positions, balances, open orders, fills. Pass: parity vectors for balances over the account fixtures. Live read of a known address.
- [x] **M11 signing core.** L1 action hashing and agent signatures, user-signed EIP-712 actions. Pass: byte-for-byte parity with `@nktkas/hyperliquid` on fixed keys.
- [ ] **M12 agent key and approval.** Keychain storage, approval handed to the web app (open a URL that asks the main wallet to approve the desktop's agent address). Pass: testnet agent approved, key read back from Keychain.
- [ ] **M13 order entry (testnet).** Limit and market orders, cancel. Pass: a testnet order placed, seen in open orders, cancelled.
- [ ] **M14 packaging.** `.app` bundle with icon. Code signing and notarization wait on the operator's certificates.

## Out of scope

- Moving the web app onto Rust or wasm.
- Mainnet order placement from automation.
- Windows and Linux builds until M14 lands on macOS.
