// The Chromium-family surface that page scripts and bot-detection code
// probe: window.chrome (loadTimes, csi, app), speechSynthesis, the member
// order of Navigator.prototype, and a few small shape details. Workers drop
// the window-only parts in worker.js. Evaluated after every other API.
(function () {
  'use strict';
  const g = globalThis;
  const N = g.__rhNative;
  const setTimeout = g.setTimeout;
  const hidden = (o, k, v) => Object.defineProperty(o, k, { value: v, writable: true, configurable: true });
  const method = (o, name, fn) => Object.defineProperty(o, name, { value: N.named(fn, name), writable: true, configurable: true, enumerable: true });

  // fetch(input, init) takes one required argument.
  if (typeof g.fetch === 'function') Object.defineProperty(g.fetch, 'length', { value: 1, configurable: true });

  // ------------------------------------------------------------ window.chrome
  // Present in every Chromium page: loadTimes(), csi() and app are
  // reachable without an extension (chrome.runtime only exists for pages an
  // extension is externally connectable to).
  const timing = () => g.performance.timing;
  const secs = (ms) => (ms ? ms / 1000 : 0);
  const nav = () => (g.performance.getEntriesByType ? g.performance.getEntriesByType('navigation')[0] : undefined);
  const chrome = {};
  method(chrome, 'loadTimes', function loadTimes() {
    const t = timing(), e = nav();
    const proto = (e && e.nextHopProtocol) || 'h2';
    return {
      requestTime: secs(t.navigationStart),
      startLoadTime: secs(t.navigationStart),
      commitLoadTime: secs(t.responseStart),
      finishDocumentLoadTime: secs(t.domContentLoadedEventEnd),
      finishLoadTime: secs(t.loadEventEnd),
      firstPaintTime: secs(t.domContentLoadedEventEnd),
      firstPaintAfterLoadTime: 0,
      navigationType: 'Other',
      wasFetchedViaSpdy: proto === 'h2' || proto === 'h3',
      wasNpnNegotiated: proto === 'h2' || proto === 'h3',
      npnNegotiatedProtocol: proto === 'h2' || proto === 'h3' ? proto : 'unknown',
      wasAlternateProtocolAvailable: false,
      connectionInfo: proto || 'http/1.1',
    };
  });
  method(chrome, 'csi', function csi() {
    const t = timing();
    return { startE: t.navigationStart, onloadT: t.loadEventEnd || 0, pageT: Date.now() - t.navigationStart + 0.5, tran: 15 };
  });
  const InstallState = { DISABLED: 'disabled', INSTALLED: 'installed', NOT_INSTALLED: 'not_installed' };
  const RunningState = { CANNOT_RUN: 'cannot_run', READY_TO_RUN: 'ready_to_run', RUNNING: 'running' };
  const app = { isInstalled: false, InstallState, RunningState };
  method(app, 'getDetails', function getDetails() { return null; });
  method(app, 'getIsInstalled', function getIsInstalled() { return false; });
  method(app, 'installState', function installState(callback) { if (typeof callback === 'function') callback('not_installed'); });
  method(app, 'runningState', function runningState() { return 'cannot_run'; });
  Object.defineProperty(chrome, 'app', { value: app, writable: true, configurable: true, enumerable: true });
  Object.defineProperty(g, 'chrome', { value: chrome, writable: true, configurable: true, enumerable: true });

  // ------------------------------------------------------- speechSynthesis
  // No speech engine: no voices; speaking fails the way Chromium does
  // without one.
  const S = Symbol('speech');
  class SpeechSynthesisUtterance extends g.EventTarget {
    constructor(text) { super(); hidden(this, S, { text: text === undefined ? '' : String(text), lang: '', voice: null, volume: 1, rate: 1, pitch: 1 }); }
  }
  for (const k of ['text', 'lang', 'voice', 'volume', 'rate', 'pitch']) Object.defineProperty(SpeechSynthesisUtterance.prototype, k, { get() { return this[S][k]; }, set(v) { this[S][k] = k === 'text' || k === 'lang' ? String(v) : v; }, configurable: true, enumerable: true });
  Object.defineProperty(SpeechSynthesisUtterance.prototype, Symbol.toStringTag, { value: 'SpeechSynthesisUtterance', configurable: true });
  N.installHandlers(SpeechSynthesisUtterance.prototype, ['start', 'end', 'error', 'pause', 'resume', 'mark', 'boundary']);
  class SpeechSynthesis extends g.EventTarget {
    constructor() { super(); throw new TypeError('Illegal constructor'); }
    get speaking() { return false; }
    get pending() { return false; }
    get paused() { return false; }
    getVoices() { return []; }
    speak(u) { setTimeout(() => { const e = new Event('error'); Object.defineProperty(e, 'error', { value: 'synthesis-unavailable' }); u.dispatchEvent(e); }, 0); }
    cancel() {}
    pause() {}
    resume() {}
  }
  Object.defineProperty(SpeechSynthesis.prototype, Symbol.toStringTag, { value: 'SpeechSynthesis', configurable: true });
  N.installHandlers(SpeechSynthesis.prototype, ['voiceschanged']);
  const synth = Object.create(SpeechSynthesis.prototype);
  hidden(g, 'SpeechSynthesis', SpeechSynthesis);
  hidden(g, 'SpeechSynthesisUtterance', SpeechSynthesisUtterance);
  Object.defineProperty(g, 'speechSynthesis', { get: N.named(function () { return synth; }, 'get speechSynthesis'), set: undefined, configurable: true, enumerable: true });

  // The legacy prefixed constructor Chromium keeps next to the standard one.
  if (g.RTCPeerConnection && !('webkitRTCPeerConnection' in g)) hidden(g, 'webkitRTCPeerConnection', g.RTCPeerConnection);

  // The legacy quota objects Chromium still has: players ask them how much
  // they may buffer (and private-mode checks how much there is).
  if (g.Navigator && N.storageEstimate && !('webkitTemporaryStorage' in g.Navigator.prototype)) {
    class DeprecatedStorageQuota {
      constructor() { throw new TypeError('Illegal constructor'); }
      queryUsageAndQuota(done, failed) {
        if (typeof done !== 'function') throw new TypeError("Failed to execute 'queryUsageAndQuota' on 'DeprecatedStorageQuota': parameter 1 is not of type 'Function'.");
        setTimeout(() => {
          let e;
          try { e = N.storageEstimate(); } catch (err) { if (typeof failed === 'function') failed(err); return; }
          done(e.usage || 0, e.quota || 0);
        }, 0);
      }
      requestQuota(bytes, done, failed) {
        this.queryUsageAndQuota((_, quota) => { if (typeof done === 'function') done(Math.min(Number(bytes) || 0, quota)); }, failed);
      }
    }
    for (const name of ['webkitTemporaryStorage', 'webkitPersistentStorage']) {
      const quota = Object.create(DeprecatedStorageQuota.prototype);
      Object.defineProperty(g.Navigator.prototype, name, { get: N.named(function () { return quota; }, 'get ' + name), set: undefined, configurable: true, enumerable: true });
    }
  }

  // ------------------------------------------- Navigator.prototype member order
  // Chromium's property order (Web IDL order of its Navigator mixins):
  // scripts fingerprint Object.getOwnPropertyNames(Navigator.prototype).
  const ORDER = ['maxTouchPoints', 'scheduling', 'userActivation', 'geolocation', 'ink', 'doNotTrack', 'mediaCapabilities', 'permissions', 'webkitTemporaryStorage', 'webkitPersistentStorage', 'windowControlsOverlay',
    'hardwareConcurrency', 'cookieEnabled', 'appCodeName', 'appName', 'appVersion', 'platform', 'product', 'productSub', 'userAgent', 'vendor', 'vendorSub', 'language', 'languages', 'onLine', 'webdriver',
    'plugins', 'mimeTypes', 'pdfViewerEnabled', 'connection', 'getGamepads', 'javaEnabled', 'sendBeacon', 'vibrate', 'mediaSession', 'constructor', 'cpuPerformance', 'bluetooth', 'clipboard', 'credentials',
    'keyboard', 'managed', 'mediaDevices', 'serviceWorker', 'virtualKeyboard', 'wakeLock', 'deviceMemory', 'userAgentData', 'locks', 'storage', 'gpu', 'login', 'devicePosture', 'hid', 'presentation',
    'serial', 'usb', 'xr', 'storageBuckets', 'canShare', 'share', 'clearAppBadge', 'getBattery', 'getUserMedia', 'requestMIDIAccess', 'requestMediaKeySystemAccess', 'setAppBadge', 'webkitGetUserMedia',
    'getInstalledRelatedApps', 'install', 'registerProtocolHandler', 'unregisterProtocolHandler'];
  const NP = g.Navigator && g.Navigator.prototype;
  if (NP) {
    const have = Object.getOwnPropertyNames(NP);
    const ordered = ORDER.filter((k) => have.includes(k)).concat(have.filter((k) => !ORDER.includes(k)));
    const descs = ordered.map((k) => [k, Object.getOwnPropertyDescriptor(NP, k)]);
    if (descs.every(([, d]) => d && d.configurable)) {
      for (const [k] of descs) delete NP[k];
      for (const [k, d] of descs) Object.defineProperty(NP, k, d);
    }
  }
})();
