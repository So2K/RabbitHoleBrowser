# Bundled fonts

- DejaVu Sans, Sans Mono and Serif: the default faces for web content (generic
  families and fallback). Licence: LICENSE-DejaVu.txt.
- `Inter-Regular.subset.ttf`, `Inter-Bold.subset.ttf` (SIL OFL 1.1, LICENSE-Inter.txt)
  and `SpaceGrotesk-Bold.subset.ttf` (SIL OFL 1.1, LICENSE-SpaceGrotesk.txt):
  the brand fonts for the browser interface and about: pages. They are registered
  under the private families "RabbitHole UI" (Inter) and "RabbitHole Display"
  (Space Grotesk), never as generic families and never as glyph fallback for web
  content, and `font-family: Inter` in a page does not resolve to them.

- `EBGaramond-Medium.subset.ttf` and `JetBrainsMono-Regular.subset.ttf` (SIL OFL 1.1,
  LICENSE-EBGaramond.txt, LICENSE-JetBrainsMono.txt): titles and small labels of
  the internal pages, under the private families "RabbitHole Serif" and
  "RabbitHole Mono". Instanced at weights 500 and 400, Latin and Cyrillic.

Subsets were made from the upstream 2020 releases with fontTools (pyftsubset):

    --unicodes=U+0020-007E,U+00A0-024F,U+02B0-02FF,U+0300-036F,U+0370-03FF,U+0400-04FF,
      U+1E00-1EFF,U+2000-206F,U+20A0-20CF,U+2190-21FF,U+2212,U+2215,U+2260,U+2264,U+2265,
      U+25A0-25FF,U+2605,U+2606,U+2713,U+2714,U+FEFF,U+FFFD
    --layout-features=kern,liga,calt,tnum,ccmp,locl,mark,mkmk --notdef-outline --no-glyph-names

Sizes (bytes): Inter-Regular 166616, Inter-Bold 167480, SpaceGrotesk-Bold 56536.
Characters outside the subsets (for example the search and clock symbols in the
toolbar) fall back to the DejaVu faces.
