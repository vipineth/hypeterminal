# Implementing account.html in apps/terminal

Goal: the user wants the mobile Home and Activity screens in the real app to match the approved v2 design in `docs/plans/mobile-redesign/account.html` (Home connected, Home signed-out, venue drill-in, Activity positions, position detail sheet, close position sheet, Orders, History), built on `@hypeterminal/ui` primitives. Open the HTML in a browser or read it; `ds.css` explains each class; `BRIEF.md` sections "v2", "v2.1" and "v2.2" are the rules.

## Hard rules

- Read the repo rules first: `.claude/rules/*.md` (code-style, design-tokens, ui-library, hyperliquid, ssr). Tabs for indentation. Lingui `t` for every user-visible string. Phosphor icons with the `Icon` suffix. `interface Props`. No comments except a non-obvious why. No nested ternaries. No manual useMemo/useCallback for perf.
- Do not port `ds.css` classes. Map them to Tailwind tokens and `@hypeterminal/ui` primitives (Button, Badge, Tabs, Tag, SegmentedControls, Drawer side="bottom", NumberInput, ProgressIndicator, Avatar, ButtonIcon, Text). Token names are in `.claude/rules/design-tokens.md`. Use `rounded-xs` default radius.
- Do not inflate sizes on mobile. Type scale: labels `text-2xs`/`text-xs` muted, values `text-xs`/`text-sm` tabular-nums. One hero number per screen (`text-lg` semibold).
- v2.1 colour roles: Long/Short and buy/sell = `market-up`/`market-down`. Close, Reduce, TP/SL = neutral (Button `intent="neutral"`, filled for the primary exit, outline otherwise). Non-trade primary actions (Connect, Deposit) = brand. Cancel = error-coloured text or ghost icon, never a filled red button. Never stack two action bars.
- Close, Reduce, TP/SL and Cancel are presentation changes only. Call the existing plan builders and handlers (`buildOrderPlan`, `useSubmitPlan`, the cancel code in `mobile-orders-tab.tsx`, `PositionTpSlModal`, the limit-close logic). Never rewrite order construction, size rounding, reduce-only or slippage.
- Numbers: Hyperliquid strings stay strings; Big for math; calculations go in `src/domain/` or `src/lib/trade/`, not components.
- Data the design shows but no existing hook or SDK subscription provides: grep the existing views first. If it does not exist, omit it and list it in your report. Never mock data.
- Do not touch `packages/ui/src/globals.css` or `apps/terminal/src/styles.css` (they hold an uncommitted iOS zoom fix). No commits, no PRs, no worktrees. Stay inside the files your brief names; if you need another file changed, say so in the report.
- Verify: `cd apps/terminal && pnpm --config.verify-deps-before-run=false typecheck 2>&1 | grep 'error TS' | grep -v '\.test\.'` must list only the pre-existing baseline (`hl-react/src/testing/fake-socket-feed.ts`, `src/lib/lifi/config.ts`, `vitest.config.ts`). `pnpm install` is blocked by policy; don't try to fix it. Run `pnpm -s exec biome check <your files>` if biome is configured. Dev server runs at http://localhost:3519 (390px wide mobile viewport triggers the mobile terminal). A light visual check is enough; do not write tests.

## Shared kit (phase 1, then everyone reuses it)

Lives in `apps/terminal/src/components/trade/mobile/list/`:

- `list-group.tsx`: inset group on `bg-sunken` page: optional label row (title left, trailing slot right) + rounded `bg-surface` list with hairline dividers inset from the left.
- `list-row.tsx`: the `.row2` two-line row. Slots: `leading` (avatar), `title`, `titleMeta` (muted, e.g. leverage), `badge` (risk chip), `subtitle` (line 2, muted), `value` (trailing line 1), `valueSub` (trailing line 2), `onClick` (renders a button row with press feedback), `trailing` (e.g. a cancel ButtonIcon, rendered outside the button). 60px min height.
- `coin-avatar.tsx`: coin icon from `https://app.hyperliquid.xyz/coins/<SYM>.svg` with letter fallback; optional `side: "long" | "short"` dot bottom-right (up arrow on market-up, rotated on market-down).
- `risk-chip.tsx` + `src/domain/trade/position-risk.ts`: liq distance % from mark (Big on strings) and level `none | warn | hot` (warn under 15%, hot under 5%). Chip text "Liq N% away".
- `price-track.tsx`: the `.track` rail: liq at start, TP (or SL / far end) at end, entry and mark pins placed proportionally, gain/loss shading between entry and mark.
- `apps/terminal/src/components/ui/app-logo.tsx`: the brand mark (see BRIEF.md logo snippet), `bg-brand` square with `text-fg-inverse` glyph, sized by prop.

## Kit API (built, use as-is; if a gap blocks you, extend the kit file minimally and say so)

- `ListGroup({ label?, labelTrailing?, surface?: "page" | "sheet", className?, labelClassName?, children })`. `sheet` = bg-fill-weak variant for inside Drawers.
- `ListRow({ leading?, title, titleMeta?, badge?, subtitle?, value?, valueSub?, valueTone?: "up"|"down", valueSubTone?, onClick?, trailing?, "aria-label"?, className? })`.
- `CoinAvatar({ coin, iconUrl?, side?: "long" | "short", ring?: "surface" | "overlay" | "background", className? })` (icon via useMarkets).
- `RiskChip({ markPx, liquidationPx })` renders nothing when safe.
- `PriceTrack({ liq, entry, mark, tp?, sl? })`, each pin `{ price: string; label: ReactNode }`. Skip it when there's no liquidation price.
- `domain/trade/position-risk.ts`: `getPositionRisk(markPx, liqPx)`, `getPriceTrackLayout(...)`.
- `components/ui/app-logo.tsx`: `AppLogo({ size?, className? })`.
- Key/value rows: reuse `components/ui/info-row.tsx` inside a `ListGroup`.

## Activity shell contract

- `mobile-positions-view.tsx` (Activity shell) owns the active tab and one `filter: ActivityFilter` state (`src/domain/trade/activity-filter.ts`). It renders only the `Tabs` row (size xs). It does NOT render the filter row.
- Tabs, defined in the shell with `t` labels (not `MOBILE_POSITIONS_TABS`): `positions` (count), `orders` (count), `twap`, `history`, `funding`. `history` mounts `MobileHistoryTab`; `MobileOrdersHistoryTab` and `MobileBalancesTab` are no longer mounted by the shell. If the History owner wants order history too, toggle it inside `MobileHistoryTab` (the design's trailing "Fills" ghost button). A persisted `positionsActiveTab` outside these five (desktop shares the key) falls back to `positions`.
- Every Activity tab component (`MobileOrdersTab`, `MobileTwapTab`, `MobileHistoryTab`, `MobileFundingTab`, `MobilePositionsTab`) receives `{ filter: ActivityFilter; onFilterChange: (next: ActivityFilter) => void }`. The shell passes these now, so each tab's `Props` must accept them or typecheck fails in `mobile-positions-view.tsx`.
- A tab that is also mounted with a `coin` prop elsewhere (market page) types its props as a union: `{ coin: string } | { filter: ActivityFilter; onFilterChange: (next: ActivityFilter) => void }`. In coin mode it renders no summary line and no filter bar.
- Each tab renders, in order: its optional summary line (`px-4 pt-2.5 text-2xs text-fg-muted tabular-nums`), then `<ActivityFilterBar value={filter} onChange={onFilterChange} trailing={...} />`, then its list. The trailing action lives with the data: positions = none ("Close all" omitted: no close-all handler exists in the app), orders = "Cancel all" error-text link. Tabs without an action omit `trailing`. When the filter matches nothing, keep the bar visible and show an inline empty message so the user can switch back.
- `ActivityFilterBar` lives at `components/trade/mobile/list/activity-filter-bar.tsx`: `ActivityFilterBar({ value, onChange, trailing?, className? })`. Chips All · Perps · Spot · Builders (`Tag` xs inside `button aria-pressed`), trailing slot right-aligned. Filter rows with `matchesActivityFilter(useMarkets().getMarket(coin), filter)`.
