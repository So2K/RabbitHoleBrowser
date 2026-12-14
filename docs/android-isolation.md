# Android renderer lab

The regular Android package in this tree uses [isolated services](android-frames.md).
The lab is a separate
arm64 test package, `dev.i234.rabbithole.lab`, with its own profile, no VIEW
filter and no access to the regular browser's files. It always opens a
synthetic HTTP page served by the app on the phone. Use a test device and
keep the lab profile free of personal data.

Use the [Android browser preview](android-preview.md) for ordinary
navigation with the same isolated renderer transport.

## Build and run

Use the Android prerequisites in the [build script](../app-android/build-apk.sh)
with a JDK, an Android 35 platform jar, build tools, the NDK and a test keystore
outside the checkout. The minimum runtime is API 26. Record the clean source
revision and the hash of each signed APK.

```sh
rev=$(git rev-parse HEAD)
export RABBITHOLE_GIT_REV="$rev"
RH_ANDROID_LAB=isolated bash app-android/build-apk.sh "$PWD/isolated.apk"
RH_ANDROID_LAB=threads  bash app-android/build-apk.sh "$PWD/threads.apk"
shasum -a 256 isolated.apk threads.apk
```

Both modes use the test version scheme and the same lab application ID.
Installing one replaces the other. With both `RH_ANDROID_LAB` and
`RH_ANDROID_PREVIEW` unset the normal APK uses its own manifest and
activity with isolated renderers enabled. An unknown value stops the build.

Select one authorized test phone with `ANDROID_SERIAL`. Start the log before
launching the installed APK. Keep the log private.

```sh
adb install -r isolated.apk
adb logcat -v threadtime -s RHIsolation:I RabbitHole:I > phone.log
```

In a second shell with the same device selected, run the following.

```sh
adb shell am start -W -n dev.i234.rabbithole.lab/dev.i234.rabbithole.LabActivity
adb shell 'ps -A -o USER,PID,NAME | grep -F dev.i234.rabbithole.lab'
```

1. Check **Page ready**, **Running**, **Passed** and a load count. The green
   native panel shows both PIDs and UIDs. Check the browser and the isolated
   service against `ps` and the Binder log.
2. Tap **End renderer**. Wait for **Renderer stopped**. Run `ps` again.
   The browser stays up. The test service should be gone. The browser
   draws the recovery controls without starting another renderer.
3. Tap **Test failed bind**. The app deliberately rejects the new binding
   before handing off the socket. Check **Isolation failed** and the absence
   of a content process. No document should render in the browser.
4. Tap **Reload test**. Check **Page ready**, a higher load count, the same
   browser PID and a fresh isolated PID. Stop logcat with Ctrl+C.
5. Run `python3 app-android/lab/verify-log.py phone.log` with Python 3.8+.
   It correlates the last launch, both verified frames, the stop and the
   rejected handoff with the emitting PIDs. Keep screenshots and `ps`
   snapshots too. A log alone cannot prove what was displayed.

Use a fresh launch for this sequence. The negative control is available
only while the local test tab has no renderer. **End renderer** affects
all tabs hosted by that isolated service. It never accepts a PID from a
page, shell argument or intent. Tapping the panel text collapses the
buttons. Long-pressing it rotates only this activity.

## Boundary and lifetime

- Ten non-exported services have `android:isolatedProcess="true"` and
  distinct process names. A slot serves a single process generation.
  A binding ID stays stable across the asynchronous launch. It is
  independent of the OS PID.
- The browser makes a Unix socket pair. `ParcelFileDescriptor.fromFd`
  duplicates one endpoint before JNI returns. An explicit binding starts a
  service and gives it a one-use callback. The callback validates the
  kernel-supplied Binder PID, UID and Android user before writing the PFD
  into the synchronous reply. On API 34+ the browser checks
  `Process.isIsolatedUid`. On older versions it accepts only a per-user
  system-zygote isolated app ID in 99000–99999.
  The service itself checks `Process.isIsolated` from API 28 and excludes
  application UIDs on 26 and 27. The negative controls are required on all
  versions.
- The browser closes its spare endpoint after parceling or on cancellation.
  The service borrows its PFD for JNI, duplicates the socket into Rust and
  closes the PFD. The shared renderer requires `Hello` first. The host
  requires `Sandbox` with the one Android layer before any other reply.
  Unexpected descriptors, invalid messages and a 12-second bootstrap
  timeout close the channel. The browser unbinds on failure or last-tab
  close. A service can terminate only itself. A stopped service cannot
  receive an earlier binding's socket.
- The browser writes and reads a private marker before the handoff and
  reads the same file again after the probes. The service must fail to
  open it. Permission errors count. A missing file counts only if the
  package directory is also hidden or inaccessible. The browser fetches
  the exact loopback page and checks the response bytes. The isolated
  process must get `EACCES` or `EPERM` on a direct TCP connect to that
  listener before the engine's direct-network ban runs. A timeout or
  refused connection fails the test. The browser subsequently serves the
  real navigation via the regular network broker.
- The Unix framing limit is 64 MiB with at most eight descriptors per
  message. Startup probes cover invalid lengths, truncation, excess
  descriptors, close-on-exec and EOF. The browser creates Android shared
  memory, maps it before exporting the fd and requires a fixed size.
  Regular-file backends require grow and shrink seals. The UI consumes
  private, bounded snapshots. It never trusts a pointer, mapping or
  mutable image supplied by a renderer. Startup checks include a refused
  shrink, length and budget checks, immutability and safe reuse.
- A frame grant is at most 32 MiB. The per-renderer grant budgets are
  96 MiB of frames and 48 MiB of video. Private snapshots have a separate
  combined budget of 144 MiB. Memory is allocated on demand. Inline
  frames still cross the process boundary. The log verifier specifically
  requires shared frames. Android denies brokered `file:` reads until
  there is a user-selected file grant mechanism. Fonts use the existing
  browser catalog. Audio is played by the browser.

## Extended checks

- **Sites** follows an HTTP 302 from `127.0.0.1` to `127.0.0.2` on the
  same random port. Check the PID change, cookie and local storage
  boundaries, then follow **Return to site A**. The original state must
  be restored. Each server also checks that the HTTP-only cookie and
  script cookie for its own host arrived without the other host's values.
- **Popup** requests a new tab with `noopener` through a cross-site
  redirect. Check both services with `ps`, the tab switcher and the
  `/popup-passed` request. This checks a detached popup only.
- **Media** uses the repository's synthetic `blue-vp9.webm` and `tone.ogg`.
  Tap **Play both samples**. Inspect the blue picture, both clocks and
  the browser logs for a shared video picture and real audio frames.
  These short checks do not measure A/V sync or sustained decode.
- Type into the field. Rotate and return. Send the app to the background
  and bring it back. With two tabs open, use
  `adb shell am send-trim-memory dev.i234.rabbithole.lab RUNNING_LOW`,
  then `COMPLETE` while backgrounded. Check discarded tabs, unbinding,
  reloading, state and the browser PID. These are simulated callbacks.
- Compare both APKs on the same device with the same page and gestures.
  Record OS, date, revision, display mode, start conditions and sample
  counts. Measure `am start -W` separately from the first UI frame. Use
  `adb shell dumpsys meminfo -s PID` for the browser and each live service.
  Sum PSS, keeping the per-process readings. **Scroll** has 150 fixed
  rows. Both builds enable the existing `rh-scroll` UI counters. `cb`
  counts redraws with missing content, a different metric from dropped
  display frames. Renderer-side timings are process-local.

## Service limits

The [site model](multiprocess.md#process-model) groups tabs by site.
The provisional four-process limit refuses a new site when no dedicated
slot is available. See the [replacement and retry checks](android-preview.md).
There is a separate budget of four processes for [embedded documents](android-frames.md)
and two additional service slots for transitions. Android memory callbacks
discard tabs and release services. There is no adaptive process limit yet.
The sandbox relies on the OS isolated UID and the existing broker policy.
No additional syscall filter is installed. Stronger filters would need to
preserve Binder, ART, the allocator, shared memory and JIT requirements on
each supported OS. The lab is the only package with built-in denial probes
and manual failure controls.
