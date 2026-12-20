# RabbitHole brand assets

The project's own identity files (the Moebius symbol, a one-sided ribbon with a half twist drawn as a mesh). They carry no third-party licence. `RabbitHole_Moebius_Brand_Book.pdf` is the reference; `RabbitHole-tokens.json` holds the palette and system hints; `KIT-README.md` is the README that shipped with the kit, unchanged.

## Files

| File | Use |
| --- | --- |
| `RabbitHole-symbol.svg`, `-symbol-small.svg` | The symbol alone, full mesh and the reduced mesh |
| `RabbitHole-icon.svg`, `-icon-small.svg`, `-icon-tiny.svg` | Application icon (symbol on a rounded square) in its three size variants |
| `RabbitHole-icon-foreground.svg` | Symbol layer for the Android adaptive icon (background is plain Void) |
| `RabbitHole-favicon.svg` | Favicon (same drawing as the tiny icon) |
| `RabbitHole-lockup-dark.svg`, `-lockup-light.svg` | Symbol plus name for dark and light backgrounds |
| `RabbitHole-lockup-mono-ink.svg`, `-lockup-mono-white.svg` | One-colour lockups |
| `RabbitHole-wordmark.svg` | Name only (text converted to paths) |
| `RabbitHole-splash-desktop.svg`, `-splash-mobile.svg` | Splash layouts, 1920x1080 and 1080x1920 |

The PNG icon sizes live in `assets/icon/` and are packed into `.ico`, `.res` and `.icns` by `scripts/make-icons.py`.

## Rules

- Size variants: tiny for 16 and 24 px, small for 32 to 64 px, full mesh from 128 px up.
- Clear space around the symbol: 1/8 of the symbol width.
- Never stretch or distort, add shadows, or recolour without enough contrast.
- Palette: Void `#090F19` (background), Lumen `#70EDB0` (symbol, actions), Ice `#F0F7F9` (text), Slate `#9BAEBD` (secondary text), Fold `#A49BFA` (rare accent), Deep `#111D2A` (surfaces), grid `#243746` (lines), ink `#142733` (dark on light).
- Fonts: Space Grotesk for the name and brand titles, Inter for the interface. Both are licensed under the SIL Open Font License 1.1; the font files are not stored here (the application bundles its own subsets).
- The progress bar drawn in the splash SVGs is illustrative only. It is static and is not shipped; the real launch screens omit it.
