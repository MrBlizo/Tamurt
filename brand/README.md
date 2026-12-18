# Tamurt brand

- `tamurt-logo.svg` — the mark: an envelope whose top edge is a snowy mountain ridge, with desert dunes across the front. No background. Used for the app icon and inside the app (`ui/src/components/Logo.tsx`).

Colours:

| Name | Hex |
|---|---|
| Atlas green (mountains, app accent) | `#0F3D38`, lighter face `#17534A` |
| Dune orange | `#F4A043` → `#E06E1E`, shadow `#CC5A1C` → `#963512` |
| Sand / snow | `#F7EDDA` → `#EAD2AA` |

Tagline: *Your digital home.*

The files in `icons/` are rendered from `tamurt-logo.svg` (32, 128, 256 and 512 px PNGs, and `icon.ico` with 16–256 px). `tools/make-icon.mjs` draws an old placeholder icon and is not used.
