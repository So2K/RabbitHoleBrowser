(function (id, segments, animate) {
  'use strict';
  // Skips the given parts of the video shown. Runs in the page, installed
  // once per document; later calls only replace the data. Media events do
  // not bubble but are captured, so nothing is polled.
  var S = window.__rabbitholeSkip;
  if (!S) {
    S = { id: '', segments: [], timer: 0, marks: null, notice: null };
    Object.defineProperty(window, '__rabbitholeSkip', { value: S });
    var COLORS = { sponsor: '#00d400', selfpromo: '#ffff00', interaction: '#cc00ff' };
    var RU = /^ru/i.test(document.documentElement.lang || '');
    var NAMES = RU
      ? { sponsor: 'реклама', selfpromo: 'самореклама', interaction: 'просьба подписаться' }
      : { sponsor: 'sponsor', selfpromo: 'self-promotion', interaction: 'subscribe reminder' };
    var videoId = function () {
      var m = /^\/(?:shorts|live|embed)\/([\w-]{11})(?:\/|$)/.exec(location.pathname);
      if (m) return m[1];
      return location.pathname === '/watch' ? new URLSearchParams(location.search).get('v') || '' : '';
    };
    var playerOf = function (v) { return v && v.closest ? v.closest('#movie_player, #shorts-player') : null; };
    // Whether `v` plays the video the data is about (not an advert before
    // it, a preview or the next video).
    var ours = function (v) {
      if (!S.segments.length || !v || v.tagName !== 'VIDEO') return null;
      var p = playerOf(v);
      if (!p || p.classList.contains('ad-showing') || p.classList.contains('ad-interrupting')) return null;
      return videoId() === S.id ? p : null;
    };
    // Data made for another cut of the video would skip the wrong part.
    var fits = function (s, v) {
      return !(s.length > 0 && isFinite(v.duration) && Math.abs(v.duration - s.length) > 3);
    };
    var clock = function (t) {
      t = Math.max(1, Math.round(t));
      return Math.floor(t / 60) + ':' + ('0' + t % 60).slice(-2);
    };
    var hush = function (e) { e.stopPropagation(); };
    var closeNotice = function () {
      if (S.notice) { clearTimeout(S.notice.timer); S.notice.box.remove(); S.notice = null; }
    };
    var notify = function (p, v, skipped, from, to) {
      closeNotice();
      var box = document.createElement('div');
      box.style.cssText = 'position:absolute;right:12px;bottom:72px;z-index:70;display:flex;align-items:center;gap:12px;padding:8px 8px 8px 14px;border-radius:18px;background:rgba(20,20,20,.88);color:#fff;font:500 13px Roboto,Arial,sans-serif;line-height:20px;cursor:default';
      var text = document.createElement('span');
      text.textContent = (RU ? 'Пропущено: ' : 'Skipped: ') + NAMES[skipped[0].category] + ' (' + clock(to - from) + ')';
      var undo = document.createElement('button');
      undo.type = 'button';
      undo.textContent = RU ? 'Вернуть' : 'Undo';
      undo.style.cssText = 'border:0;border-radius:12px;padding:3px 11px;background:#fff;color:#111;font:inherit;cursor:pointer';
      ['mousedown', 'mouseup', 'pointerdown', 'pointerup', 'dblclick'].forEach(function (n) { box.addEventListener(n, hush); });
      box.addEventListener('click', function (e) {
        e.stopPropagation();
        if (e.target !== undo) return;
        skipped.forEach(function (s) { s.kept = true; });
        closeNotice();
        if (ours(v)) v.currentTime = from;
      });
      box.appendChild(text);
      box.appendChild(undo);
      p.appendChild(box);
      if (animate && box.animate) box.animate([{ opacity: 0 }, { opacity: 1 }], 160);
      S.notice = { box: box, timer: setTimeout(closeNotice, 5000) };
    };
    var check = function (v) {
      var p = ours(v);
      if (!p) return;
      mark(p, v);
      if (v.paused || v.seeking) return;
      var t = v.currentTime, end = t, skipped = [], next = Infinity, grew = true;
      S.segments.forEach(function (s) {
        // Playing on past a part that was watched on purpose arms it again.
        if (s.kept && (t >= s.end || t < s.start - 1)) s.kept = false;
      });
      // Overlapping and touching parts are left in one jump.
      while (grew) {
        grew = false;
        S.segments.forEach(function (s) {
          if (s.kept || !fits(s, v) || skipped.indexOf(s) >= 0) return;
          if (s.start <= end + (skipped.length ? 0.2 : 0.02) && s.end > end + 0.2) {
            end = s.end; skipped.push(s); grew = true;
          }
        });
      }
      if (skipped.length) {
        if (isFinite(v.duration)) end = Math.min(end, v.duration);
        if (end - t < 0.2) return;
        skipped.forEach(function (s) { s.done = true; });
        v.currentTime = end;
        notify(p, v, skipped, t, end);
        return;
      }
      S.segments.forEach(function (s) { if (!s.kept && fits(s, v) && s.start > t) next = Math.min(next, s.start); });
      // `timeupdate` comes a few times a second: a timer hits the start itself.
      clearTimeout(S.timer);
      var wait = (next - t) / (v.playbackRate || 1);
      if (wait < 0.6) S.timer = setTimeout(function () { check(v); }, wait * 1000);
    };
    var mark = function (p, v) {
      var bar = p.querySelector('.ytp-progress-bar');
      if (!bar || !(v.duration > 0) || !isFinite(v.duration)) return;
      var m = S.marks;
      if (m && m.box.parentNode === bar && m.data === S.segments && m.duration === v.duration) return;
      if (m) m.box.remove();
      var box = document.createElement('div');
      box.style.cssText = 'position:absolute;left:0;top:0;width:100%;height:100%;pointer-events:none;z-index:45';
      S.segments.forEach(function (s) {
        if (!fits(s, v)) return;
        var e = document.createElement('div'), a = Math.min(1, s.start / v.duration), b = Math.min(1, s.end / v.duration);
        e.style.cssText = 'position:absolute;top:0;height:100%;opacity:.75;left:' + a * 100 + '%;width:' + (b - a) * 100 + '%;background:' + COLORS[s.category];
        box.appendChild(e);
      });
      bar.appendChild(box);
      S.marks = { box: box, data: S.segments, duration: v.duration };
    };
    ['timeupdate', 'durationchange', 'playing', 'seeked', 'ratechange'].forEach(function (n) {
      document.addEventListener(n, function (e) { if (S.segments.length) check(e.target); }, true);
    });
    document.addEventListener('seeking', function (e) {
      var v = e.target;
      if (!ours(v)) return;
      var t = v.currentTime;
      // Going back into a part that was skipped once: it is wanted.
      S.segments.forEach(function (s) { if (s.done && t >= s.start - 0.05 && t < s.end - 0.05) s.kept = true; });
    }, true);
    S.set = function (id, segments) {
      clearTimeout(S.timer);
      closeNotice();
      if (S.marks) { S.marks.box.remove(); S.marks = null; }
      S.id = id;
      S.segments = segments;
      if (segments.length) document.querySelectorAll('video').forEach(check);
    };
  }
  S.set(id, segments);
})
