# HypeTerminal

An open-source trading terminal for [Hyperliquid](https://hyperliquid.xyz): perps, spot and builder-deployed perp DEXes, with real-time market data and agent-wallet signing.

**Live:** [app.hypeterminal.com](https://app.hypeterminal.com) · **About:** [hypeterminal.com](https://hypeterminal.com)

## Layout

```
apps/terminal      trading app (TanStack Start + Vite + SSR, React 19)
apps/desktop       native Mac trading app (Rust + GPUI Kit)
apps/website       marketing site (Astro)
packages/hl-react  @hypeterminal/hl-react: React bindings for Hyperliquid (transports, useInfo / useSub / useExchange, agent wallets)
packages/ui        @hypeterminal/ui: design system (Base UI + Tailwind v4 + CVA)
```

`hl-react` and `ui` ship source (`"main": "./src/index.ts"`), so there is no package build step.

## Quick start

For the Mac app, follow the [desktop build and test guide](apps/desktop/README.md#develop).

### Web apps

Node 22.19+ and pnpm.

```bash
pnpm install
cp apps/terminal/.env.example apps/terminal/.env
pnpm dev        # http://localhost:3000
```

| Command | What it does |
|---|---|
| `pnpm dev` | Trading app dev server |
| `pnpm build` | Lingui compile + Vite production build |
| `pnpm serve` | Preview the built app |
| `pnpm build:website` | Build the marketing site |
| `pnpm typecheck` | `tsc` across packages |
| `pnpm lint` / `format` / `check` / `fix` | Biome |
| `pnpm i18n:extract` / `i18n:compile` | Lingui catalogs |

### TradingView charts

TradingView's Charting Library is licensed, so it isn't in this repo. The default chart works without it, but the TradingView chart stays blank and `pnpm typecheck` can't find its types.

`pnpm charts` downloads the library from a private repo into `apps/terminal/public/charting_library`. Maintainers need a GitHub token that can read that repo:

```bash
CHARTING_LIBRARY_TOKEN=$(gh auth token --user vipineth) pnpm charts
```

If you have your own licence, copy your library files into that folder instead.

To update the library, push the new version to the private repo, change `COMMIT` in `scripts/fetch-charting-library.mjs`, delete the folder and run `pnpm charts` again.

## Deploying

The root `vercel.json` runs `pnpm charts` before the build, so the Vercel project needs `CHARTING_LIBRARY_TOKEN`. Use a fine-grained token with read-only Contents access to the private repo. The build fails if the token is missing or can't read it. If you deploy a fork without the library, remove `pnpm charts &&` from `buildCommand`.

Outcome market (HIP-4) features are off by default. Setting `VITE_OUTCOMES=true` turns on the outcomes gate and the outcome features built on it. The gate opens on testnet, and on mainnet only when Hyperliquid's `legalCheck`, called from the user's browser, reports no restriction. The check is the frontend's diligence, not a guarantee, because Hyperliquid's L1 accepts outcome orders that the check would hide. If you deploy with the flag on, you are responsible for whether outcome markets are legal where your users are.

## License

[MIT](LICENSE)
