# HypeTerminal desktop

Native Hyperliquid trading terminal in Rust and GPUI Kit. See the [desktop plan](../../docs/plans/desktop-gpui.md).

Press ⌘K on Mac or Ctrl K on other platforms to search across markets. Use the arrow keys and Enter to select a result, or Escape to close. Click the current pair to see the full table, favorites and filters for the active section. The corner arrows expand and restore panels.

## Link the desktop app

1. Select the same network in the browser and desktop app.
2. On the website, open the account menu and choose **Link desktop app**. Approve the trading key in your wallet and choose **Copy link**.
3. In the desktop app, choose **Connect Wallet**, then **Web link**. Paste the link and connect.

Anyone with the link can trade on your account until the key expires. Keep it private. To view an account without trading, use the read-only address field under **Positions**.

## Develop

```sh
cargo run -p ht-desktop          # debug build of the app
scripts/verify.sh                # the gate: fmt, clippy, tests, build
scripts/drive.sh shell layout    # disconnected smoke check, including native window resizing
scripts/verify.sh --ui           # also drive the real app through every scenario
scripts/verify.sh --bundle       # also build, check and launch the macOS bundle
scripts/verify.sh --all          # includes live testnet orders, the UI suite and the macOS bundle
```

The full UI suite includes order placement on testnet. To review the interface without sending orders, name individual scenarios as above. `layout` checks the picker, Spot navigation, chart zoom, compact limit ticket and panel dimensions at 960 and 1440 pixels. It saves screenshots in `target/verify`.

Use a dedicated testnet account for `--live`, `--ui` and `--all`. The suite reads `HL_TESTNET_PRINCIPAL_ADDRESS`, `HL_TESTNET_AGENT_ADDRESS` and `HL_TESTNET_AGENT_KEY` from `HT_TESTNET_ENV_FILE` or the main checkout’s `apps/terminal/.env.local`. Keep the account free of other orders and BTC positions during the run. The live tests read public mainnet data and send orders only on testnet.

## Package for macOS

```sh
scripts/bundle.sh          # target/bundle/HypeTerminal.app
scripts/bundle.sh --dmg    # also target/bundle/HypeTerminal-<version>.dmg
```

The script builds a release binary for `aarch64-apple-darwin` and `x86_64-apple-darwin` and joins them with `lipo`. It renders the icon from `apps/terminal/public/icon.svg` on the PWA `background_color`, writes `Info.plist`, and signs the bundle. With no identity it signs ad hoc, and the app then runs only on the Mac that built it.

The bundle id, display name, category, minimum macOS and icon source live in `[package.metadata.bundle]` in `crates/ht-desktop/Cargo.toml`. The version is the workspace version. The minimum macOS is 12.0 because GPUI compiles its Metal shaders with `-mmacosx-version-min=12.0`. The script exports `MACOSX_DEPLOYMENT_TARGET` from that field, so the binary and the plist agree.

One-time setup for the Intel slice:

```sh
rustup target add x86_64-apple-darwin
```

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
