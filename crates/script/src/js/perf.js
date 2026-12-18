// High Resolution Time / Performance Timeline / User Timing / Navigation
// Timing / Resource Timing / Paint Timing / requestIdleCallback.
(function () {
  'use strict';
  // Internal state keys shared by the realms of the agent (see agentSymbol).
  const agentSymbol = (name) => (globalThis.__rhNative && globalThis.__rhNative.agentSymbol) ? globalThis.__rhNative.agentSymbol(name) : Symbol(name);
  // The engine's own timers, bound now: internal tasks (port messages,
  // idle callbacks, observer deliveries, ...) must not go through a page's
  // replacement of these globals, which may wrap, delay or drop them.
  const { setTimeout, clearTimeout, setInterval, clearInterval, requestAnimationFrame, cancelAnimationFrame, queueMicrotask } = globalThis;
  const g = globalThis;
  const N = g.__rhNative;
  const define = (name, value) => Object.defineProperty(g, name, { value, writable: true, configurable: true });
  const hidden = (o, k, v) => Object.defineProperty(o, k, { value: v, writable: true, configurable: true });
  const tag = (C, name) => Object.defineProperty(C.prototype, Symbol.toStringTag, { value: name, configurable: true });
  const S = agentSymbol('perf.perf');
  const ILLEGAL = () => { throw new TypeError('Illegal constructor'); };
  const domError = (msg, name) => new g.DOMException(msg, name);
  const perf = g.performance;
  const nativeNow = perf.now.bind(perf);
  const origin = perf.timeOrigin;
  // Move the instance's own members onto Performance.prototype.
  for (const k of Object.getOwnPropertyNames(perf)) { try { delete perf[k]; } catch (e) {} }
  const entries = [];
  const observers = new Set();
  let nextId = 1;
  let navigationId = 1;

  class PerformanceEntry {
    constructor() { ILLEGAL(); }
    get name() { return this[S].name; }
    get entryType() { return this[S].entryType; }
    get startTime() { return this[S].startTime; }
    get duration() { return this[S].duration; }
    get id() { return this[S].id; }
    get navigationId() { return this[S].navigationId; }
    toJSON() { const o = {}; for (let p = Object.getPrototypeOf(this); p && p !== Object.prototype; p = Object.getPrototypeOf(p)) for (const k of Object.getOwnPropertyNames(p)) { const d = Object.getOwnPropertyDescriptor(p, k); if (d.get && !(k in o)) { const v = this[k]; if (typeof v !== 'function' && typeof v !== 'object' || v === null) o[k] = v; } } return o; }
  }
  tag(PerformanceEntry, 'PerformanceEntry');
  function entry(C, data) {
    const e = Object.create(C.prototype);
    hidden(e, S, Object.assign({ id: nextId++, navigationId, duration: 0 }, data));
    return e;
  }
  function record(e) {
    entries.push(e);
    for (const o of observers) {
      if (!o[S].types.has(e.entryType)) continue;
      if (e.entryType === 'event' && e.duration < o[S].threshold) continue;
      o[S].queue.push(e);
      if (!o[S].scheduled) { o[S].scheduled = true; setTimeout(() => deliver(o), 0); }
    }
  }
  function deliver(o) {
    o[S].scheduled = false;
    const list = o[S].queue;
    o[S].queue = [];
    if (!list.length) return;
    const l = Object.create(PerformanceObserverEntryList.prototype);
    hidden(l, S, list);
    try { o[S].callback.call(o, l, o, { droppedEntriesCount: 0 }); } catch (e) { console.error('Uncaught ' + (e && e.stack || e)); }
  }

  class PerformanceMark extends PerformanceEntry {
    constructor(name, options = {}) {
      super();
      void 0;
      throw new Error('unreachable');
    }
    get detail() { return this[S].detail; }
  }
  // Constructible PerformanceMark (super() above never runs).
  const PM = function PerformanceMark(name, options = {}) {
    if (!new.target) throw new TypeError("Failed to construct 'PerformanceMark': Please use the 'new' operator.");
    if (arguments.length < 1) throw new TypeError("Failed to construct 'PerformanceMark': 1 argument required, but only 0 present.");
    const start = options && options.startTime !== undefined ? +options.startTime : nativeNow();
    if (start < 0) throw new TypeError("Failed to construct 'PerformanceMark': 'startTime' cannot be negative.");
    const detail = options && options.detail !== undefined ? g.structuredClone(options.detail) : null;
    const e = Object.create(new.target.prototype);
    hidden(e, S, { id: nextId++, navigationId, name: String(name), entryType: 'mark', startTime: start, duration: 0, detail });
    return e;
  };
  PM.prototype = PerformanceMark.prototype;
  Object.defineProperty(PerformanceMark.prototype, 'constructor', { value: PM, writable: true, configurable: true });
  Object.setPrototypeOf(PM, PerformanceEntry);
  tag(PerformanceMark, 'PerformanceMark');
  class PerformanceMeasure extends PerformanceEntry { get detail() { return this[S].detail; } }
  tag(PerformanceMeasure, 'PerformanceMeasure');
  class PerformanceNavigationTimingBase extends PerformanceEntry {}
  void PerformanceNavigationTimingBase;
  const RT_FIELDS = ['initiatorType', 'deliveryType', 'nextHopProtocol', 'workerStart', 'redirectStart', 'redirectEnd', 'fetchStart', 'domainLookupStart', 'domainLookupEnd', 'connectStart', 'connectEnd', 'secureConnectionStart', 'requestStart', 'finalResponseHeadersStart', 'firstInterimResponseStart', 'responseStart', 'responseEnd', 'transferSize', 'encodedBodySize', 'decodedBodySize', 'responseStatus', 'renderBlockingStatus', 'contentType', 'contentEncoding'];
  class PerformanceResourceTiming extends PerformanceEntry {
    get serverTiming() { return Object.freeze([]); }
  }
  for (const k of RT_FIELDS) Object.defineProperty(PerformanceResourceTiming.prototype, k, { get: Object.getOwnPropertyDescriptor({ get [k]() { return this[S][k] ?? (typeof this[S].fetchStart === 'number' && /Start|End|Size|Status/.test(k) ? 0 : ''); } }, k).get, configurable: true, enumerable: true });
  tag(PerformanceResourceTiming, 'PerformanceResourceTiming');
  class PerformanceNavigationTiming extends PerformanceResourceTiming {}
  const NT_FIELDS = ['unloadEventStart', 'unloadEventEnd', 'domInteractive', 'domContentLoadedEventStart', 'domContentLoadedEventEnd', 'domComplete', 'loadEventStart', 'loadEventEnd', 'type', 'redirectCount', 'criticalCHRestart', 'activationStart', 'notRestoredReasons', 'confidence'];
  for (const k of NT_FIELDS) Object.defineProperty(PerformanceNavigationTiming.prototype, k, { get: Object.getOwnPropertyDescriptor({ get [k]() { return this[S][k] ?? (k === 'type' ? 'navigate' : k === 'notRestoredReasons' || k === 'confidence' ? null : 0); } }, k).get, configurable: true, enumerable: true });
  tag(PerformanceNavigationTiming, 'PerformanceNavigationTiming');
  class PerformanceTimingConfidence { constructor() { ILLEGAL(); } get randomizedTriggerRate() { return 0; } get value() { return 'high'; } toJSON() { return { randomizedTriggerRate: 0, value: 'high' }; } }
  tag(PerformanceTimingConfidence, 'PerformanceTimingConfidence');
  class PerformancePaintTiming extends PerformanceEntry {
    get paintTime() { return this[S].startTime; }
    get presentationTime() { return this[S].startTime; }
  }
  tag(PerformancePaintTiming, 'PerformancePaintTiming');
  class VisibilityStateEntry extends PerformanceEntry {}
  tag(VisibilityStateEntry, 'VisibilityStateEntry');


  // ------------------------------------------------------------ Event Timing
  // PerformanceEventTiming entries ('event', 'first-input'), performance
  // .eventCounts and performance.interactionCount for trusted input events.
  const EVENT_TYPES = ['auxclick', 'click', 'contextmenu', 'dblclick', 'mousedown', 'mouseenter', 'mouseleave', 'mouseout', 'mouseover', 'mouseup', 'pointerover', 'pointerenter', 'pointerdown', 'pointerup', 'pointercancel', 'pointerout', 'pointerleave', 'gotpointercapture', 'lostpointercapture', 'touchstart', 'touchend', 'touchcancel', 'keydown', 'keypress', 'keyup', 'beforeinput', 'input', 'compositionstart', 'compositionupdate', 'compositionend', 'dragstart', 'dragend', 'dragenter', 'dragleave', 'dragover', 'drop'];
  class PerformanceEventTiming extends PerformanceEntry {
    get processingStart() { return this[S].processingStart; }
    get processingEnd() { return this[S].processingEnd; }
    get cancelable() { return this[S].cancelable; }
    get target() { const t = this[S].target; return t && t.isConnected && t.getRootNode() === g.document ? t : null; }
    get targetSelector() { return this[S].targetSelector || ''; }
    get interactionId() { return this[S].interactionId; }
    toJSON() { return super.toJSON(); }
  }
  tag(PerformanceEventTiming, 'PerformanceEventTiming');
  class EventCounts {
    constructor() { ILLEGAL(); }
    get size() { return this[S].size; }
    entries() { return this[S].entries(); }
    keys() { return this[S].keys(); }
    values() { return this[S].values(); }
    forEach(callback, thisArg = undefined) {
      if (typeof callback !== 'function') throw new TypeError("Failed to execute 'forEach' on 'EventCounts': The callback provided as parameter 1 is not a function.");
      for (const [k, v] of this[S]) callback.call(thisArg, v, k, this);
    }
    get(key) { if (arguments.length < 1) throw new TypeError("Failed to execute 'get' on 'EventCounts': 1 argument required, but only 0 present."); return this[S].get(String(key)); }
    has(key) { if (arguments.length < 1) throw new TypeError("Failed to execute 'has' on 'EventCounts': 1 argument required, but only 0 present."); return this[S].has(String(key)); }
  }
  Object.defineProperty(EventCounts.prototype, Symbol.iterator, { value: EventCounts.prototype.entries, writable: true, configurable: true });
  tag(EventCounts, 'EventCounts');
  const eventCountMap = new Map(EVENT_TYPES.map((t) => [t, 0]));
  const eventCounts = Object.create(EventCounts.prototype);
  hidden(eventCounts, S, eventCountMap);
  const eventBuffer = [];
  let firstInputEntry = null;
  // Resolves the Event Timing entries still waiting for their frame (set by
  // the tracker below); called before the timeline or an observer reads them.
  let settleEvents = () => {};
  let nextInteractionId = 0;
  const round8 = (ms) => Math.round(ms / 8) * 8;

  // Legacy Navigation Timing (performance.timing / performance.navigation).
  const navTimes = { start: 0, interactive: 0, dclStart: 0, dclEnd: 0, complete: 0, loadStart: 0, loadEnd: 0 };
  class PerformanceTiming { constructor() { ILLEGAL(); } toJSON() { const o = {}; for (const k of TIMING_FIELDS) o[k] = this[k]; return o; } }
  const TIMING_FIELDS = ['navigationStart', 'unloadEventStart', 'unloadEventEnd', 'redirectStart', 'redirectEnd', 'fetchStart', 'domainLookupStart', 'domainLookupEnd', 'connectStart', 'connectEnd', 'secureConnectionStart', 'requestStart', 'responseStart', 'responseEnd', 'domLoading', 'domInteractive', 'domContentLoadedEventStart', 'domContentLoadedEventEnd', 'domComplete', 'loadEventStart', 'loadEventEnd'];
  const abs = (rel) => Math.round(origin + rel);
  for (const k of TIMING_FIELDS) {
    Object.defineProperty(PerformanceTiming.prototype, k, {
      get() {
        switch (k) {
          case 'unloadEventStart': case 'unloadEventEnd': case 'redirectStart': case 'redirectEnd': case 'secureConnectionStart': return 0;
          case 'domInteractive': return navTimes.interactive ? abs(navTimes.interactive) : 0;
          case 'domContentLoadedEventStart': return navTimes.dclStart ? abs(navTimes.dclStart) : 0;
          case 'domContentLoadedEventEnd': return navTimes.dclEnd ? abs(navTimes.dclEnd) : 0;
          case 'domComplete': return navTimes.complete ? abs(navTimes.complete) : 0;
          case 'loadEventStart': return navTimes.loadStart ? abs(navTimes.loadStart) : 0;
          case 'loadEventEnd': return navTimes.loadEnd ? abs(navTimes.loadEnd) : 0;
          default: return Math.round(origin);
        }
      }, configurable: true, enumerable: true,
    });
  }
  tag(PerformanceTiming, 'PerformanceTiming');
  class PerformanceNavigation { constructor() { ILLEGAL(); } get type() { return 0; } get redirectCount() { return 0; } toJSON() { return { type: 0, redirectCount: 0 }; } }
  for (const [k, v] of Object.entries({ TYPE_NAVIGATE: 0, TYPE_RELOAD: 1, TYPE_BACK_FORWARD: 2, TYPE_RESERVED: 255 })) { Object.defineProperty(PerformanceNavigation, k, { value: v, enumerable: true }); Object.defineProperty(PerformanceNavigation.prototype, k, { value: v, enumerable: true }); }
  tag(PerformanceNavigation, 'PerformanceNavigation');
  const timingObj = Object.create(PerformanceTiming.prototype);
  const navigationObj = Object.create(PerformanceNavigation.prototype);

  const navEntry = entry(PerformanceNavigationTiming, { name: document.URL, entryType: 'navigation', startTime: 0, initiatorType: 'navigation', deliveryType: '', nextHopProtocol: 'http/1.1', fetchStart: 0, requestStart: 0, responseStart: 0, responseEnd: 0, transferSize: 0, encodedBodySize: 0, decodedBodySize: 0, responseStatus: 200, type: 'navigate' });
  entries.push(navEntry);
  const mark = (k) => () => { navTimes[k] = nativeNow(); };
  document.addEventListener('readystatechange', () => {
    const t = nativeNow();
    if (document.readyState === 'interactive') { navTimes.interactive = t; navEntry[S].domInteractive = t; }
    if (document.readyState === 'complete') { navTimes.complete = t; navEntry[S].domComplete = t; }
  });
  document.addEventListener('DOMContentLoaded', () => { navTimes.dclStart = nativeNow(); navEntry[S].domContentLoadedEventStart = navTimes.dclStart; setTimeout(() => {}, 0); navTimes.dclEnd = navTimes.dclStart; navEntry[S].domContentLoadedEventEnd = navTimes.dclStart; }, { capture: true });
  g.addEventListener('load', () => {
    navTimes.loadStart = nativeNow();
    navEntry[S].loadEventStart = navTimes.loadStart;
    setTimeout(() => {
      navTimes.loadEnd = nativeNow();
      navEntry[S].loadEventEnd = navTimes.loadEnd;
      navEntry[S].duration = navTimes.loadEnd;
      // Paint timing: the first rendering after load.
      const fp = Math.min(navTimes.interactive || navTimes.loadStart, navTimes.loadStart);
      record(entry(PerformancePaintTiming, { name: 'first-paint', entryType: 'paint', startTime: fp }));
      record(entry(PerformancePaintTiming, { name: 'first-contentful-paint', entryType: 'paint', startTime: fp }));
    }, 0);
  }, { capture: true });
  void mark;
  entries.push(entry(VisibilityStateEntry, { name: 'visible', entryType: 'visibility-state', startTime: 0 }));

  // ---------------------------------------------------------- Performance
  const P = g.Performance;
  const pm = (name, fn) => hidden(P.prototype, name, fn);
  pm('now', function now() { return nativeNow(); });
  Object.defineProperty(P.prototype, 'timeOrigin', { get() { return origin; }, configurable: true, enumerable: true });
  Object.defineProperty(P.prototype, 'timing', { get() { return timingObj; }, configurable: true, enumerable: true });
  Object.defineProperty(P.prototype, 'navigation', { get() { return navigationObj; }, configurable: true, enumerable: true });
  Object.defineProperty(P.prototype, 'eventCounts', { get: N.branded(P, function () { return eventCounts; }, 'get', 'eventCounts'), configurable: true, enumerable: true });
  Object.defineProperty(P.prototype, 'interactionCount', { get: N.branded(P, function () { return interactionCount; }, 'get', 'interactionCount'), configurable: true, enumerable: true });
  let interactionCount = 0;
  pm('toJSON', function toJSON() { return { timeOrigin: origin, timing: timingObj.toJSON(), navigation: navigationObj.toJSON(), eventCounts: {} }; });
  // Resource entries live only in the (bounded) resource timing buffer;
  // `entries` holds the other types.
  const visible = () => entries.concat(resourceBuffer);
  pm('getEntries', function getEntries() { settleEvents(); return visible().sort((a, b) => a.startTime - b.startTime); });
  pm('getEntriesByType', function getEntriesByType(type) { settleEvents(); type = String(type); return type === 'resource' ? resourceBuffer.slice() : entries.filter((e) => e.entryType === type); });
  pm('getEntriesByName', function getEntriesByName(name, type) { settleEvents(); return visible().filter((e) => e.name === String(name) && (type === undefined || e.entryType === String(type))); });
  pm('mark', function mark(name, options) {
    if (TIMING_FIELDS.includes(String(name))) throw new SyntaxError(`Failed to execute 'mark' on 'Performance': '${name}' is part of the PerformanceTiming interface, and cannot be used as a mark name.`);
    const e = new PM(name, options);
    record(e);
    return e;
  });
  const markTime = (v, what) => {
    if (typeof v === 'number') { if (v < 0) throw new TypeError(`'${what}' cannot be negative.`); return v; }
    const s = String(v);
    for (let i = entries.length - 1; i >= 0; i--) if (entries[i].entryType === 'mark' && entries[i].name === s) return entries[i].startTime;
    if (TIMING_FIELDS.includes(s)) { const t = timingObj[s]; if (!t) throw domError(`Failed to execute 'measure' on 'Performance': '${s}' is empty: either the event hasn't happened yet, or it would provide cross-origin timing information.`, 'InvalidAccessError'); return t - origin; }
    throw new SyntaxError(`Failed to execute 'measure' on 'Performance': The mark '${s}' does not exist.`);
  };
  pm('measure', function measure(name, startOrOptions, endMark) {
    let start = 0, end = nativeNow(), detail = null;
    if (startOrOptions && typeof startOrOptions === 'object') {
      const o = startOrOptions;
      if (o.start !== undefined) start = markTime(o.start, 'start');
      if (o.end !== undefined) end = markTime(o.end, 'end');
      if (o.duration !== undefined) { if (o.end !== undefined) end = end; else end = start + +o.duration; if (o.start === undefined && o.end !== undefined) start = end - +o.duration; }
      if (o.detail !== undefined) detail = g.structuredClone(o.detail);
    } else {
      if (startOrOptions !== undefined) start = markTime(startOrOptions, 'start');
      if (endMark !== undefined) end = markTime(endMark, 'end');
    }
    const e = entry(PerformanceMeasure, { name: String(name), entryType: 'measure', startTime: start, duration: end - start, detail });
    record(e);
    return e;
  });
  const clear = (type) => function (name) { for (let i = entries.length - 1; i >= 0; i--) if (entries[i].entryType === type && (name === undefined || entries[i].name === String(name))) entries.splice(i, 1); };
  pm('clearMarks', clear('mark'));
  pm('clearMeasures', clear('measure'));
  let resourceBuffer = [];
  let bufferSize = 250;
  pm('clearResourceTimings', function clearResourceTimings() { resourceBuffer = []; if (rtImpl) rtImpl.wake(); });
  pm('setResourceTimingBufferSize', function setResourceTimingBufferSize(n) { bufferSize = n >>> 0; if (rtImpl) rtImpl.wake(); });
  pm('measureUserAgentSpecificMemory', function () { return Promise.resolve({ bytes: 0, breakdown: [] }); });
  N.installHandlers(P.prototype, ['resourcetimingbufferfull']);
  // Resource Timing entries are built by a lazy module (resource_timing.js)
  // the first time a fetch()/XHR finishes or the engine reports
  // subresources; `rtOn` turns false while nobody could see new entries.
  let rtImpl = null, rtOn = true;
  const rt = () => rtImpl || (rtImpl = loadResourceTiming());
  function loadResourceTiming() {
    const exports = Object.create(null);
    N.lazyInitializer('resourcetiming')({
      g, N, S, perf, nativeNow, entry, PerformanceResourceTiming, observers, deliver, setTimeout,
      buffer: () => resourceBuffer, size: () => bufferSize, setOn: (v) => { rtOn = v; },
    }, exports);
    return exports;
  }
  if (N.setResourceTimingHook && g.document) N.setResourceTimingHook((list) => rt().records(list));
  const nativeFetch = g.fetch;
  // Workers have no document: their URLs resolve against their location.
  const baseURL = () => (g.document ? g.document.baseURI : String(g.location && g.location.href));
  hidden(g, 'fetch', function fetch(input, init) {
    const start = nativeNow();
    let url;
    try { url = new URL(input instanceof g.Request ? input.url : String(input), baseURL()).href; } catch (e) { url = String(input); }
    const p = nativeFetch.call(this, input, init);
    p.then((r) => { if (rtOn) rt().fetched(url, start, r); }, () => { if (rtOn) rt().fetched(url, start, null); });
    return p;
  });
  if (g.XMLHttpRequest) {
    const nativeOpen = g.XMLHttpRequest.prototype.open, nativeSend = g.XMLHttpRequest.prototype.send;
    hidden(g.XMLHttpRequest.prototype, 'open', function open(method, url) { hidden(this, S, { url: (() => { try { return new URL(url, baseURL()).href; } catch (e) { return String(url); } })() }); return nativeOpen.apply(this, arguments); });
    hidden(g.XMLHttpRequest.prototype, 'send', function send() { const st = this[S]; if (st) { const start = nativeNow(); this.addEventListener('loadend', () => { if (rtOn) rt().xhrDone(st.url, start, this); }, { once: true }); } return nativeSend.apply(this, arguments); });
  }

  // ------------------------------------------------- PerformanceObserver
  const SUPPORTED = Object.freeze(['event', 'first-input', 'mark', 'measure', 'navigation', 'resource', 'paint', 'visibility-state']);
  const SUPPORTED_NO_WINDOW = Object.freeze(SUPPORTED.filter((t) => t !== 'event' && t !== 'first-input'));
  const supportedTypes = () => (g.document ? SUPPORTED : SUPPORTED_NO_WINDOW);
  class PerformanceObserverEntryList {
    constructor() { ILLEGAL(); }
    getEntries() { return this[S].slice(); }
    getEntriesByType(t) { return this[S].filter((e) => e.entryType === String(t)); }
    getEntriesByName(n, t) { return this[S].filter((e) => e.name === String(n) && (t === undefined || e.entryType === String(t))); }
  }
  tag(PerformanceObserverEntryList, 'PerformanceObserverEntryList');
  class PerformanceObserver {
    constructor(callback) {
      if (typeof callback !== 'function') throw new TypeError("Failed to construct 'PerformanceObserver': The callback provided as parameter 1 is not a function.");
      hidden(this, S, { callback, types: new Set(), queue: [], scheduled: false, threshold: 104 });
    }
    static get supportedEntryTypes() { return supportedTypes(); }
    observe(options = {}) {
      const types = options.entryTypes ? Array.from(options.entryTypes) : options.type !== undefined ? [options.type] : null;
      if (!types) throw new TypeError("Failed to execute 'observe' on 'PerformanceObserver': An observe() call must include either entryTypes or type arguments.");
      if (options.entryTypes && options.type !== undefined) throw new TypeError("Failed to execute 'observe' on 'PerformanceObserver': An observe() call must not include both entryTypes and type arguments.");
      const supported = [];
      for (const t of types) {
        const type = String(t);
        if (supportedTypes().includes(type)) supported.push(type);
      }
      if (!supported.length) return;
      if (supported.includes('event') || supported.includes('first-input')) settleEvents();
      if (options.entryTypes) { this[S].types.clear(); this[S].threshold = 104; }
      for (const t of supported) this[S].types.add(t);
      if (options.durationThreshold !== undefined && !options.entryTypes) {
        const d = Number(options.durationThreshold);
        if (d !== d) throw new TypeError("Failed to execute 'observe' on 'PerformanceObserver': Failed to read the 'durationThreshold' property from 'PerformanceObserverInit': The provided double value is non-finite.");
        this[S].threshold = Math.max(16, Math.min(d, 1e15));
      }
      observers.add(this);
      if (rtImpl && this[S].types.has('resource')) rtImpl.wake();
      if (options.buffered && options.type !== undefined) {
        const bt = String(options.type);
        const buffered = bt === 'resource' ? resourceBuffer.slice() : bt === 'event' ? eventBuffer.filter((e) => e.duration >= this[S].threshold) : entries.filter((e) => e.entryType === bt);
        if (buffered.length) { this[S].queue.push(...buffered); if (!this[S].scheduled) { this[S].scheduled = true; setTimeout(() => deliver(this), 0); } }
      }
    }
    disconnect() { observers.delete(this); this[S].queue = []; }
    takeRecords() { const q = this[S].queue; this[S].queue = []; return q; }
  }
  tag(PerformanceObserver, 'PerformanceObserver');


  // Event Timing tracker: window listeners on the timed event types. A
  // trusted event's timing entry is finished on the next frame (or a short
  // timeout without frames); pointerdown entries wait for the matching
  // pointerup or pointercancel, which decides their interactionId.
  if (g.document) {
    const pending = [];          // entries awaiting a frame
    const downs = new Map();     // pointerId -> pointerdown state
    const keyIds = new Map();    // key code -> interactionId
    let lastKeyId = 0, lastPointerId = 0, flushScheduled = false, firstTaken = false;
    const finalize = (st) => {
      st.entry[S].processingEnd = Math.max(nativeNow(), st.entry[S].processingStart);
    };
    const wantsEvents = () => { for (const o of observers) if (o[S].types.has('event') || o[S].types.has('first-input')) return true; return false; };
    const emit = (st) => {
      const e = st.entry;
      const d = e[S];
      d.duration = Math.max(0, round8(st.end - d.startTime));
      // 'event' entries are buffered (at most 150, default threshold) and
      // offered to observers whose durationThreshold they meet.
      if (d.duration >= 104) { if (eventBuffer.length >= 150) eventBuffer.shift(); eventBuffer.push(e); }
      for (const o of observers) {
        if (!o[S].types.has('event') || d.duration < o[S].threshold) continue;
        o[S].queue.push(e);
        if (!o[S].scheduled) { o[S].scheduled = true; setTimeout(() => deliver(o), 0); }
      }
      if (st.first && !firstInputEntry) {
        const f = entry(PerformanceEventTiming, { name: d.name, entryType: 'first-input', startTime: d.startTime, duration: d.duration, processingStart: d.processingStart, processingEnd: d.processingEnd, cancelable: d.cancelable, target: d.target, interactionId: d.interactionId });
        firstInputEntry = f;
        record(f);
      }
    };
    const flush = () => {
      flushScheduled = false;
      const end = nativeNow();
      const keep = [];
      for (const st of pending) {
        if (st.end === undefined) st.end = end;
        if (st.waiting) keep.push(st); else emit(st);
      }
      pending.length = 0;
      pending.push(...keep);
      if (keep.length) schedule();
    };
    // Without an observer nothing is scheduled: the entries wait in `pending`
    // and are settled when the timeline, an observer or the buffer is read.
    const settle = () => {
      if (!pending.length) return;
      const now = nativeNow();
      const keep = [];
      for (const st of pending) {
        const d = st.entry[S];
        if (!d.processingEnd) d.processingEnd = d.processingStart;
        if (st.waiting && now - d.startTime > 3000) { downs.forEach((v, k) => { if (v === st) downs.delete(k); }); st.entry[S].interactionId = 0; st.waiting = false; if (st.first) { st.first = false; firstTaken = false; } }
        if (st.end === undefined) st.end = d.processingEnd;
        if (st.waiting) keep.push(st); else emit(st);
      }
      pending.length = 0;
      pending.push(...keep);
    };
    settleEvents = settle;
    const schedule = () => {
      if (flushScheduled || !wantsEvents()) return;
      flushScheduled = true;
      let done = false;
      const run = () => { if (!done) { done = true; flush(); } };
      requestAnimationFrame(run);
      setTimeout(run, 250);
    };
    const resolvePointer = (pst, id) => {
      pst.entry[S].interactionId = id;
      pst.waiting = false;
      if (pst.first && id === 0) { pst.first = false; firstTaken = false; }
      schedule();
    };
    // A selector path to an element: "BODY > DIV:nth-child(2)", or "TAG#id".
    const selectorOf = (el) => {
      if (!el || el.nodeType !== 1 || !el.isConnected || el.getRootNode() !== g.document) return '';
      const parts = [];
      for (let n = el; n && n.nodeType === 1; n = n.parentElement) {
        const tag = n.localName.toUpperCase();
        if (n.id) { parts.unshift(tag + '#' + g.CSS.escape(n.id)); break; }
        if (n === g.document.documentElement) { parts.unshift(tag); break; }
        const idx = Array.prototype.indexOf.call(n.parentElement ? n.parentElement.children : [n], n) + 1;
        parts.unshift(tag + ':nth-child(' + idx + ')');
        if (tag === 'BODY') break;
      }
      return parts.join(' > ');
    };
    const timeStampOf = (e) => (typeof e.timeStamp === 'number' ? e.timeStamp : nativeNow());
    const onEvent = (e) => {
      if (!e.isTrusted) return;
      const type = e.type;
      eventCountMap.set(type, (eventCountMap.get(type) || 0) + 1);
      const path = e.composedPath();
      const target = path.length && path[0] && path[0].nodeType === 1 ? path[0] : e.target;
      const start = Math.min(timeStampOf(e), nativeNow());
      const d0 = { name: type, entryType: 'event', startTime: start, processingStart: nativeNow(), processingEnd: 0, cancelable: e.cancelable, target, targetSelector: selectorOf(target), interactionId: 0 };
      const ent = entry(PerformanceEventTiming, d0);
      const d = ent[S];
      const st = { entry: ent, end: undefined, waiting: false, first: false };
      // interaction ids
      switch (type) {
        case 'keydown': {
          if (e.isComposing || e.keyCode === 229) break;
          if (!e.repeat || !keyIds.has(e.code)) { keyIds.set(e.code, ++nextInteractionId); interactionCount++; }
          lastKeyId = keyIds.get(e.code);
          d.interactionId = lastKeyId;
          break;
        }
        case 'keypress': d.interactionId = lastKeyId; break;
        case 'keyup': { d.interactionId = keyIds.get(e.code) || 0; keyIds.delete(e.code); break; }
        case 'pointerdown': {
          const prev = downs.get(e.pointerId);
          if (prev) resolvePointer(prev, 0);
          st.waiting = true;
          downs.set(e.pointerId, st);
          // A pointerdown never followed by pointerup/pointercancel is released.
          if (wantsEvents()) setTimeout(() => { if (downs.get(e.pointerId) === st) { downs.delete(e.pointerId); resolvePointer(st, 0); } }, 3000);
          break;
        }
        case 'pointerup': {
          const dn = downs.get(e.pointerId);
          downs.delete(e.pointerId);
          if (dn) { const id = ++nextInteractionId; interactionCount++; lastPointerId = id; d.interactionId = id; resolvePointer(dn, id); }
          else lastPointerId = 0;
          break;
        }
        case 'pointercancel': { const dn = downs.get(e.pointerId); downs.delete(e.pointerId); if (dn) { resolvePointer(dn, 0); } lastPointerId = 0; break; }
        case 'click': case 'auxclick': case 'contextmenu': d.interactionId = lastPointerId; break;
        default: break;
      }
      // first-input candidates
      if (!firstTaken && !firstInputEntry && (type === 'keydown' || type === 'pointerdown' || type === 'mousedown' || type === 'click')) { st.first = true; firstTaken = true; }
      pending.push(st);
      // processingEnd: after the last listener (bubble-phase listener on
      // window), or the next task if propagation is stopped.
      const stopFinalize = () => { if (!d.processingEnd) finalize(st); };
      st.finish = stopFinalize;
      endHandlers.set(e, st);
      if (wantsEvents()) {
        setTimeout(() => { endHandlers.delete(e); stopFinalize(); }, 0);
        schedule();
      } else if (pending.length > 64) settle();
    };
    const endHandlers = new WeakMap();
    const onEventEnd = (e) => { const st = endHandlers.get(e); if (st) { endHandlers.delete(e); st.finish(); } };
    for (const t of EVENT_TYPES) {
      if (t.startsWith('touch')) continue;
      g.addEventListener(t, onEvent, { capture: true, passive: true });
      g.addEventListener(t, onEventEnd, { capture: false, passive: true });
    }
  }

  // -------------------------------------------------- requestIdleCallback
  class IdleDeadline {
    constructor() { ILLEGAL(); }
    get didTimeout() { return this[S].didTimeout; }
    timeRemaining() { const st = this[S]; return Math.max(0, st.deadline - st.now()); }
  }
  tag(IdleDeadline, 'IdleDeadline');
  const idle = new Map();
  let idleId = 0;
  hidden(g, 'requestIdleCallback', function requestIdleCallback(cb, options) {
    if (typeof cb !== 'function') throw new TypeError("Failed to execute 'requestIdleCallback' on 'Window': The callback provided as parameter 1 is not a function.");
    const id = ++idleId;
    const timeout = options && options.timeout > 0 ? +options.timeout : 0;
    const start = nativeNow();
    // Idle periods: after pending work, ~1 frame later.
    const t = setTimeout(() => {
      if (!idle.has(id)) return;
      idle.delete(id);
      const d = Object.create(IdleDeadline.prototype);
      // (The deadline's own global's clock: another realm's timeRemaining
      // measures it against this time origin.)
      hidden(d, S, { didTimeout: timeout > 0 && nativeNow() - start >= timeout, deadline: nativeNow() + 49, now: nativeNow });
      cb(d);
    }, 1);
    idle.set(id, t);
    return id;
  });
  hidden(g, 'cancelIdleCallback', function cancelIdleCallback(id) { const t = idle.get(id); if (t !== undefined) { clearTimeout(t); idle.delete(id); } });

  define('PerformanceEntry', PerformanceEntry);
  define('PerformanceMark', PM);
  define('PerformanceMeasure', PerformanceMeasure);
  define('PerformanceResourceTiming', PerformanceResourceTiming);
  define('PerformanceNavigationTiming', PerformanceNavigationTiming);
  define('PerformanceTimingConfidence', PerformanceTimingConfidence);
  define('PerformancePaintTiming', PerformancePaintTiming);
  define('VisibilityStateEntry', VisibilityStateEntry);
  define('PerformanceTiming', PerformanceTiming);
  define('PerformanceNavigation', PerformanceNavigation);
  define('PerformanceObserver', PerformanceObserver);
  if (g.document) { define('PerformanceEventTiming', PerformanceEventTiming); define('EventCounts', EventCounts); }
  define('PerformanceObserverEntryList', PerformanceObserverEntryList);
  define('IdleDeadline', IdleDeadline);
})();
