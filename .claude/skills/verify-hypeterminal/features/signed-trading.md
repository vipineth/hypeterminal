# Signed trading on testnet

Orders, closes, cancels and TP/SL are verified for real on Hyperliquid **testnet** with test USDC. The account is the principal in `apps/terminal/.env.local` (`HL_TESTNET_PRINCIPAL_ADDRESS`, about $280 test USDC). Its agent key (`HL_TESTNET_AGENT_KEY`) is approved on testnet only, so every signed action stays on testnet.

## Setup

1. In the Carry Calibration Chrome, open your own tab on the dev server: `ab tab new http://localhost:<port>/`, then `ab wait 6000`.
2. Connect the principal. The user's Rabby in that Chrome holds it, so `Connect Wallet` then `Rabby Wallet` connects with no prompt once the user has approved the site. If Rabby asks for approval, stop and ask the user to approve it.
3. Run `node .claude/skills/verify-hypeterminal/scripts/load-testnet-agent.mjs http://localhost:<port>`. It checks the agent is still approved, switches the app to testnet, stores the agent key and reloads. It prints `testnet + agent loaded`.
4. Assert that Home shows equity in the hundreds and the header shows `0x9fED...7c1c`. Orders now sign through the agent, with no wallet popup.

Keep the key out of context. Use the script, never `cat .env.local`, `evaluate_script` with the key, or a key pasted into a command.

## Fund budget

A **fund action** is anything that signs: an order, close, reduce, cancel, TP/SL, leverage change, transfer or withdrawal.

- Spend at most **8 fund actions per verification run**. Plan them before the first click, for example: open, reduce 50%, close, place a limit, cancel it, set TP/SL, remove it.
- Size every order at Hyperliquid's minimum notional (about $11), at 1x to 3x leverage, on BTC or ETH.
- Return the account to flat. Close what you opened and cancel what you placed, and check Activity shows 0 positions and 0 orders at the end.
- Log each fund action in the evidence run as `<n>. <action> <coin> <size> -> <result>`.
- Ask the user before any deposit, withdrawal, transfer, agent approval or mainnet action. If the app shows mainnet, stop.

## Parallel agents

Read-only agents (layout, theme, navigation) run in parallel, each in its own tab, with no fund budget.

Signed lanes run **one at a time**. Tabs on the same origin share localStorage, so the selected market syncs across tabs: another agent picking ETH flips your BTC ticket mid-order. A signing agent owns the account for its whole run:

- The coordinator gives each signing agent one coin (BTC, ETH…) and a fund budget, and starts the next only after the previous reports flat. The budgets together stay within 8 fund actions per run.
- Before every signed click, re-read the ticket's coin and mark price and compare the mark with the testnet `allMids` for that coin. Stop on a mismatch.
- Close all and Cancel all act on every coin, so they belong to the last signing agent only.
- Read-only agents keep to tabs and never select a market while a signing agent is running.
