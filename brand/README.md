# Postwell brand

- `postwell-logo.svg` — the mark: a "P" whose bowl is an envelope, flap cut out, no background. Used for the app icon and inside the app (`ui/src/components/Logo.tsx`).
- `postwell-logo-tile.svg` — the same idea on a rounded blue-to-teal tile, for places that need a filled square (store listings, social previews).

Colours: blue `#2B5BF0` → teal `#0B9E9A` (gradient, top-left to bottom-right).

The files in `icons/` are rendered from `postwell-logo.svg` (32, 128, 256 and 512 px PNGs, and `icon.ico` with 16–256 px). `tools/make-icon.mjs` draws the old placeholder icon and is no longer used.
