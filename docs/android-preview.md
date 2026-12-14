# Android browser preview

This opt-in arm64 APK opens the browser home page and uses its own profile.
It is an experiment for test devices. Keep personal data and passwords out
of the profile. The ordinary Android package defaults to the same isolated
renderer path as the isolated preview. Its
[Site isolation setting](android-frames.md#site-isolation-setting) applies only to the ordinary package.
The [renderer lab](android-isolation.md) remains available for synthetic
permission checks and process termination.

## Builds

Use the [Android build prerequisites](../app-android/build-apk.sh) and a
test keystore outside the checkout. Start with a clean revision and use
the same toolchain, key and Cargo profile for both modes.

```sh
unset RH_ANDROID_LAB
export RABBITHOLE_GIT_REV="$(git rev-parse HEAD)"
RH_ANDROID_PREVIEW=isolated bash app-android/build-apk.sh "$PWD/preview-isolated.apk"
RH_ANDROID_PREVIEW=threads bash app-android/build-apk.sh "$PWD/preview-threads.apk"
shasum -a 256 preview-isolated.apk preview-threads.apk
```

| Package | Build switch | Launch |
| --- | --- | --- |
| `dev.i234.rabbithole` | Neither switch set | Ordinary browser, isolated by default |
| `dev.i234.rabbithole.lab` | `RH_ANDROID_LAB` | On-device loopback fixture and lab panel |
| `dev.i234.rabbithole.preview` | `RH_ANDROID_PREVIEW` | RabbitHole Preview, full browser |

The switches are mutually exclusive. Each accepts `isolated` or `threads`.
Both preview modes use the same test application ID. Installing the control
over the isolated preview replaces that preview and retains its data. Record
the APK hash and mode before comparing measurements. Use a fresh preview
profile for each cold-start trial. Preserve the user's ordinary browser.

## Boundaries and recovery

The preview accepts explicit HTTP(S) VIEW intents with a host. Its VIEW
filter omits DEFAULT and BROWSABLE. Shortcuts target the installed activity.
The launcher remains usable without an initial URL. The preview has no
on-device fixture, test marker, failure button or process termination panel.

In the isolated build the browser owns network access, the profile, downloads,
storage, cookies, fonts and device audio. Android starts non-exported
isolated services. Binder checks the calling identities before a one-time
socket transfer. JNI requires a positive binding ID, zero probe port and
an empty probe path in the preview and the ordinary APK. The [lab](android-isolation.md) uses
a real port and a private marker instead. Both isolated builds require
the renderer handshake. Socket closure or a refused service leaves the
browser able to draw its own recovery UI. The preview waits for Reload or
a new navigation and never silently falls back to a content thread.
A pending GET can be retried without resubmitting a form body.

Android fixes the [site process model](multiprocess.md) with a provisional
budget of four active site processes, including internal pages. A tab can
join a service only when its primary site and its single broker grant match.
Opaque and keyless documents always need a fresh service. Ten service
declarations leave four slots for embedded sites and two for replacement
and asynchronous shutdown. Only
the sole tab of a departing renderer can borrow a spare at capacity. The
old renderer cannot accept new tabs while that slot drains. Another site
must wait for a slot. Close the last tab of a different site and retry.
An existing form stays in place on refusal and requires an explicit submit.

The browser routes named top-level targets before fetching a different
site. A browser-owned counter permits at most 19 cross-site handoffs after
the initial request, in addition to the per-fetch redirect checks. A fresh
navigation resets the counter. An explicit GET retry starts at the original
URL. If a document unexpectedly commits outside its site's renderer after
a POST or a previous corrective swap, the preview stops it without repeating
the request. This policy applies to top-level site keys.
Subdomains and ports can share a site. Cross-site HTTP(S) subframes
have a separate process pool and ephemeral storage per top document.

The native recovery panel uses fixed labels for failed startup, a reported
page task failure, rejected IPC or an unexpected disconnect. On Android 11
and later the browser may get a specific [exit reason](https://developer.android.com/reference/android/app/ApplicationExitInfo)
from the system. It matches the package, service name, PID, real UID and
binding time window against one of ten recent in-memory identities. No
history, process descriptions or traces are sent for this check. A missing
record or a signal alone cannot identify a low-memory kill.

In the isolated browser and preview the browser process decodes AVC
(H.264) for the renderer. The renderer never opens a platform codec or
queries one: it reports AVC from the probe the browser ran once and passed
at start-up, demuxes MP4 and MSE itself and sends access units to the
browser, which answers with decoded pictures. The browser bounds message
sizes, decoders per process and in all, and binds each decoder to its tab.
It frees a decoder when the tab closes, navigates to another process or its
renderer ends. See "H.264 across processes" in
[the multiprocess notes](multiprocess.md). The thread control decodes in
the application process as before. AAC is decoded by Symphonia in the
renderer; the platform AAC fallback is not used there. The permission set is unchanged.

Frame transport uses browser-owned shared buffers and bounded snapshots.
Only valid pixel bytes are copied. The isolated preview keeps the last UI
snapshot while an inactive tab releases its renderer paint cache and spare
frame grants. An in-use grant is retired when the UI releases it. Switching
back requests a new paint. Android memory warnings can discard background
tabs, which reload on activation. An explicit service failure waits for
the user's decision even across backgrounding. The service coalesces its
own Android memory callbacks on the existing sampler thread.

The isolated renderer checks large fixed elements in horizontal strips.
Transparent rows cost no layer pixels, so a nearly empty full-screen
container can coexist with a sticky header. When every pixel in a fixed
band matches, the renderer can send its premultiplied colour and bounds.
The browser blends it directly into the clipped page area. It checks row
order, disjointness and dimensions before accepting compact layers.
The combined overlay storage limit is 8 MiB, excluding the base canvas
and working memory. Across a frame, at most 64 compact bands can cover
4,194,304 pixels in total. Raster layers have a separate limit of 16,384
bands. Before the limit applies, rows of content painted above sticky
boxes join the base canvas wherever no fixed or sticky layer below them
can reach at any scroll. A sticky layer reaches its ink rows moved within
its containing block. Raster bands that still exceed the limit are cut
to their columns with ink. Effects that require a full backdrop or layers
beyond the limits can use a single canvas. The renderer keeps up to
64 MiB of layer rasters for the next paint. A flattened frame with fixed content stays at
its painted scroll position until a fresh frame arrives. The UI can keep scrolling and use
browser controls while it suppresses page taps on stale pixels. The
transport checks the metadata limit before reserving a shared buffer.

## Physical checks

Select a dedicated test device with `ANDROID_SERIAL`. Run the synthetic
server on the ADB host. It binds only to IPv4 loopback, serves a fixed set
of resources and suppresses request logs. It is separate from the APK.

```sh
python3 app-android/preview/tests/serve.py --check
python3 app-android/preview/tests/serve.py --port 8765
```

In a second terminal, check `adb reverse --list` for existing mappings.
Create a dedicated mapping and open the preview.

```sh
adb reverse --no-rebind tcp:8765 tcp:8765
adb install -r preview-isolated.apk
activity=dev.i234.rabbithole.preview/dev.i234.rabbithole.PreviewActivity
adb shell am start -W -n "$activity"
adb shell am start -W -n "$activity" -a android.intent.action.VIEW -d http://127.0.0.1:8765/session
```

1. Check the home page and a cold and warm explicit link. Verify the mode
   in `android preview pid=...`, distinct OS PIDs and UIDs in `RHIsolation`,
   the verified handshake, shared frame and UI arrival. In the thread control
   check that no renderer service starts. Keep device logs private.
2. On `/session` open the other site in a new tab. Use the tab picker to
   activate it. Check the independent counter, redirects, Back, Reload, a
   temporary note and the synthetic text download. Check that the input
   stays visible above the software keyboard and that dismissing it keeps
   the text. An Android height reduction can reveal a previously visible
   field on a scrollable page. Zoom, rotation, fixed controls and sticky
   ancestors are excluded. The two origins use
   `127.0.0.1` and `localhost`. The optional `/` and `/other` fixtures exercise
   cookies, local storage, redirects and a popup with no opener.
3. On `/select` open the long native list and check the initial selection,
   partial scrolling, hit testing and the stationary background. Check the
   history button and Back. In the browser menu try a 120 px vertical drag,
   its reverse, a slow 60 px gesture, a horizontal drag and a fast swipe.
   Compare the positions of matching text rows in screenshots. Dragging
   must stop on release without selecting an item. Reach the final row,
   rotate, reopen the menu and repeat in landscape.
4. For repeatable scrolling use `/scroll` (150 numbered cards) and `/sticky`
   (24 cards). Record the original `debug.rabbithole.scrollstats` property.
   Enable it for both modes with `adb shell setprop debug.rabbithole.scrollstats 1`
   and restore it afterwards. Compare identical gestures, elapsed time,
   redraws, missing canvas coverage (`cb`), and the sum of process PSS from
   `dumpsys meminfo -s PID`. Android activity start and time from native
   startup to frame receipt are different metrics. Neither measures display
   presentation. Record the date, device, Android version and trial count.
5. Exercise `/media` with the short VP9 and Ogg fixtures. A decoded frame or
   audio buffer accepted by the output does not establish playback quality
   or synchronization. Test background/foreground transitions and memory
   warnings independently. Confirm that the browser PID survives and an
   evicted tab can reload.
6. Test failed binding on a disposable build by disabling only the first
   service in a test copy of the preview manifest. The same browser PID
   must display the retry message with no content service, keep it across
   a background cycle and open the requested page through the next slot
   after Reload. Reinstall the unchanged signed preview for normal use.
7. Open the home page, two approved HTTPS test sites and Site A
   (`http://127.0.0.1:8765/session`) in separate tabs. Open Site B
   (`http://localhost:8765/session`) as a fifth site. Verify the capacity
   message and unchanged service identities. Close the only tab of another
   site and reload B. A new service must start. At capacity, a navigation
   away from a sole tab can also replace its own process.
8. With A shared by two tabs and B absent at capacity, open `/isolation`
   on A. Select the local checkbox and submit once. Verify the choice
   remains checked. Free a site, return to A, submit explicitly and check
   that B reports the sample POST. Repeat with spare capacity using the
   307 and 303 buttons. Expect a POST on B and a GET on B respectively.
   The named-window buttons must reuse one child tab across B and A.
   In a fresh profile compare `/hops/2` and `/hops/20`. Only the short
   chain should reach the session page.
9. Open `/notice` and wait for the full-screen panel. Exercise memory
   pressure, then dismiss the overlay. Verify that the underlying page
   updates and that neither the browser nor the page process was replaced.
10. Open `/formats` and then `/formats#stream` in separate fresh processes.
    Record the process IDs and both timings for AVC on each page. The first
    page calls `canPlayType` first. The second calls
    `MediaSource.isTypeSupported` first. Check VP9 and Ogg separately for
    each API. Repeat with the thread control on the same device.
11. Open `/sources`, try the standalone MP4 and check that the timer advances
    and the input button responds. Where the browser's probe found an AVC
    decoder, both buttons select and play the green MP4 in both modes. On a
    device without one, expect a media error, then a blue WebM video with
    the second button. Repeat that button on `/sources#generic`, which omits
    the first source's MIME type. Record the selected file and outcome in
    the thread control too.
12. On `/masthead`, scroll in both directions. Check the sticky header
    and the bottom marker during each drag as well as after release.
    Repeat on `/masthead#pin` for a fixed header and on `/masthead#shade`
    for a translucent full-screen overlay. Check that the rows move while
    the header stays in place. A screen recording can reveal drift between
    successive paints that individual screenshots miss.

Remove only the mapping created above with `adb reverse --remove tcp:8765`
and stop the test server. Keep revision, APK and symbol hashes, install
checks, raw measurements and remaining device gaps with the delivery.
