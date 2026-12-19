# Mobile redesign brief (shared by every screen file)

## Goal
Make phones a first-class place to find, open, manage and close Hyperliquid trades across **All · Perps · Spot · Builders (HIP-3 dexes)**. Built only from `@hypeterminal/ui` primitives and app tokens, so each screen can be implemented 1:1.

## Direction (from Mobbin research — see refs/)
Borrow **structure** from Phantom Perps, not its look:
- Scope hub: funds summary, category chips, list, sticky Long/Short (refs/phantom-perps-hub.webp)
- Chart-first market page with one sticky action bar (refs/phantom-asset.webp, refs/public-trade.webp)
- Ticket = amount first, then a short stack of tappable rows (Leverage, Order type, Auto close, Pay with), each opening a 2nd-level sheet (refs/phantom-amount.webp, refs/phantom-settings.webp, refs/phantom-autoclose.webp, refs/phantom-review.webp)
- All-scope search groups results by type (refs/phantom-search.webp)
- Position card metric grid (refs/binance-positions.webp), margin health meter (refs/cryptocom-health.webp)

Do NOT copy: Phantom's purple, pill-shaped giant buttons, 56px+ hero numbers, custom numpad (we use the native `inputmode=decimal` keyboard).

## Hard rules (user has rejected inflated prototypes before — obey exactly)
- Use ONLY classes from `ds.css` (it mirrors real primitives). Small inline `style` for layout (widths, heights, positions) is fine; never invent colors — only `var(--token)`.
- Type scale: 10/11/12/14/16 (`t-3xs t-2xs t-xs t-sm t-base`). Body/list = `t-xs`. Labels = `t-2xs muted`. Header price = `t-sm fw-6`. **Max text size anywhere is `t-lg` (20px)**, used only for the Home equity number and the ticket amount. No other hero numbers.
- Inputs use 16px (`.input`) to stop iOS zoom.
- Radius: `--r-8` (4px) for buttons/inputs/cards. Tags `--r-16`. Sheets top corners `--r-24`. No pill buttons.
- Spacing: 16px gutters (`.px`), list rows ≥ 56px, touch targets ≥ 32px.
- Long/Short buttons: `btn filled long` / `btn filled short`. Spot: Buy uses `long`, Sell uses `short`.
- Long/Short badges appear ONLY on position cards, never in headers.
- Toggles next to dropdown-like controls are `btn ghost`, not outline.
- Metric grids: rows separated by `.hr`, no tiled mosaic.
- Icons: inline SVG paths in Phosphor style (1.5px stroke, 16px), color `var(--icon)`. Keep a tiny set: caret-left, caret-right, caret-down, magnifying-glass, star, x, house, chart-line-up, clock-counter-clockwise, gear, info, arrows-down-up, copy, wallet.
- Realistic numbers, tabular-nums (`.num`). Use Hyperliquid-real markets: BTC, ETH, HYPE, SOL, PURR/USDC (spot), HYPE/USDC (spot), and builder dexes like `xyz:TSLA`, `xyz:NVDA`, `flx:GOLD`, `vntl:OPENAI` (collateral USDC or USDH/USDE per dex).

## Scope model (decided)
- **Route-scoped**: Markets tab + market page. Scope switcher = `seg full xs` at top of Markets: `All | Perps | Spot | Builders`. Each item navigates the route (`/`, `/perp`, `/spot`, `/builders-perp`). Builders adds a 2nd row of `tag sm` dex chips (`All dexes · xyz · flx · vntl · …`) → `/builders-perp/$dex`. Perps second row = categories from `PERP_CATEGORIES` in `apps/terminal/src/config/markets.ts` (`All · Trending · New · DeFi · L1 · L2 · Meme`). Spot second row = quote tokens (`USDC · USDH · USDT0`).
- **Account-wide**: Home + Activity. They show everything; a `tag xs` filter row (`All · Perps · Spot · Builders`) is local state, not a route.
- In All, each list row shows a scope dot + label (`dot perp`/`dot spot`/`dot builders` + "Perp"/"Spot"/"xyz") so mixed lists stay legible.
- Market identity everywhere includes scope: builder markets show the dex prefix (`xyz:TSLA`) and a `badge xs neutral` with the dex name + collateral token.

## Per-scope differences
| | Perps | Spot | Builders |
|---|---|---|---|
| List row | coin, name, `40x` badge, price, 24h %, vol | coin, PAIR, price, 24h %, vol | coin, `xyz:TSLA`, `10x` badge, price, 24h, vol |
| Market stats | Mark, Oracle, Funding/1h + countdown, OI, 24h Vol | Price, 24h Vol, Market cap | Mark, Oracle, Funding, OI, Vol + dex/collateral line |
| CTA | Long / Short | Buy / Sell | Long / Short |
| Ticket rows | Leverage (cross/iso), Order type, Auto close (TP/SL), Pay with USDC | Order type, Pay with (quote token) — no leverage, no TP/SL, no reduce-only | Leverage, Order type, Auto close, **Collateral (dex token)** + "Fund xyz dex" prompt if empty, builder fee in summary |

## Ticket capabilities that must stay reachable (from current code)
Order types Market/Limit (+ Stop Market, Stop Limit, TWAP, Scale on perp; TWAP, Scale on spot). Size in USD or coin, 25/50/75/100% chips. Leverage slider + Cross/Isolated. TP/SL (price or % PnL). Reduce-only, TIF (GTC/IOC/ALO) under "Advanced". Slippage setting. Summary: Liq. price, Order value, Margin req., Slippage, Est. fee, Builder fee.

## Gallery page template
Every screen file is a standalone HTML page in this folder:
```html
<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>Mobile · Markets</title><link rel="stylesheet" href="ds.css"></head>
<body class="gallery">
<header class="g-head"><div><h1>…</h1><p>…</p></div>
<nav class="g-nav"><a href="index.html">Overview</a><a href="markets.html">Markets</a><a href="market.html">Market page</a><a href="ticket.html">Ticket</a><a href="account.html">Home & Activity</a><button class="g-toggle" id="theme-toggle">Dark</button><button class="g-toggle" id="anno-toggle">Hide labels</button></nav></header>
<section class="g-section"><h2>…</h2><p>…</p><div class="g-row">
  <figure class="g-cap"><div class="phone">…</div><figcaption><b>State name.</b> What it shows, which primitive: <code>SegmentedControls size="xs" fullWidth</code>.</figcaption></figure>
</div></section>
<script src="gallery.js"></script></body></html>
```
Mark the current nav link with `class="on"`. Each phone starts with `.status-bar` (9:41 + icons) and ends with `.home-ind`. Use `.anno` pink labels (absolute positioned inside `.phone`, which is `position:relative`) sparingly to name the primitive on key elements, e.g. `<span class="anno" style="top:96px;right:12px">SegmentedControls xs</span>`.

Phones are 390×844 and `overflow:hidden`: content must be designed to fit, like a real first viewport. Don't let it clip mid-row awkwardly.

---

# v2 — Design review and new rules (supersedes v1 where they conflict)

## What's wrong with v1 (all four pages)
1. **Boxes everywhere.** There are bordered cards on a white page, often a card inside a card (Home has health card + venue card + positions card). It reads like an admin dashboard, not Phantom or Robinhood.
2. **No hierarchy.** A position card shows about 9 numbers at the same weight. PnL, the one number people check, doesn't stand out.
3. **Actions on every item.** Three buttons per position card means only about 2 positions fit per screen, and it's a wall of outlines. Orders do the same.
4. **Too much chrome before content.** Markets stacks title, scope switch, chips and column header (~130px) before the first row.
5. **Badge noise.** "Long 10x" pills, leverage pills and dex pills compete with the data.
6. **Placeholder brand.** A blue "H" square instead of a real mark.

## v2 rules
1. **Lists, not cards.** Home, Activity, detail sheets and venue drill-ins use `.phone.sunken` with `.group` inset lists (`bg-surface`, 8px radius, no border) and `.row2` rows with inset hairlines. Markets and the market page stay flat on `bg-background`. Never nest a group inside a group.
2. **One hero number per object.**
   - Positions show PnL.
   - Markets show price.
   - Home shows equity.
   - The position detail sheet shows PnL (`.stat-hero`, t-lg).
   Everything else is t-2xs muted.
3. **Two lines per row, max.**
   - Line 1: symbol + muted leverage (`.lev`).
   - Line 2: one muted summary, e.g. "0.120 BTC · Entry 93,040".
   - Trailing: value + sub-value.
   Everything else goes in a detail sheet.
4. **Tap a row to open its detail sheet.** Actions live in the sheet's `.actions` bar, not on rows. The one exception is Cancel on orders, as an `X` icon button (`btn-icon`).
5. **Side is shown on the avatar.** Use `.avatar` + `.side.long/.short` (corner dot with an arrow) instead of Long/Short badges in lists. A badge with side and leverage only appears in a detail sheet header.
6. **Risk is visual, and only when it matters.**
   - Rows show a `.risk` chip ("Liq 9% away") only when liquidation is within 15%. Use `.risk.hot` within 5%.
   - The detail sheet shows a `.track` price track: Liq · SL · Entry · Mark · TP, with gain or loss shaded between Entry and Mark.
7. **Chrome budget.** At most 2 control rows before content on any list screen.
8. **Brand.** Use the logo (below) in:
   - the app header of Home and Markets (mark + `wordmark` "HypeTerminal" on Home, mark only on Markets);
   - the not-connected welcome;
   - the "Enable trading" sheet;
   - the fill receipt;
   - every gallery page `<head>`: `<link rel="icon" href="brand/mark.svg">`.

## Logo (inline; themes itself via tokens)
```html
<svg class="logo" width="20" height="20" viewBox="0 0 24 24" fill="none" aria-label="HypeTerminal"><rect width="24" height="24" rx="6" fill="var(--brand)"/><path d="M6.5 8 10.5 12l-4 4" stroke="var(--fg-inverse)" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round"/><path d="M15.5 5.75v12.5" stroke="var(--fg-inverse)" stroke-width="1.5" stroke-linecap="round"/><rect x="13.25" y="8.5" width="4.5" height="7" rx="1" fill="var(--fg-inverse)"/></svg>
```
Concept: a terminal prompt `>` followed by a candlestick as the cursor, meaning a terminal for trading. Files: `brand/mark.svg`, `brand/mark-dark.svg`.

## New kit classes (in ds.css, bottom section)
`.logo .wordmark .group .group-label .row2(.main .l1 .l2 .trail .v .s .lev) .avatar .side.long/.short .risk(.hot) .track(.rail .gain .loss .pin.liq/.entry/.mark/.tp/.sl) .stat-hero .actions .chg .link`
Side arrow svg inside `.side`: up `<svg viewBox="0 0 8 8"><path d="M4 6.5V1.5M1.75 3.75 4 1.5l2.25 2.25" stroke="currentColor" stroke-width="1.5" fill="none" stroke-linecap="round" stroke-linejoin="round"/></svg>` (rotate 180deg for short).

## v2.1 Action colour roles (fixes "Close looks like Short")
Colour means one thing each. Never reuse market-up/down for anything except opening a direction and PnL.

| Role | Style | Used for |
|---|---|---|
| Open a direction | `btn filled long` / `btn filled short` | Long, Short, Buy, Sell, and the ticket CTA |
| Exit / manage a position | `btn filled neutral` (fill-strong, inverse text) for the primary exit; `btn outline` for secondary | Close, Reduce, TP/SL, Limit close |
| Non-trade primary | `btn filled brand` | Deposit, Connect wallet, Enable trading, Confirm in settings sheets |
| Destructive, non-trade | `btn ghost` / `.link` with error-coloured text | Cancel order, Cancel all, Revoke |
| PnL / price change | `.up` / `.down` text only | values, never buttons |

Never stack two action bars. If a screen already has the sticky Long/Short bar, position actions above it are a compact text toolbar (`btn ghost xs`), or they live in the position sheet.

## v2.1 Market page: position strip, not a Position tab
- Remove "Position" from the market tabs. The tabs become `SegmentedControls size="xs" fullWidth`: **Book · Trades · Info**. Three plain labels with no counts are easy to hit and read.
- When the user holds this market, a **position strip** sits between the price/stats block and the chart: a single `.row2`-style line on `bg-sunken`.
  - Left: avatar + side dot, "Long 0.120 BTC · 10x".
  - Right: PnL "+$141.36", ROE "+12.7%", and a caret.
  - Tapping it opens the position sheet (same sheet as on Activity).
  - Without a position, the strip isn't rendered.
- The position sheet's actions: `TP/SL` (outline), `Reduce` (outline), `Close position` (`btn filled neutral`). Close confirms in its own sheet, whose CTA is `btn filled neutral` "Close 0.120 BTC" with est. PnL in up/down text above it.

## v2.2 Ticket: show only what you act on (progressive disclosure)
Always visible: side, order type, leverage, price (limit only), amount, one-line cost, CTA. Everything else is collapsed and shows its current value so nothing is hidden silently.

Layout, top to bottom:
1. **Head**: coin · "BTC" · muted "Perp" · mark price · close (unchanged).
2. **One control row**: `seg xs` Long | Short (flex: 1), then two compact dropdown chips (`btn outline xs` with caret-down): **"Market ▾"** (opens order type sheet) and **"10x ▾"** (opens leverage sheet; shows "10x" for Cross, "10x Iso" for Isolated). Spot hides the leverage chip. Replaces the Leverage and Order type rows.
3. **Price input** (Limit / Stop only). Label goes inside the field as a muted prefix ("Price"), and **"Mid"** sits as a ghost suffix button. No label line above. No "USDC" suffix (the quote is obvious from the head).
4. **Amount input**: muted prefix "Amount", unit toggle as the suffix ("USDC ⇅"). No label line above.
5. **One helper line**: "≈ 0.01062 BTC" on the left, compact % chips (`25% 50% 75% Max`, t-2xs ghost, about 24px tall) on the right. Available moves into the Max chip's tooltip/caption: "Max 1,240.18" replaces "Max" when the field is empty.
6. **One disclosure row**: "TP/SL & options" with a caret-down, value "Off", or "TP 100,000 · SL 91,000", or "Reduce only". Expanding it inline reveals: Auto close (TP/SL inputs), Reduce only toggle, TIF, Pay with. Pay with only appears there unless it needs attention (builder dex unfunded shows inline as a `.risk` line regardless).
7. **One cost line** above the CTA, muted t-2xs: "Margin 100.00 · Liq 85,700 · Fee 0.15". Tap expands to the full summary (order value, slippage, builder fee).
8. **CTA**.

Result: about 4 fewer rows, and the sheet sits around 470px for a market order instead of about 640px.
