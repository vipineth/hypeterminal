# Desktop wallet: view first, approve when you trade

**Goal:** paste an address to see an account. The first trade opens the browser once for approval. The main wallet's key never enters the Mac app.

## 1. Add wallet and view-only mode (Mac app)
- `store.rs`: save a list of wallets (address, network, optional name) and the active one. Load the old `account` field into it, so current users stay connected.
- `account/mod.rs`: keep "which wallet is viewed" separate from "can it trade". An expired or revoked key falls back to view-only instead of dropping the wallet.
- `account/connect.rs`: **Add wallet** asks only for an address and offers a copied one when the dialog opens. Include switch, rename, **Turn off trading** and **Remove wallet**. Move API wallet under **Advanced**.
- `user/mod.rs`, `positions/`: view the active wallet and remove the address field under Positions.
- `trade/ticket.rs`: the button says **Add wallet** with no account and **Enable trading** when viewing.
- Done when: a saved address survives a relaunch, shows positions and orders, and cannot send a write.

## 2. Approve in the browser (Mac app and website)
- App: create the trading key, store it in the keystore as pending, then open `/link-desktop` with only its public address and network. Never put the key in a URL, log or clipboard.
- App: poll `userRole` for the key's address to find the account, then confirm with the existing `agent_grant` check. Show **Open again** and **Cancel**, and stop after 10 minutes.
- App: if a different account approved, ask before switching. Keep the order filled in, and never send it automatically.
- Website: new `routes/link-desktop.tsx` shows account, network, expiry and a short code that must match the app, with a warning about links from other people. It reuses the `HT Desktop` name and 30-day expiry.
- Website: offer builder fee approval as an optional second signature. Give clear errors for an unfunded account and for the key limit.
- Website: **Link desktop app** now tells people to start from the Mac app. **Link phone** stays the same. The app still accepts old pasted links for one release.
- Done when: a fresh profile goes from address to trading-ready on testnet with no secret copied.

## 3. Deposit, withdraw and return to the app
- Website: a URL that opens the deposit or withdraw screen. The app's buttons use it, and the wallet signs every time.
- App: register a `hypeterminal` URL scheme in `scripts/bundle.sh`, used only to bring the app forward. It carries no data that the app trusts.

**Later:** expiry reminder with Renew, Touch ID lock, two Macs at once, WalletConnect inside the app.

## Checks
- New tests: settings migration, view-only blocks writes, expired key falls back, wrong account, cancel and timeout, no key in the URL.
- `apps/desktop`: `scripts/verify.sh`, then `scripts/drive.sh shell layout connect` (update `connect.drive`).
- `apps/terminal`: typecheck, tests and build. Seven `hl-live/restart` tests already fail on `main`.
- Mainnet stays read-only. Ask the user before any testnet approval or order.

