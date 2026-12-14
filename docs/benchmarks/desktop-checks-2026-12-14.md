# Desktop regression samples for 0.2.69

These checks used Linux x86-64 on WSL2. Each section identifies the
integration snapshot under test. The browser's protected Windows path
has [separate measurements](windows-2026-12-14.md). The reference source
for all comparisons was 0.2.68 (`ac11562f`). Dates below use UTC.

## CSS pixel tests

From 08:46 to 08:53 on 14 December 2026, the two Linux CI runners
executed the same 19,627 paths from 28 directories of
[WPT 831baf28](https://github.com/web-platform-tests/wpt/tree/831baf28d226911e47b2454d69e0c9e7348dd4d1).
The `wpt_reftest` example ran with six workers, automatic mouse actions,
a 20-second timeout, the default 2,500,000 KiB worker limit, JIT enabled,
normal GC and only loopback networking.

| Source | Pass | Fail | Error | Crash |
| --- | ---: | ---: | ---: | ---: |
| [0.2.68](https://github.com/i234dev/RabbitHoleBrowser/actions/runs/49173374507) | 17,302 | 2,300 | 25 | 0 |
| [0.2.69 candidate 3257539f](https://github.com/i234dev/RabbitHoleBrowser/actions/runs/49239638844) | 17,303 | 2,299 | 25 | 0 |

Only `css/CSS2/fonts/font-family-invalid-characters-003.xht` changed
status, from fail to pass. Against the older checked-in baseline of
17,066 passes, 18 former passes were missing on **both** builds. The
reference gained 254 passes against that baseline and the candidate
gained 255. The earlier baseline stays in place to track those losses.

From 10:10 to 10:14 UTC on 14 December, a new Linux runner from
[2b8e125f](https://github.com/i234dev/RabbitHoleBrowser/actions/runs/49257748910)
repeated all 19,627 paths under the same default memory limit and conditions.
Every per-file result matched 3257539f, including the 25 errors. The
following lower-memory diagnostics cover the earlier pair only.

Memory limits changed the observed results. Separate runs at 540,000 KiB
reported 14 crashes on the reference and 15 on the candidate. At
1,048,576 KiB there were four and eight. Focused repeats showed failed
thread creation and allocation errors with the smallest allowance.
The table reports a single full run per build with the default limit.
No result was selected from multiple attempts at an individual test.

## JavaScript

The [test262 checkout](https://github.com/tc39/test262/tree/2e58f87d8350ad51224617a041c6e041d52f8444)
contained 53,678 files. The [reference runner](https://github.com/i234dev/RabbitHoleBrowser/actions/runs/49165336534)
ran on 13 December and the [3257539f runner](https://github.com/i234dev/RabbitHoleBrowser/actions/runs/49239638844)
on 14 December. Both were built with the Cargo CI profile. Each ran
with eight workers on CPUs 0–8 and normal GC in three modes, interpreter,
forced JIT at threshold zero and default settings.

Every run recorded 46,405 passes, five failures and 7,268 skips. The
file-by-file outcomes matched across revisions and modes. The comparison
against the older four-failure baseline returned a nonzero exit status.
Both builds failed the staging case for Unicode upper/lower mapping, in
addition to the Annex B function declaration case and three Date cases.

On 14 December both `jitdiff` runners tested 20,016 programs with
`--perf --fuzz 20000 --seed 1`. There were zero interpreter/JIT
differences. This includes 1,968 programs with matching uncaught exceptions.

## Selected WPT pages with wptserve

The [reference](https://github.com/i234dev/RabbitHoleBrowser/actions/runs/49165336534)
ran on 13 December. The [865dca49 snapshot](https://github.com/i234dev/RabbitHoleBrowser/actions/runs/49243309827)
ran on 14 December. These are results from the Linux job. The macOS
job of that snapshot failed a separate profile reopening test. The
Windows and Linux jobs succeeded.

Both runs used `rh-wpt` from the release profile, WPT `831baf28`,
wptserve on an isolated loopback network, a 540,000 KiB limit per worker
and 5-second timeouts (15 seconds for long tests). Counts are per mode
and identical in both builds. A page with no subtest results counts as
one unsuccessful case in the runner total. The module sample included
three such pages.

| Paths | JIT | Workers | Pages | Harness OK / timeout / error | Passing / counted |
| --- | --- | ---: | ---: | ---: | ---: |
| Sticky positioning and CSSOM View | On and off | 3 | 270 | 261 / 9 / 0 | 1,707 / 2,742 |
| Script element modules | On and off | 1 | 125 | 118 / 6 / 1 | 290 / 392 |
| CSP script-src and script-src-attr-elem | On | 1 | 107 | 90 / 17 / 0 | 178 / 275 |
| HTML media elements | On | 3 | 390 | 339 / 50 / 1 | 712 / 926 |

No pass was lost. On `preserves-pitch.html`, the timeout fell one
subtest later on the candidate. In a separate single-worker run with
a 30-second limit on 14 December, both builds finished the page in
about seven seconds. The same three cases passed and six failed in both.

The 2b8e125f Linux runner repeated all six groups on 14 December with
the same harness and subtest counts as 865dca49. There were no lost
passes compared to 0.2.68. The same two subtests on the pitch page
differed in the five-second run. The separate 30-second check took
7.386 seconds with the same nine subtest outcomes as the two earlier
single-worker runs.
