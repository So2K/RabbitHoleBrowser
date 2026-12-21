# CSS reftests on 0.2.78, 20 December 2026

One full run of the `wpt_reftest` example on the 0.2.78 engine code
(`123783b42`; the published 0.2.78 adds only documentation), over the same
19,627 paths from 28 directories of
[WPT 831baf28](https://github.com/web-platform-tests/wpt/tree/831baf28d226911e47b2454d69e0c9e7348dd4d1)
as the [css-070 record](wpt-css-2026-12-14-css-070.md). No result was
selected from repeated attempts.

## Conditions

- Dell laptop, Intel Core i7-12700H (18 logical CPUs), WSL2 Linux x86-64
  (kernel 6.18.58.1-microsoft-standard-WSL2), 21 GB RAM.
- Rust 1.99.1, Cargo profile `ci`, `--locked`, built with the `jit` feature:
  `cargo build --profile ci --locked -p rabbithole-engine --features jit --example wpt_reftest`.
- `RH_WPT_DIR=<wpt> wpt_reftest --jobs 6 --timeout 20 --update-baseline`
  inside a loopback-only network namespace (`unshare -rn`): six workers,
  automatic mouse actions (profile `auto`), 20-second timeout, the default
  2,500,000 KiB worker limit, JIT on, normal GC.
- 22:21 to 22:25 Europe/Madrid, with the machine reserved for the run.

## Result

**17,713 / 19,627 (90.2 %)**: 17,713 pass, 1,897 fail, 17 error. The
css-070 record had 17,467 pass, 2,135 fail and 25 error. Against it, 254
tests now pass and 8 no longer do (net +246).

| Directory | css-070 | 0.2.78 |
| --- | ---: | ---: |
| css/CSS2 | 5,999 | 6,034 |
| css/compositing | 36 | 45 |
| css/css-align | 44 | 47 |
| css/css-backgrounds | 643 | 657 |
| css/css-borders | 42 | 43 |
| css/css-cascade | 42 | 43 |
| css/css-conditional | 157 | 160 |
| css/css-contain | 368 | 375 |
| css/css-display | 180 | 196 |
| css/css-flexbox | 928 | 951 |
| css/css-fonts | 266 | 270 |
| css/css-grid | 1,559 | 1,569 |
| css/css-images | 463 | 464 |
| css/css-masking | 288 | 299 |
| css/css-overflow | 486 | 500 |
| css/css-position | 191 | 197 |
| css/css-sizing | 497 | 513 |
| css/css-text | 1,230 | 1,263 |
| css/css-text-decor | 286 | 289 |
| css/css-transforms | 759 | 760 |
| css/css-ui | 930 | 931 |
| css/css-values | 122 | 125 |
| css/css-writing-modes | 1,050 | 1,063 |
| css/filter-effects | 302 | 320 |

Other directories are unchanged.

The eight tests that no longer pass failed again in three separate reruns,
so they are real changes, kept open for 0.2.79:

- `css/CSS2/generated-content/content-counter-006.xht`, `-007`, `-008`
  and `css/CSS2/syntax/counters-010.xht`
- `css/css-text/text-spacing-trim/text-spacing-trim-feature-001.html`
- `css/css-text/white-space/control-chars-00B.html`
- `css/css-transforms/animation/translate-animation-on-svg.html`
- `css/css-masking/clip-path/clip-path-scaled-video.html` (harness error)

`crates/engine/tests/wpt-css-baseline.txt` now holds this run. Binary
SHA-256: `df89b6fc414dd5fc44f2c935a2eda7f036a058e76325e4d638a544429d685f23`.
