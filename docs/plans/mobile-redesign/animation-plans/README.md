# Mobile motion plans

Audited at commit `a387ba62` plus the uncommitted mobile Home/Activity redesign. CSS only: `motion` is not a dependency and `pnpm install` is policy-blocked, so no new packages.

Never animate values that update at websocket rate (PnL, ROE, mark price, price-track pins, risk chip). Instant press backgrounds on list rows, tab switches and filter chips are deliberate (high frequency) and stay instant. Reduced motion is already handled globally in `apps/terminal/src/styles.css` (~line 456, forces 0.01ms durations), so plain CSS transitions and keyframes inherit it.

| Order | Plan | Depends on | Status |
|---|---|---|---|
| 1 | 001-motion-tokens.md | none | done (verified in served CSS) |
| 2 | 002-bottom-sheet-curve.md | 001 | done (measured on left nav drawer; bottom sheet not opened) |
| 3 | 003-sheet-view-swap.md | 001 | implemented, not exercised at runtime (connected account has no positions) |
| 4 | 004-venue-push.md | 001 | done (verified) |
| 5 | 005-tabs-indicator-ease.md | 001 | done (verified) |

## 001 motion tokens

Add to the first `@theme {` block of `packages/ui/src/globals.css` (line ~26). Do not touch the unlayered iOS zoom `@media (pointer: coarse)` rule further down the file.

```css
--ease-snappy: cubic-bezier(0.23, 1, 0.32, 1);
--ease-drawer: cubic-bezier(0.32, 0.72, 0, 1);
```

Tailwind v4 generates `ease-snappy` and `ease-drawer` utilities from these. Verify the utilities appear in the dev CSS.

## 002 bottom sheet curve

File `packages/ui/src/drawer.tsx` line ~66, the content base classes:

```ts
"transition-transform duration-200 ease-out motion-reduce:transition-none",
```

Change to `duration-300 ease-drawer` (keep `transition-transform` and `motion-reduce:transition-none`). Applies to every side, which is intended (the left nav drawer gets the same iOS-like curve). Do the same for the backdrop in `DrawerOverlay` (line ~52) if it has a `duration-*`/`ease-*`: opacity uses `duration-300 ease-drawer` too so scrim and sheet arrive together. Feel-check: open the position sheet in Chrome DevTools Animations panel at 10% speed. The sheet should leave fast and settle softly, with no linear tail. Drag-to-dismiss (base-ui swipe) must still track the finger 1:1; if base-ui sets a transition during swipe, do not override it.

## 003 sheet view swap

File `apps/terminal/src/components/trade/mobile/position-sheet.tsx` lines ~48-80 render either the detail view (`state.kind === "detail"`) or the close view (`state.kind === "close"`) inside one `DrawerContent`. Today the swap is instant. Wrap each view's root in an element with `key={state.kind}` and a one-shot enter animation:

Add to `apps/terminal/src/styles.css` next to the existing keyframes (~line 78-89):

```css
@keyframes sheet-view-in {
	from { opacity: 0; transform: translateY(4px); }
}
```

and in that file's first `@theme` block: `--animate-sheet-view-in: sheet-view-in 160ms var(--ease-snappy);`. Apply `animate-sheet-view-in` to the keyed wrapper. Do NOT play it on the sheet's first open (the drawer slide already carries that): only animate when the previous kind was a different open view. Simplest way: keep a `useRef` of the last open kind in PositionSheet and add the class only when it differs and was not "closed". No exit animation (the outgoing view just unmounts; 160ms enter masks it). Height change is allowed to snap. Feel-check: Detail → Close → back several times quickly; it must never feel delayed, inputs must be focusable immediately.

## 004 venue push

Home's venue drill-in (`mobile-account-view.tsx` switches between Home and `MobileVenueView` via local state). Add keyframe in `apps/terminal/src/styles.css`:

```css
@keyframes view-push-in {
	from { opacity: 0; transform: translateX(16px); }
}
```

Theme: `--animate-view-push-in: view-push-in 220ms var(--ease-snappy);`. Apply `animate-view-push-in` on `MobileVenueView`'s root. Back to Home: no animation (instant is fine; a reverse slide would need exit mounting). Never animate on initial page load. Feel-check at 390px: the page should arrive from the right as a cue, not travel.

## 005 tabs indicator ease

File `packages/ui/src/tabs.tsx` lines ~72 and ~80: `transition-[left,width] duration-200 ease-in-out`. Change `ease-in-out` to `ease-snappy` on both. Keep 200ms and `motion-reduce:transition-none`. (Animating left/width here is a pre-existing layout-property transition on a tiny element; leave it, rewriting to transform is out of scope.)
