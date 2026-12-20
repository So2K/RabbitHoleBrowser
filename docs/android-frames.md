# Android document isolation

By default the regular arm64 APK in this tree runs browser UI and network/storage
brokers in the application process. Web content runs in non-exported
[isolated services](https://developer.android.com/guide/topics/manifest/service-element#isolated).
The [preview](android-preview.md) has its own profile. The [lab](android-isolation.md)
adds synthetic denial and termination checks. A service failure never
changes the selected mode.

## Site isolation setting

The regular package (`dev.i234.rabbithole`) starts with isolation **On**.
Open **Settings → Security → Site isolation** or type `about:settings`.
The value shown is the mode running in this process. **Turn off** opens
an Android confirmation dialog. **Cancel** leaves the session untouched.
**Turn off and close** saves the choice and closes the app. Reopen
RabbitHole from its icon. Use **Turn on** and **Turn on and close** to
restore the default. Save work and finish downloads before closing.
The usual session restoration preference applies.

**Off** runs web content on threads inside the browser process. Pages and
embedded documents lose their separate Android process identities and the
protection of the isolated services. A renderer failure can affect the
entire browser. Use this mode only for comparison with test data. Both
modes use the same installed application, permissions and profile. An
update preserves the choice. Check **Renderer processes** on
`about:version` after reopening.

Only a navigation from the active internal Settings page can request
the prompt. Its link carries no setting value. External intents, the
address bar and the general settings form have no handler to change the
mode. The positive button filters obscured touches and the dialog is
dismissed when the activity stops. The browser stores an explicit opt-out
in the private Android preference `renderer_mode/allow_in_process_content`.
It waits for [commit](https://developer.android.com/reference/android/content/SharedPreferences.Editor#commit())
before closing. Re-enabling isolation removes the opt-out. A missing or
unreadable preference selects isolation. The browser reads it once before
creating tabs. Renderer services do not read this preference. Lab and
Preview retain their build-time modes and do not show the control.

To check a regular APK on a dedicated test device, record its SHA-256,
the mode in Settings and the browser PID. Cancel the change once. Confirm
that the PID and mode are unchanged. Then switch Off, reopen, switch On
and reopen. Check the same APK hash, fresh browser PIDs and the mode on
each launch. With a loaded test page, `adb shell ps -A` should show
distinct isolated renderer UIDs in On mode. In Off mode check for
`rabbithole-tab` threads in the browser with `adb shell ps -T -p PID`.
Finish in On mode before running the isolation checks below.

## Process and document ownership with isolation on

- The browser assigns a schemeful site key to each renderer. A process
  may host several documents from that site, including different ports
  and subdomains. A site is a wider trust boundary than a web origin.
- A different-site HTTP(S) iframe or frame is handed to the browser
  before creating a local child document. The same applies to objects
  recognized as documents. The layout engine accepts only relative
  object URLs here. A base URL or redirect may change the site. A local blank
  document loses DOM access when it navigates away. An ordinary inherited
  blank, srcdoc or same-site child can still run locally. A nested A in
  A → B → A belongs to the embedded pool, separate from the top A.
- Four services are available to top documents, four to embedded sites,
  with two additional service declarations to let replacements drain.
  Another page's embedded service cannot supply a grant. Exhaustion can
  leave a frame blank. A missing frame never runs in its parent as a
  fallback. Memory pressure may discard background tabs.
- Every top document gets a new in-memory namespace. Embedded sites have
  separate cookie jars, network contexts without HTTP disk caching,
  localStorage, IndexedDB and Cache Storage in that namespace. Reloading
  a frame retains that site's partition. Replacing the enclosing document,
  discarding it or closing its tab releases the partition. When third-party
  cookies are blocked the embedded partition has no cookie jar for either
  script access or network requests. These controls do not partition
  same-site frames within the same renderer.
- The browser binds each child to the owner's tab and worker epoch, a local
  frame ID and the current frame navigation. Any document replacement in
  the child gets a fresh epoch. Detach tears down its descendants. A lost
  child or failed bind completes the owner's load event without granting
  access to a substitute document. The owner releases its pending form
  data after the first handoff. Updates carry only placement and policy
  metadata. Neither a layout update nor newly available capacity can
  resubmit a completed form.
- Clearing all site data or changing the third-party cookie policy
  retires affected embedded workers. Clearing one host retires trees
  containing that site and clears matching cookies in other temporary
  jars. The browser completes pending root frame loads and revokes child
  input. Reload the page to reopen retired frames.

## Broker checks

A child handle has no top-level window binding. Its traffic cannot use the
tab event path for downloads, dialogs, clipboard actions, external intents,
popups, history, orientation or fullscreen. Embedded navigations carry a
bounded HTTP(S) GET or form POST. The browser rebuilds the request with
the owner's origin, omits the private referrer path and strips supplied
authority headers. The loader uses an iframe destination, including for
browser-mediated redirect handoffs. Only the browser's network path can
report a handoff. On startup and subsequent settings updates, the
renderer receives tracker and consent exceptions for its own site only.
The download directory stays in the browser. The browser validates HTTP
methods and field syntax before transport. WebSocket handshakes need a
valid protocol token for each subprotocol and an initiator covered by
the renderer's site grant.

[Owner source restrictions](https://www.w3.org/TR/CSP3/#directive-frame-src)
are checked again in the browser on remote navigation and redirect. The
broker checks the final site's grant, the enclosing origins against
[frame-ancestors](https://www.w3.org/TR/CSP3/#directive-frame-ancestors)
and X-Frame-Options before it sends the embedded root response to the
renderer. A one-use commit grant is issued after response filtering
and download interception. Stopping a load revokes the grant, including
while a response is still in flight. The child checks the policy again
before building the page. A different-site
redirect of a local frame GET stops before the foreign hop. A local POST
that would require a handoff without a trusted browser-issued request is
refused. Redirected embedded roots use the browser's pending request and
the browser's handoff counter. A failed transfer never triggers an
automatic POST retry.

The browser checks [postMessage targets](https://html.spec.whatwg.org/multipage/web-messaging.html#posting-messages)
before crossing a process boundary. A message can reach any remote
ancestor, up to the four-level limit, and replies through `event.source`
return to the sender. The browser derives the sender origin from its own
record of the sender's committed document, not from the renderer, and
checks it against the origin at posting time. A local subframe can post
upward only when it has the same origin as its renderer's root document;
messages from opaque, sandboxed without the same origin or `data:` frames
are dropped. A renderer cannot declare another subdomain or port as the
immediate owner of a remote frame. A local same-site subframe with a
different origin therefore cannot host an additional cross-site frame
without a separate browser record. The browser limits the message rate of
each sending renderer, and the receiving engine rechecks the origin and
navigation. The serialized data limit is 256 KiB per message, including
any [channel header](message-port-frame-bridge.md#isolated-documents).

The browser also supports `postMessage` between named, directly embedded
peers of the same origin. Both documents must share a direct owner. Their
initial names come from that owner's iframe attributes. A peer can reply
through `event.source` or exchange `MessagePort` endpoints. The browser
revokes the routes when either document leaves. General sibling access,
other transferred platform handles and `window.opener` messages remain
unsupported across processes.

## Presentation and current limits

The owner draws an opaque marker. The browser replaces only matching
pixels inside the clipped frame and page area. It tracks ownership for
each copied pixel and routes input to the visible worker. The marker is
a layout hint. An owning page controls the placement of its own frames
and can cover them. Protected browser chrome is drawn afterwards. The
browser never sends the embedded raster back to a parent renderer.

An Android frame placement can follow the document, the owner's fixed
viewport or a single sticky layer. For that layer the renderer resolves
CSS insets against its viewport. The browser moves the frame and its clip
together within the containing block, using the same calculation as the
marker. Scrolling preserves the placement revision. Nested sticky scopes,
inner scroll containers and independent outer clips still use layout
updates. A fixed element inside a local iframe stays relative to that
iframe's viewport. The outer iframe can still move with the document.
Passive frame markers retain paint geometry outside the hit-test list.
All placements use the same clipping and pixel ownership checks.

Keyboard input follows a user press on the visible child. While the
keyboard is resizing the viewport the browser can keep the editor focused.
Key delivery requires the pressed document point to remain visible in
the current composition. Hiding or detaching the frame revokes focus.

- Four ancestor levels, 16 local and remote frames combined per document,
  at most 48 frame descriptors per tree and ten live embedded documents
  per top document. A document can retain up to
  eight site partitions. A snapshot is capped at 2 MiB. Form data is
  capped at 512 KiB. Owner policy uses up to 16 source lists of 4096
  bytes each.
- A single embedded view is limited to 4096 device pixels per side and
  3 × 1024² pixels in area, with 6 × 1024² view pixels across the tree.
  View-pixel limits exclude overscan, layer buffers, media and JS heaps.
- Rectangular clips and translations are supported. Invisible frames can
  still load and receive permitted messages. Some transforms, shape
  clips and translucent layers cannot be composed safely.
- Frames requiring an opaque sandbox origin, data documents and foreign
  blob documents are refused until an independent opaque context exists.
  Cross-process frame navigation does not intercept requests with a
  local service worker. This can break widgets, media and sign-in flows.
- The isolated renderer does not probe or open the platform AVC decoder.
  The browser decodes H.264 for it and returns compact YUV pictures; the
  renderer converts them and sends RGBA through its video grants as for any
  other codec. See [media checks](android-preview.md) and "H.264 across
  processes" in [the multiprocess notes](multiprocess.md).
- Android OS isolation and broker checks reduce the privileges of a page.
  This development browser has partial web platform and response filtering
  coverage. Avoid sensitive accounts.

## Reproduction on a dedicated test device

Use the [build and installation instructions](android-preview.md#builds)
to set up the SDK, NDK, JDK and a compatible keystore outside the checkout.
Record the complete Git revision, signed APK SHA-256, test date, phone
model and Android version. Check the regular package without test mode
environment variables and use Preview for destructive profile tests.
Build the regular APK outside the checkout. Verify the signature before
updating an existing installation. Keep the existing profile.

```sh
unset RH_ANDROID_PREVIEW RH_ANDROID_LAB RH_APK_TEST RABBITHOLE_GIT_REV
git rev-parse HEAD
bash app-android/build-apk.sh "$TMPDIR/regular.apk"
"$BUILD_TOOLS/apksigner" verify --print-certs "$TMPDIR/regular.apk"
adb install -r "$TMPDIR/regular.apk"
```

```sh
python3 -B app-android/tests/check-package.py
python3 -B app-android/preview/tests/serve.py --check
cargo test --locked -p rabbithole-engine --test remote_frames
cargo test --locked -p rabbithole --bin rabbithole gui::
python3 -B app-android/preview/tests/serve.py --port 8765 --record-embedded
```

In another terminal select a dedicated test phone with ANDROID_SERIAL.
Use an unused port and remove the reverse mapping after the checks.

```sh
adb reverse --no-rebind tcp:8765 tcp:8765
activity=dev.i234.rabbithole.preview/dev.i234.rabbithole.PreviewActivity
adb shell am start -W -n "$activity" -a android.intent.action.VIEW -d http://127.0.0.1:8765/embedded
adb shell ps -A -o USER,PID,PPID,NAME
```

Repeat a cold and warm web launch with
`activity=dev.i234.rabbithole/.MainActivity` and the same VIEW command.
Check two links delivered during startup, a shortcut if available and a
return via Recents. Each new link should open once. Recents must preserve
the current tab count. External links must use HTTP or HTTPS. The startup
queue and the live queue each accept up to 16 pending links, each limited
to 65,536 Java string units.

1. On `/embedded`, correlate service identities in RHIsolation with
   process listings. Expect one browser and three different isolated UIDs
   for A, B and nested A. Tap B and run **Probe frames**. Check the
   targeted reply, ignored wrong target, denied foreign DOM access and
   readable local srcdoc. Drag across the inner and outer rows separately.
2. On `/embedded/policy`, check the allowed middle frame and four
   blocked documents. The fixture must not receive any policy-executed
   marker. HTTP receipt of a response header alone does not mean the
   document executed.
3. On `/embedded/navigation`, follow the redirect, return to B and
   submit the test POST once. Verify the count at the server and that
   the top document and its UI remain unchanged.
4. On `/embedded/lifecycle`, tap, hide, show, remove, mount and replace.
   A hidden or removed frame must not receive a tap. Verify the replacement
   displays its own counter.
5. On `http://localhost:8765/embedded/storage-top`, write B's marker,
   follow the link to A and write separate values in all three documents.
   Reload B alone, use **Fresh top A**, then return to standalone B.
   Compare localStorage and both script and HTTP-only cookie observations.
   Repeat with third-party cookies blocked.
6. Verify recovery after a child stops. The outer document and browser
   must remain responsive, with fresh identities on reload. Also run the
   independent [lab denial checks](android-isolation.md#build-and-run).
7. On `/embedded/occlusion`, tap B's visible button and the cover drawn
   by A. The covered button in B must remain at zero. Enter synthetic text
   in B's field and verify that the input event reaches only B.
8. Start at `http://localhost:8765/embedded/databases-top`. Write the
   standalone markers. Follow the link to A. B should start with empty
   IndexedDB and Cache Storage. Test both stores after a write, a B-only
   reload and a fresh top A, then revisit standalone B.
9. On `/embedded/pressure`, compare 16 frame load events with at most
   ten B readiness messages. Inspect the host log and process list before
   attributing any missing message to a limit. Release all frames and
   check that only the top document and browser remain.
10. On `/embedded/named-form`, note the request counts, send a sample
    POST to the named B frame and tap its button. Use **Move and resize B**
    and refresh the counts. Expect one POST, the same B tap count and the
    same displayed document. Submit again explicitly for a second POST.
    Use **Start A iframe GET redirect**. Verify one A redirect, one B
    arrival and an unchanged top A.
11. On `/embedded/privileges`, check that the static child displays text
    without running scripts. Try the restricted POST, the popup, then
    the control POST. Expect one tab and one server POST from the control.
    The opaque and attachment slots should stay blank. Only the control
    and restricted script markers and the popup click marker may arrive.
    Expect no popup document, executed attachment or download.
12. On `/embedded/sticky`, tap B, scroll on the outer rows to pin
    the header and tap B again. The same document should show two taps.
    A tap just outside the clipped area of B must produce no
    `sticky-clipped` marker. Return to the top and tap B again.
13. Repeat on `/embedded/sticky#bottom`. Scroll on the rows above the
    footer. The child should stay visible at the bottom during drags and
    inertia. Verify the tap count before and after each scroll, then tap
    outside the clip and check that the child count stays unchanged.
14. On `/embedded/sticky#passive`, tap B and then the visible A button.
    Scroll on the outer rows to pin the header and repeat. The orange
    surface should stay visible during the gesture. Tapping the passive
    surface must leave both counters unchanged. Direct taps on A should
    advance its counter to two. B should stay at zero.
15. Finish with `adb reverse --remove tcp:8765` and stop the fixture.

## Embedded frames and resources

Embedded cross-site frames are costly on a phone, so the browser limits
them. Details are in [multiprocess.md](multiprocess.md#frames-far-from-the-viewport).

- A cross-origin frame far from the viewport starts only when the page
  scrolls near it.
- Frames that are far away, hidden or in a background tab are throttled:
  no animation frames, CSS animation ticks or paints. A frame that is
  fully clipped causes no redraws of the page.
- A cross-origin frame you have not touched animates at up to 30 frames per
  second. Input lifts the limit; the override is the property
  `debug.rabbithole.embedfps` (adb only).
- A page keeps at most clamp(RAM in GB + 1, 3, 8) live frame documents. Far,
  untouched frames beyond that are unloaded and reload when you scroll back.
  Under memory pressure all such frames are released.
  `adb shell setprop debug.rabbithole.release <n>` triggers the pressure
  path once, see [diagnostics](diagnostics.md).
- In our tests, pages with many embedded frames no longer have their
  renderer killed by Android.
