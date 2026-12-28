# HypeTerminal desktop

Native Hyperliquid trading terminal in Rust and GPUI Kit. [Build and test](#develop) · [Package for macOS](#package-for-macos)

Press ⌘K on Mac or Ctrl K on other platforms to search across markets. Use the arrow keys and Enter to select a result, or Escape to close. Click the current pair to see the full table, favorites and filters for the active section. The corner arrows expand and restore panels.

## Link the desktop app

1. Select the same network in the browser and desktop app.
2. On the website, open the account menu and choose **Link desktop app**. Approve the trading key in your wallet and choose **Copy link**.
3. In the desktop app, choose **Connect Wallet**, then **Web link**. Paste the link and connect.

Anyone with the link can trade on your account until the key expires. Keep it private. To view an account without trading, use the read-only address field under **Positions**.

## Develop

On macOS, install rustup and Xcode with the Metal toolchain. Run these commands from the repository root. The desktop folder selects the pinned Rust toolchain.

```sh
cd apps/desktop
cargo check --locked -p ht-desktop
HT_PROFILE=verify cargo run --locked -p ht-desktop
```

`HT_PROFILE=verify` uses temporary settings and keeps keys in memory. Leave `HT_DATA_DIR` unset for a fresh profile. Quit the app before running the checks below from `apps/desktop`.

| Task | Command | Expected result |
|---|---|---|
| Check one crate | `cargo test --locked -p ht-core` | Tests for the selected crate pass. Substitute `ht-hl` or `ht-desktop` as needed. |
| Check the workspace | `scripts/verify.sh` | Formatting, Clippy, tests and the driver build finish with `verify: PASS`. |
| Check the Mac UI without placing orders | `scripts/drive.sh shell layout connect` | Three scenarios pass. Inspect `target/verify` for the workspace, 960 and 1440 pixel layouts and wallet dialog. |
| Check parity with the web app | `scripts/verify.sh --vectors` | The TypeScript generators reproduce the tracked files in `fixtures/vectors`. |

The theme comes from `packages/ui/src/globals.css` and `apps/terminal/src/styles.css`. Cargo reads these files directly.

Only fixture regeneration needs the web dependencies. Run `pnpm install --frozen-lockfile` at the repository root first. The generators use the web code in the same checkout and rewrite fixtures. Review local changes before regenerating them.

### Disk use

Development and test builds keep line numbers for workspace code and omit dependency debug symbols. They compile incrementally, which costs disk in `target/debug`. Reuse compiled dependencies between edits. Build both Mac architectures only when packaging.

```sh
du -sh target
scripts/clean.sh --dry-run
scripts/clean.sh
```

When you need space, wait for builds to finish and review the dry run before cleaning. The script clears local debug and release files for the host and both Mac architectures. It preserves `target/bundle` and `target/verify`. Save builds outside `target` before a full `cargo clean` or automatic cache cleanup.

### Testnet orders

**These commands place and cancel orders on testnet.** `scripts/verify.sh --live` runs network tests. `scripts/verify.sh --ui` and `scripts/drive.sh` without arguments run every UI scenario. `scripts/verify.sh --all` also regenerates fixtures and tests the Mac bundle.

Use a dedicated testnet account for `--live`, `--ui` and `--all`. The suite reads `HL_TESTNET_PRINCIPAL_ADDRESS`, `HL_TESTNET_AGENT_ADDRESS` and `HL_TESTNET_AGENT_KEY` from `HT_TESTNET_ENV_FILE` or the main checkout’s `apps/terminal/.env.local`. Keep the account free of other orders and BTC positions during the run. The live tests read public mainnet data and send orders only on testnet.

## Package for macOS

From `apps/desktop`, install both Rust targets once. Choose the build command that matches the deliverable.

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
scripts/bundle.sh           # target/bundle/HypeTerminal.app
scripts/bundle.sh --dmg     # also target/bundle/HypeTerminal-<version>.dmg
scripts/verify.sh --bundle  # run workspace checks, package, verify and launch
```

The bundle targets macOS 12 or later on Apple silicon and Intel. The default ad hoc signature is for local testing. Gatekeeper may block it on another Mac.

### Sign and notarize for distribution

The two steps run only when their variables are set. Without them the script signs ad hoc and skips notarization.

1. Install a **Developer ID Application** certificate in the login keychain (Xcode > Settings > Accounts > Manage Certificates, or download it from developer.apple.com). Find its name:

   ```sh
   security find-identity -v -p codesigning
   ```

2. Store notary credentials once, using an app-specific password from appleid.apple.com:

   ```sh
   xcrun notarytool store-credentials hypeterminal-notary \
     --apple-id you@example.com --team-id TEAMID --password app-specific-password
   ```

3. Build, sign, notarize and staple:

   ```sh
   HT_SIGN_IDENTITY="Developer ID Application: Name (TEAMID)" \
   HT_NOTARY_PROFILE=hypeterminal-notary \
   scripts/bundle.sh --dmg
   ```

   The app is signed with hardened runtime and a secure timestamp, zipped, notarized and stapled. The dmg is then built from the stapled app, signed, notarized and stapled too.

4. Check the result:

   ```sh
   spctl --assess --type execute -vv target/bundle/HypeTerminal.app
   spctl --assess --type open --context context:primary-signature -vv target/bundle/HypeTerminal-*.dmg
   ```

`HT_NOTARY_PROFILE` without `HT_SIGN_IDENTITY` is an error, because Apple does not notarize ad-hoc signatures.
