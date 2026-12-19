# Desktop assets

These files are bundled in the native binary. Building the app does not require Node or Python.

- The four static Inter faces come from the web app’s `@fontsource-variable/inter` Latin normal file. Use fontTools to load `inter-latin-wght-normal.woff2`, instantiate `wght` at 400, 500, 600 and 700 with `updateFontNames=True`, clear the WOFF flavor and save each face as TTF. Static faces give GPUI a separate font for each weight. See [Inter’s license](Inter-LICENSE.txt).
- The regular SVG paths come from `@phosphor-icons/react`. Each file uses the original 256-unit view box with a single black fill so GPUI can apply the theme color. See [Phosphor’s license](Phosphor-LICENSE.txt).
- The app icon still comes from the terminal’s `public/icon.svg`. Market logos load on demand from the URL supplied by the shared market model.
