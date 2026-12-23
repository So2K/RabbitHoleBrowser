# Skipping sponsors in YouTube videos

RabbitHole skips the paid promotions inside YouTube videos with the times
people submit to [SponsorBlock](https://sponsor.ajay.app/). It is built in:
no extension runs. Settings, Privacy: "Skip sponsors in YouTube videos" (on)
and "Skip self-promotion and subscribe reminders too" (off).

- **Asking.** When a tab shows a video page, the browser process sends the
  first five hex digits of the SHA-256 of the video id to
  `sponsor.ajay.app/api/skipSegments/`. The answer holds every video with
  that prefix; the right one is picked on this computer. The server sees the
  prefix, the IP address and `RabbitHole/<version>`; no cookies, no id.
- **Skipping.** `app/src/gui/sponsor.js` listens to the media events of the
  player and seeks to the end of a segment. Overlapping segments are left in
  one jump. Nothing is done during YouTube's own adverts, or when the length
  of the video differs by more than 3 s from the one the times were made for.
- **Undo.** A notice in the player offers it for five seconds. Seeking back
  into a skipped part plays it as well.
- **Marks.** Segments are coloured on the progress bar.

Not done: videos embedded in other sites, muting, chapters, submitting or
voting, and the "segment was skipped" report the extension sends.

Segment data: SponsorBlock, <https://sponsor.ajay.app>, CC BY-NC-SA 4.0. It
is fetched when needed and not shipped with the browser. The code here is
our own; none is taken from the extension (GPL-3.0).
