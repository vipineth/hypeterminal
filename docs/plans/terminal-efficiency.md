# Terminal performance and reliability

Keep market changes responsive and prices current across desktop and mobile. Preserve order calculations, signing, and public SDK behavior.

## Run the checks in order

The main orchestrator owns the working tree, the baseline, and the final checks. Assign one specialist at a time. Reproduce each issue before editing, review the diff, then repeat the same scenario. Record a clean inspection when a change would add complexity without a demonstrated benefit.

Start from the first optimization pass on `2c4d84e0`, including its local edits. Use the preceding check as the baseline for each subsequent change. Steps 1–4 establish the data path for steps 5–7. Steps 8–10 can run independently of that path. Steps 11–14 check the combined result.

| Step | Owner and scope | Evidence to collect |
| --- | --- | --- |
| 1 | React specialist · market providers and consumers | Trace a price update through the terminal. Check which consumers need it. |
| 2 | Subscription specialist · SDK store | Replay shared subscriptions and release. Check for duplicate starts and stale updates. |
| 3 | SDK specialist · query cache and hooks | Check key identity, concurrent reads, and invalidation. |
| 4 | Orchestrator · terminal stores | Compare storage writes for unrelated actions and real changes. |
| 5 | Chart specialist · chart datafeed | Switch symbols or intervals mid-request. Check the final bars and cleanup. |
| 6 | Orchestrator · order book | Toggle trades and switch markets. Verify the active stream and book. |
| 7 | Orchestrator · trade forms | Exercise empty, invalid, and boundary inputs with fixtures. Keep signing out of the run. |
| 8 | UI specialist · shared controls | Check keyboard paths, accessible names, and disabled states. |
| 9 | Orchestrator · mobile terminal | Check phone and tablet layouts, touch targets, and overflow. |
| 10 | Orchestrator · production bundles | Compare built assets and initial requests. Check deferred code on first use. |
| 11 | Orchestrator · lifecycle | Repeat subscribe, switch, and release. Check retained listeners and timers. |
| 12 | Orchestrator · changed modules | Check imports, duplication, types, and lint. |
| 13 | Orchestrator · failure handling | Replay interruption and recovery. Check for stale data or duplicate callbacks. |
| 14 | Independent reviewer and orchestrator | Rerun the full suites, both builds, and browser checks. Review claims against recorded evidence. |

## Verification

Run `pnpm check`, `pnpm typecheck`, `pnpm -r test`, `pnpm build`, and `pnpm build:website`. Start the built terminal and run `bash .claude/skills/verify-hypeterminal/scripts/market-search.sh <port>`. Record any failure or skipped check. Treat a new extra request, stale price, or lost keystroke as a regression.

## Results from 12 December 2026

The orchestrator ran all 14 steps. Local browser traces, screenshots, and the decision log are in `.verify/runs/deep-pass/`. The tests and replay scripts live in the repository.

| Steps | What changed | How to check |
| --- | --- | --- |
| 1 | Four layout components no longer need a live price to display market metadata. | Compare the BTC update and ETH selection in `render-notes.txt`. The trace measures component calls. |
| 2, 11, 13 | Each shared subscription owns its update timer. Closing the socket or failing the subscription invalidates queued prices. Retrying keeps retained prices stale until a new frame arrives. | Run `.claude/skills/verify-hl-subscriptions/scripts/check.sh`. The 24 bounded checks and nine runtime replays passed. One replay released two consumers in each of 100 cycles without retaining extra timers or SDK listeners. |
| 3 | Only successful opt-in reads persist. Mainnet and testnet have separate saved data. | Delay `spotMeta` and reload. The browser repeated one request instead of three. See `restore-slow-after.log` and `network.log`. |
| 4 | Form edits and repeated selections skip preference storage. | Typing 12345 produced zero writes, down from five. Selecting BTC, BTC, ETH, ETH, BTC produced two writes, down from five. See `order-final.log` and `probe-final.log`. |
| 5 | Released subscriptions ignore late candles. A delayed history response preserves a newer live candle. | Run the chart store and datafeed suites. The eight tests cover interval switches and delayed history for the same or an older minute. |
| 6 | The active tab survives market changes. Stale book rows disappear until fresh data arrives. | Compare `streams-after.log` and `drop-final.log`. After a socket drop the panel showed a waiting message and kept only its three controls. |
| 7 | Invalid capacity still falls back to zero. Transient size clears on reload and the selected side remains. | Run the size and size-input suites. See `order-final.log` for the read-only wallet replay. |
| 8, 9 | Inset focus outlines stay visible. The order size and leverage sliders have names. The phone header drops the inactive bell. | Tab through settings, then select ETH and open Trades by touch. The 320, 390, and 690 pixel layouts had no page overflow. See `phone-final.log`. |
| 10 | The production build kept 167 JavaScript assets. Both cold visits requested 70 same-origin scripts at the first book display. | Compare `baseline.log` and `probe-final.log`. Settings, deposit, and swap stayed deferred. These counts do not establish a load-time improvement. |
| 12, 14 | The full suites passed with 936 terminal tests and 117 SDK tests. Type checks, lint, both builds, and production search passed. | Reuse the commands above. See `final-*.log` and `production-search.log`. |

## Limits of the first pass

The subscription model covers one key and bounded failures. Its previous sync commit remains in the checker until the local changes are committed. The real runtime tests cover timer ordering. The browser runs used a mock wallet without signing. Long-session heap growth and funded actions remain unverified.

## Follow-up sequence

Review one section at a time. Use the previous working tree as the baseline. Keep the logs in `.verify/runs/finish/`.

1. Exercise invalid orders, input precision, and execution failures with the fake exchange.
2. Drive the subscription runtime through a prolonged outage and reconnect.
3. Measure browser memory across repeated market and tab changes.
4. Replay a burst of book updates and check which React components render.
5. Check chart history, interval changes, and late candles.
6. Check SDK request sharing and whether changing keys can mix market data.
7. Inspect shared controls and keyboard access across the UI library.
8. Verify touch layouts and navigation on phones and tablets.
9. Compare cold startup requests and JavaScript size before and after the changes.
10. Review the combined diff for redundant code, then run the complete verification suite.

## Follow-up results

The orchestrator completed all ten steps, with one specialist active at a time. The baseline includes the earlier local changes. The files below are local evidence in `.verify/runs/finish/`. The decision trail is in `decisions.tsv`.

| Step | Result | Evidence |
| --- | --- | --- |
| 1 | Empty plans return `notSent` without calling the exchange. The spot buy limit rounds down before conversion to a JavaScript number. With a lot size of 0.001, a balance just short of buying 10.004 units now permits 10.003. | `submit-before.log`, `orders-red.log`, `order-verified.log` with 230 passing tests |
| 2 | Two simulated two-minute outages each included 21 rejected reconnects. Retained data stayed stale until the next push. Each recovery left one listener and release left zero. | `outage.log`, `subscriptions.log` with 24 model checks and 10 runtime replays |
| 3 | Over 120 market and tab cycles in 290 seconds on the baseline build, Chrome reported 525 listeners at cycles 3 and 120. Heap after collection went from 16.97 to 20.33 MiB. A separate comparison of cycles 3 and 24 found the largest increase in compiled code. This leaves longer sessions open for measurement. | `extended.log`, `heap-diff.log` |
| 4 | The order book now renders the throttled snapshot directly. Replaying 500 local updates in 50 batches produced 312 component calls before the change and 126 and 104 in two later runs. The last size was 12.49900 each time. Counts vary with scheduling in development. | `burst.log`, `burst-after.log`, `burst-final.log`, `disconnect.log` |
| 5 | The default chart now keeps live candles while history loads. A late response for a previous interval left the current bars intact. The production interval replay ended with one BTC hourly stream. | `chart-red.log`, `chart-post-mobile.log`, `interval-after.log` |
| 6 | Switching one shared reader to ETH kept BTC trades out of ETH. The remaining reader retried BTC and started with fresh trade history. A disabled query skipped its request and two enabled readers shared one read. | `sdk-red.log`, `queries-red.log`, `sdk-fixture-final.log`. Rerun the SDK hook check in `.claude/skills/verify-hypeterminal/SKILL.md`. |
| 7 | Select, Autocomplete, Combobox and Textarea now expose invalid states and errors. Textarea exposes its label. Keyboard navigation skipped disabled choices. | `ui-before.log`, `ui-verified.log`, `control.log` |
| 8 | Touch navigation passed at widths of 320, 360, 390, 690 and 767 pixels without page overflow. The phone chart leaves room above its candles for the legend. | `mobile.log`, `mobile-after.log`, `390-overlap.png`, `390trades.png` |
| 9 | The wallet dialog loads on first open. Across three cold visits per build, 70 same-origin scripts totaled 2,665,969 decoded bytes before and 2,649,652 after. The browser loaded one wallet chunk for two opens on each of desktop and mobile. Automatic Web3 splitting added nine requests and was reverted. | `cold-before.log`, `cold-after.log`, `cold-split.log`, `wallet-proof-after.log` |
| 10 | Biome, TypeScript, 939 terminal tests, 117 SDK tests, both builds and production market search passed. Review prompted a check of the first trade after retry. | `final-*.log`, `production-search.log`, `sdk-fixture-final.log` |

The cold-load probe counted decoded JavaScript 1.5 seconds after the first bid appeared. It does not measure wire bytes or time saved. The model covers one subscription key and still reports its prior sync commit. The browser fixture exercises two keys. No live order, signature, transfer or deployment was part of these checks.

## Deeper reliability and performance checks

Use the 102 local changes at the end of the follow-up as the baseline. Keep the evidence in `.verify/runs/deeper/`. Run one specialist at a time and verify each finding before moving on.

1. Check exchange acknowledgements, holds and duplicate submissions with a fake exchange. Verify both units of cumulative order book depth.
2. Profile retained memory, timers and listeners under sustained updates. Record real and simulated durations separately.
3. Stress simultaneous market streams, reconnect, visibility changes and release.
4. Measure scripting, layout and frame delivery on a production build.
5. Review shared controls systematically and retest keyboard and accessibility behavior.
6. Exercise mobile flows with constrained bandwidth, latency and CPU.
7. Review repeated logic, simplify where the behavior matches and verify the whole workspace.

### Results of the deeper checks

| Step | Change and verification | Evidence under `.verify/runs/deeper/` |
| --- | --- | --- |
| 1 | An empty or unreadable order acknowledgement, a zero-size fill and an invalid TWAP start now report an unknown outcome. The fake exchange saw just one submission when a second scale order overlapped an unconfirmed leg. Quote depth now sums each level at its own price. Two sides that displayed 270 and 360 now show 280 and 350, with their depth bars scaled to 80% and 100%. | `trading-red.log`, `zero-red.log`, `trade-focused.log`, `quote-before.log`, `quote-after.log` |
| 2 | Moving key parsing out of render removed 20,000 retained keys after 20,000 disabled server renders. Releasing all readers removed 100 errors left by the 800-stream limit. A fake clock covered two hours, 720,000 updates and 7,200 mount cycles. Entries, keys, listeners and timers all returned to zero. | `memory-soak.cjs`, `memory-before.log`, `memory-verified.log` |
| 3 | Repeated unsubscribe and hook cleanup now release a shared feed once per reader. A feed started while hidden publishes its first price on resume. Each market keeps its own freshness after reconnect. A 32-market replay with two readers per market completed 300 rounds and released all 9,600 subscriptions. The single-key model and runtime replays matched all 34 expectations. | `release-before.log`, `release-checked.log`, `multi-red.log`, `multi-verified.log`, `subscriptions.log` |
| 4 | Recent Trades preserves object identity for unchanged rows and reuses timestamp and number formatters. Both panels update existing rows when the number format changes. In a production Chrome replay with 100 rows, median scripting time per 50 updates went from 202 ms to 30 ms. Reversing the build order gave 178 ms to 33 ms. | `trade-pulse.cjs`, `cpu-summary.log`, `cpu-reverse-summary.log`, `locale-after.log` |
| 5 | The inventory covers all 37 shared TSX modules. It distinguishes keyboard and interaction checks from DOM and accessibility inspection. Changes cover form submission, disabled actions, empty multi-selects, checkbox descriptions, progress labels and wallet dialog titles. | `ui-coverage.tsv`, `ui-verified.log`, `ui-fields.log`, `page-controls-after.log` |
| 6 | Chrome touch emulation at 360 × 740 used 180 ms latency, 200,000 bytes/s download, 80,000 bytes/s upload and 4× CPU throttling. BTC, ETH search, trades, wallet opening and return all worked. The inside axis now reserves space for the price scale. Canvas text checks found no collisions at 320, 360, 390, 767 or 1280 pixels. | `phone.log`, `axis-before.log`, `axis-slow.log`, `axis-slow-ETH-360.png` |
| 7 | Autocomplete and Combobox now share their selection logic. Both public controls retain their existing icons, placeholders and refs. The files went from 511 to 284 lines combined. The control and field traces matched byte for byte across the refactor. | `shared-before-lines.log`, `shared-after-lines.log`, `shared-verify.log`, `ui-final-verify.log` |

The production memory replay used the starting build. It delivered 156,000 local book updates in 515 seconds. After warmup, samples showed 347 listeners, 790 nodes and 15.22–16.11 MiB of JavaScript heap after garbage collection. See `browser-soak.log`. The two-hour SDK simulation accelerated timers. Multi-hour wall-clock browser behavior and physical phone performance remain unverified.

The CPU comparison discarded one warmup batch and measured five batches per build in each order. It used Chrome DevTools scripting duration and checked that the newest trade appeared after each update. Network latency, chart painting and overall session speed require separate measurements. All exchange execution tests used local fixtures. No user funds or wallet were used.

The integrated workspace passed Biome, type checks, 949 terminal tests, 121 SDK tests and both production builds. The subscription checker still compares the working tree with its previous sync commit. Its 34 checks passed against the updated model and runtime. See `final-*.log`, `subscriptions.log` and `decisions.tsv`.

The independent review caught an unreadable order reply described as a failed lookup. The message now says “not confirmed” until an explicit lookup reports a missing order. Both cases have regression tests. A separate deadline test crossed a second boundary during verification. It now uses a fixed clock and checks a deadline across a minute boundary. See `message-green.log`, `deadline-red.log` and `final-tests.log`.

The production browser checks passed for market search, quote depth, locale switching and the throttled mobile workflow. See `production-last.log`, `final-quote.log`, `final-locale.log` and `final-phone-final.log`.
