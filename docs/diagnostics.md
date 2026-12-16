# Diagnostics and measurement switches

These switches are for developers and for measurement. Every one is off
unless its environment variable is set when the process starts; none can be
turned on by an Android system property, an intent or a setting in a normal
install (the performance overlay is the one user-facing exception and is a
Settings switch, see below). A switch that is off costs one cached
environment read at start-up, or one read of a `OnceLock`/thread-local
value, and no allocation on a hot path.

None of them logs URLs, hosts, page text or form data, except
`RH_NET_RECORD`, which stores responses by design.

| Variable | What it does | Cost |
|---|---|---|
| `RH_MEM_LOG` | Memory lines on stderr (desktop): process numbers, heap census when a memory report is requested, the overlay sampler's read-time line every 10 s while the overlay is on. On Android the census is off unless an older property (see the end) is set. | A check per line; the census walks the script heap when requested. |
| `RH_MEDIA_STATS` | Per-second media statistics (poll loop, frames) on stderr. Renderers started by the browser get the browser's value. | Counters are touched only when on. |
| `RH_NET_RECORD=<dir>` | Stores every network exchange in `<dir>`: status, reason, response headers and the decoded response body, one file per method and URL. `Set-Cookie` headers are dropped; request headers and request bodies are not stored. The directory and files are private to the user on Unix. | One `OnceLock` read per exchange when off; the response is copied once when on. |
| `RH_NET_REPLAY=<dir>` | Serves only from such a directory and never opens a connection; a miss is a network error. | One `OnceLock` read per exchange when off. |
| `RH_ALLOC_SAMPLE=<bytes>` | Samples live allocations by call site about every `<bytes>`; dumped with the agent `debug memory` tool (`RH_ALLOC_SAMPLE_OUT` names the file). Needs a build with the `alloc-sample` feature of `rabbithole-js` and frame pointers; without the feature the hooks compile away. | None without the feature. |
| `RH_FLUSH_STRESS` | Tests only: after every collection, flush the code of every idle closure. | A thread-local read per collection. |
| `RH_NO_FLUSH`, `RH_KEEP_AST`, `RH_EAGER_COMPILE` | Turn off the release of cold compiled code, keep the syntax trees of lazy functions, compile every nested function at once. For before/after runs. | One thread-local read where used. |
| `RH_GC_STRESS=1` / `inc`, `RH_NO_GC` | Collect at every safe point (whole, or a few incremental units), or never collect automatically. | Read once per realm. |
| `RH_NO_IMAGE_DEFER`, `RH_NO_IMAGE_DROP` | Engine image deferral and far-pixel dropping off (see [image memory](image-memory.md)). | `OnceLock`. |
| `RH_PAINT_PROF=1` / `2` | Numbers-only split of each paint's cost on stderr. | `OnceLock`; timers only when on. |
| `RH_NO_DAMAGE_LAYER_REUSE`, `RH_NO_SKIP_SEND`, `RH_NO_FIXED_SCROLL_REUSE`, `RH_NO_ANIM_THROTTLE`, `RH_NO_OPAQUE_LAYER` | Turn individual painting shortcuts off for comparison runs. `RH_NO_ANIM_THROTTLE` can also be set at build time. | `OnceLock`. |
| `RH_AUTOPLAY=1` | Video may start without a tap (headless runs, tests). | One environment read per play attempt. |
| `RH_BENCH_SCALE`, `RH_BENCH_SCROLL` | Scale and scroll window of the built-in scroll benchmark. | Only in the benchmark. |

## Performance overlay

Settings, "Performance overlay" (off by default) draws the memory, CPU and
frame rate of the browser and each renderer over the page. The sampler thread
exists only while the switch is on and the app is in the foreground; each
process answers over its own channel. See [multiprocess](multiprocess.md).

## Agent memory report

The agent tool `debug memory` returns per-tab and shared memory as JSON: heap
sizes, object table length, caches and the rule index. See
[script heap memory](js-memory.md).

## Older Android properties

Earlier builds read a few `debug.rabbithole.*` system properties for the
heap census, allocator choice, GC trace, scroll statistics and the like.
They only affect logging and comparison runs and can be set only through
`adb shell`; the switches added in 0.2.74 do not use them.
