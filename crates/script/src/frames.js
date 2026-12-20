// Nested browsing contexts as seen from one realm: WindowProxy objects for
// other frames (`parent`, `top`, `frames[i]`, `iframe.contentWindow`,
// `event.source`), cross-realm `postMessage` with structured cloning.
// Evaluated once per realm; `post(targetId, data, targetOrigin)` and
// `info(id, what, index)` are natives implemented by the engine.
(function (post, info, bridgeNamespace, encodeBlob, decodeBlob, encodeBytes, decodeBytes) {
  'use strict';
  if (typeof bridgeNamespace !== 'string' || !bridgeNamespace) throw new TypeError('Missing frame bridge namespace');
  const SELF = info(-1, 'self', 0);
  const shareWindows = info(SELF, 'sharedEnabled', 0);
  const ids = new WeakMap();
  // Structured cloning creates own data properties; its internal buffers
  // and destination objects must not invoke inherited setters.
  const defineData = Object.defineProperty;
  const put = (o, k, value) => defineData(o, k, { __proto__: null, value, writable: true, enumerable: true, configurable: true });
  const append = (a, value) => put(a, a.length, value);
  // ECMAScript globals a same-origin frame's WindowProxy exposes (served
  // from this realm, see windowFor).
  const BUILTINS = new Set(['JSON', 'Math', 'Reflect', 'Atomics', 'Intl', 'Object', 'Function', 'Array', 'String', 'Number', 'Boolean',
    'Symbol', 'BigInt', 'Date', 'RegExp', 'Error', 'TypeError', 'RangeError', 'SyntaxError', 'ReferenceError', 'EvalError', 'URIError',
    'AggregateError', 'Map', 'Set', 'WeakMap', 'WeakSet', 'WeakRef', 'FinalizationRegistry', 'Promise', 'Proxy', 'ArrayBuffer',
    'SharedArrayBuffer', 'DataView', 'Int8Array', 'Uint8Array', 'Uint8ClampedArray', 'Int16Array', 'Uint16Array', 'Int32Array',
    'Uint32Array', 'Float32Array', 'Float64Array', 'BigInt64Array', 'BigUint64Array', 'parseInt', 'parseFloat', 'isNaN', 'isFinite',
    'encodeURI', 'encodeURIComponent', 'decodeURI', 'decodeURIComponent', 'escape', 'unescape', 'NaN', 'Infinity', 'undefined',
    'Iterator']);
  const objectToString = Object.prototype.toString;
  const sameOrigin = (id) => info(id, 'document', 0) !== null;

  function cloneError(what) {
    const msg = "Failed to execute 'postMessage': " + what + ' could not be cloned.';
    return typeof DOMException === 'function' ? new DOMException(msg, 'DataCloneError') : new TypeError(msg);
  }

  const bufferLength = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, 'byteLength').get;
  const bufferDetached = Object.getOwnPropertyDescriptor(ArrayBuffer.prototype, 'detached').get;
  const transferBuffer = ArrayBuffer.prototype.transfer;
  function transferList(value) {
    if (value == null) return [];
    const sequence = typeof value === 'object' && !(Symbol.iterator in value) ? value.transfer : value;
    if (sequence === undefined) return [];
    if (sequence === null || typeof sequence[Symbol.iterator] !== 'function') throw new TypeError('Expected a transfer sequence');
    const entries = Array.from(sequence);
    if (new Set(entries).size !== entries.length) throw cloneError('Duplicate transferable');
    for (const entry of entries) {
      if (codec.isPort(entry) || codec.offscreen.has(entry)) continue;
      if (codec.transferables.some((t) => t.is(entry))) continue;
      try { bufferLength.call(entry); } catch (_) { throw cloneError('Non-transferable object'); }
    }
    return entries;
  }

  // ---- structured clone (serialize to a JSON string, rebuild in the target realm)
  // `ports` (optional): a Map from transferred MessagePorts to their index
  // in the transfer list; those ports may appear in the value and are
  // rebuilt from deserialize's `ports` array. Other ports cannot be cloned.
  // `windows` (scripting calls into another same-origin realm only, never
  // postMessage/structuredClone): WindowProxies cross by reference as
  // { t: 'win', f: frame id } instead of failing with DataCloneError.
  const HOLE = { t: 'h' };
  function serialize(value, ports, offscreen, windows, transferred) {
    const pendingCanvases = [];
    const seen = new Map();
    let next = 0;
    function enc(v) {
      switch (typeof v) {
        case 'undefined': return { t: 'u' };
        case 'boolean': case 'string': return v;
        case 'number':
          if (Number.isFinite(v) && !Object.is(v, -0)) return v;
          return { t: 'n', v: String(Object.is(v, -0) ? '-0' : v) };
        case 'bigint': return { t: 'b', v: v.toString() };
        case 'symbol': throw cloneError('Symbol()');
        case 'function': throw cloneError(String(v).slice(0, 40));
      }
      if (v === null) return null;
      if (windows && (v === g || ids.has(v))) {
        const f = v === g ? SELF : ids.get(v);
        return { t: 'win', f: f < 0 ? SELF : f };
      }
      if (ids.has(v)) throw cloneError('#<Window>');
      if (seen.has(v)) return { t: 'ref', id: seen.get(v) };
      const id = next++;
      seen.set(v, id);
      if (transferred && transferred.has(v)) return { t: 'pl', id, k: 'xfer', v: transferred.get(v) };
      if (codec.offscreen.has(v)) {
        if (!offscreen || !offscreen.has(v)) throw cloneError('OffscreenCanvas without transfer');
        const record = { t: 'canvas', id };
        append(pendingCanvases, [v, record]);
        return record;
      }
      if (codec.cryptoKey) {
        const key = codec.cryptoKey.encode(v);
        if (key !== null) return { t: 'ck', id, v: key };
      }
      // Serializable platform objects of other modules (ImageBitmap,
      // ImageData): { kind, ... } records.
      for (const p of codec.platform) {
        const r = p.encode(v);
        if (r !== null) return { t: 'pl', id, k: p.kind, v: r };
      }
      const blob = encodeBlob(v);
      if (blob !== null) return { t: 'blob', id, v: blob };
      const tag = Object.prototype.toString.call(v).slice(8, -1);
      switch (tag) {
        case 'Array': {
          // Holes stay holes; other own enumerable properties are copied too.
          const length = v.length;
          const items = new Array(length);
          let present = 0;
          for (let i = 0; i < length; i++) {
            if (Object.prototype.hasOwnProperty.call(v, i)) { put(items, i, enc(v[i])); present++; } else put(items, i, HOLE);
          }
          const keys = Object.keys(v);
          if (keys.length === present) return { t: 'a', id, v: items, l: length };
          const extra = [];
          for (const k of keys) if (String(k >>> 0) !== k || (k >>> 0) >= length) append(extra, [k, enc(v[k])]);
          return { t: 'a', id, v: items, l: length, p: extra };
        }
        case 'Date': return { t: 'd', id, v: v.getTime() };
        case 'RegExp': return { t: 'r', id, s: v.source, f: v.flags };
        case 'Boolean': case 'Number': case 'String': case 'BigInt': return { t: 'w', id, k: tag, v: enc(v.valueOf()) };
        case 'Map': { const e = []; v.forEach((val, key) => append(e, [enc(key), enc(val)])); return { t: 'm', id, v: e }; }
        case 'Set': { const e = []; v.forEach((val) => append(e, enc(val))); return { t: 's', id, v: e }; }
        case 'ArrayBuffer': {
          if (bufferDetached.call(v)) throw cloneError('ArrayBuffer');
          return { t: 'ab', id, s: encodeBytes(v) };
        }
        case 'Error': {
          const record = { t: 'e', id, n: String(v.name) };
          const own = (k) => Object.prototype.hasOwnProperty.call(v, k);
          const desc = Object.getOwnPropertyDescriptor(v, 'message');
          if (desc && 'value' in desc) record.m = String(desc.value);
          if (own('cause')) { const c = Object.getOwnPropertyDescriptor(v, 'cause'); if (c && 'value' in c) record.c = enc(c.value); }
          return record;
        }
        case 'DOMException': return { t: 'e', id, n: String(v.name), m: String(v.message), dom: 1 };
      }
      if (typeof ArrayBuffer === 'function' && ArrayBuffer.isView && ArrayBuffer.isView(v)) {
        const buffer = v.buffer;
        try {
          bufferLength.call(buffer);
        } catch (_) {
          const bytes = new Uint8Array(buffer, v.byteOffset, v.byteLength);
          return { t: 'ta', id, k: tag, v: Array.from(bytes) };
        }
        return { t: 'ta', id, k: tag, b: enc(buffer), o: v.byteOffset, l: tag === 'DataView' ? v.byteLength : v.length };
      }
      if (codec.isPort(v)) {
        if (!ports || !ports.has(v)) throw cloneError(tag);
        return { t: 'port', id, i: ports.get(v) };
      }
      if (typeof Node === 'function' && v instanceof Node) throw cloneError(tag);
      if (codec.transferables.some((t) => t.is(v))) throw cloneError(tag);
      if ((typeof EventTarget === 'function' && v instanceof EventTarget) || (typeof Event === 'function' && v instanceof Event) || (typeof MessageChannel === 'function' && v instanceof MessageChannel)) throw cloneError(tag);
      const props = [];
      for (const k of Object.keys(v)) append(props, [k, enc(v[k])]);
      return { t: 'o', id, v: props };
    }
    const encoded = enc(value);
    // Snapshot after visiting the full graph: a later getter may resize the canvas.
    for (const [canvas, record] of pendingCanvases) record.size = codec.canvasSize(canvas);
    return JSON.stringify(encoded);
  }

  function deserialize(text, ports, remote = false, windows = false) {
    const objs = new Map();
    function dec(x) {
      if (x === null || typeof x !== 'object') return x;
      if (remote) {
        // A renderer can forge the clone wire format. Accept data records
        // and indices into the independently delivered port list. No
        // platform factories, other transfer handles, constructors
        // selected by name or array sizes independent of the wire payload.
        switch (x.t) {
          case 'a':
            if (!Array.isArray(x.v) || x.l !== x.v.length) throw cloneError('Array');
            break;
          case 'ab':
            if (!Array.isArray(x.v) && typeof x.s !== 'string') throw cloneError('ArrayBuffer');
            break;
          case 'o': case 'm': case 's':
            if (!Array.isArray(x.v)) throw cloneError('Collection');
            break;
          case 'port':
            if (!ports || !Number.isInteger(x.i) || x.i < 0 || x.i >= ports.length) throw cloneError('MessagePort');
            break;
          case 'u': case 'n': case 'b': case 'ref': case 'd': case 'w': break;
          default: throw cloneError('Unsupported cross-process value');
        }
      }
      let out;
      switch (x.t) {
        case 'u': return undefined;
        case 'n': return x.v === '-0' ? -0 : Number(x.v);
        case 'b': return BigInt(x.v);
        case 'ref': return objs.get(x.id);
        case 'port': out = ports ? ports[x.i] : undefined; break;
        case 'win': return windows ? windowFor(x.f) ?? undefined : undefined;
        case 'canvas': out = codec.receiveCanvas(x.size); break;
        case 'a':
          out = new Array(x.l || 0); objs.set(x.id, out);
          x.v.forEach((e, i) => { if (!(e && e.t === 'h')) put(out, i, dec(e)); });
          if (x.p) for (const [k, e] of x.p) put(out, k, dec(e));
          return out;
        case 'd': out = new Date(x.v); break;
        case 'r': out = new RegExp(x.s, x.f); break;
        case 'w': out = Object(dec(x.v)); break;
        case 'm': out = new Map(); objs.set(x.id, out); for (const [k, v] of x.v) out.set(dec(k), dec(v)); return out;
        case 's': out = new Set(); objs.set(x.id, out); for (const v of x.v) out.add(dec(v)); return out;
        case 'blob': out = decodeBlob(x.v[0], x.v[1], x.v[2], x.v[3]); break;
        case 'ab': out = typeof x.s === 'string' ? decodeBytes(x.s) : new Uint8Array(x.v).buffer; break;
        case 'ck': out = codec.cryptoKey ? codec.cryptoKey.decode(x.v) : undefined; break;
        case 'pl': { const p = codec.platform.find((q) => q.kind === x.k); out = p ? p.decode(x.v) : undefined; break; }
        case 'ta': {
          const C = globalThis[x.k] || Uint8Array;
          const buf = x.b === undefined ? new Uint8Array(x.v).buffer : dec(x.b);
          out = x.k === 'DataView' ? new DataView(buf, x.o, x.l) : new C(buf, x.o, x.l);
          break;
        }
        case 'e': {
          if (x.dom && typeof DOMException === 'function') { out = new DOMException(x.m, x.n); break; }
          const C = globalThis[x.n];
          const Kind = typeof C === 'function' && (C.prototype instanceof Error || C === Error) ? C : Error;
          out = x.m === undefined ? new Kind() : new Kind(x.m);
          objs.set(x.id, out);
          if ('c' in x) Object.defineProperty(out, 'cause', { value: dec(x.c), writable: true, configurable: true, enumerable: false });
          return out;
        }
        case 'o':
          out = {}; objs.set(x.id, out);
          for (const [k, v] of x.v) put(out, k, dec(v));
          return out;
        default: return undefined;
      }
      objs.set(x.id, out);
      return out;
    }
    return dec(JSON.parse(text));
  }

  // ---- WindowProxy for another frame
  // The properties of a cross-origin Window (HTML §7.2.3.3); any other
  // access throws a SecurityError.
  const CROSS_ORIGIN_WINDOW_KEYS = new Set(['window', 'self', 'location', 'close', 'closed', 'focus', 'blur', 'frames', 'length', 'top', 'opener', 'parent', 'postMessage']);
  function crossOriginError(key) {
    const name = typeof key === 'symbol' ? key.toString() : String(key);
    const msg = "Blocked a frame from accessing a cross-origin frame (property '" + name + "').";
    return typeof DOMException === 'function' ? new DOMException(msg, 'SecurityError') : new TypeError(msg);
  }
  function targetOriginOf(arg) {
    if (arg && typeof arg === 'object') return arg.targetOrigin === undefined ? '/' : String(arg.targetOrigin);
    return arg === undefined ? '/' : String(arg);
  }

  function windowMessageTransfer(options, transfer) {
    const list = transfer === undefined ? options?.transfer : transfer;
    if (list === null) throw new TypeError('Expected a transfer sequence');
    return list;
  }

  // postMessage to frame `id` from this realm (through the engine: the
  // message is cloned into the target realm, ports are bridged).
  function postToFrame(id, message, targetOrigin, transfer) {
    const origin = targetOriginOf(targetOrigin);
    const options = targetOrigin && typeof targetOrigin === 'object' ? targetOrigin : undefined;
    const list = windowMessageTransfer(options, transfer);
    const packet = pack(message, list);
    if (packet.ports.length) sendPacket(id, '', packet, origin);
    else post(id, JSON.stringify({ t: 'msg', d: packet.d, ports: [] }), origin);
  }

  function windowFor(id) {
    if (id === undefined || id === null || id < 0) return null;
    if (id === SELF) return globalThis;
    let p = info(id, 'cachedProxy', 0);
    if (p) return p;
    const documentBinding = info(id, 'watchProxyDocument', 0);
    // Keep the proxy stable as the active document changes. The currently
    // shared window is available only while its origin is accessible.
    let lastShared = shareWindows ? info(id, 'shared', documentBinding) || undefined : undefined;
    function sharedWindow() {
      if (!shareWindows) return undefined;
      const current = info(id, 'shared', documentBinding);
      if (current) lastShared = current;
      else if (!info(id, 'closed', 0)) lastShared = undefined;
      return lastShared;
    }
    const location = {
      get href() {
        if (!sameOrigin(id)) throw new DOMException('Cannot read a cross-origin Location', 'SecurityError');
        return info(id, 'href', 0);
      },
      set href(v) { info(id, 'navigate', String(v)); },
      assign(v) { info(id, 'navigate', String(v)); },
      replace(v) { info(id, 'navigate', String(v)); },
      reload() {
        const href = location.href;
        // Reloading the initial blank document must leave its iframe's
        // pending attribute navigation alone.
        const current = href.split('#', 1)[0];
        if (href && current !== 'about:blank') {
          info(id, current.split('?', 1)[0] === 'about:srcdoc' ? 'reload' : 'navigate', href);
        }
      },
      toString() { return this.href; },
    };
    function navigationResult() {
      // The navigating document cannot observe a reload or navigation
      // promise settle after a cross-document commit.
      return { committed: new Promise(() => {}), finished: new Promise(() => {}) };
    }
    const navigation = {
      reload() {
        location.reload();
        return navigationResult();
      },
      navigate(url) {
        if (!sameOrigin(id)) throw new DOMException('Cannot navigate through a cross-origin Navigation', 'SecurityError');
        location.assign(url);
        return navigationResult();
      },
    };
    function updateHistory(replace, args) {
      if (!sameOrigin(id)) throw new DOMException('Cannot access a cross-origin History', 'SecurityError');
      info(id, 'history', replace, serialize(args));
    }
    const history = {
      pushState(...args) { updateHistory(false, args); },
      replaceState(...args) { updateHistory(true, args); },
    };
    for (const key of ['protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin']) {
      const descriptor = { enumerable: true, get() { return new URL(location.href)[key]; } };
      if (key !== 'origin') descriptor.set = function (value) {
        const url = new URL(location.href);
        url[key] = value;
        location.href = url.href;
      };
      Object.defineProperty(location, key, descriptor);
    }
    const target = {
      postMessage(message, targetOrigin, transfer) { postToFrame(id, message, targetOrigin, transfer); },
      focus() {}, blur() {}, close() { info(id, 'close', 0); },
      get screenX() { const live = sharedWindow(); return live ? live.screenX : sameOrigin(id) ? foreignValue(id, 'screenX') : 0; },
      get screenY() { const live = sharedWindow(); return live ? live.screenY : sameOrigin(id) ? foreignValue(id, 'screenY') : 0; },
      addEventListener(...args) { return sharedWindow()?.addEventListener(...args); },
      removeEventListener(...args) { return sharedWindow()?.removeEventListener(...args); },
      dispatchEvent(event) { return sharedWindow()?.dispatchEvent(event) ?? true; },
      get window() { return p; },
      get self() { return p; },
      get frames() { return p; },
      get parent() { return windowFor(info(id, 'parent', 0)); },
      get top() { return windowFor(info(id, 'top', 0)); },
      get opener() {
        const live = sharedWindow();
        if (live) {
          const value = live.opener;
          return value !== null && typeof value === 'object' ? info(id, 'observeWindow', value) : value;
        }
        const o = info(id, 'opener', 0);
        return o < 0 ? null : windowFor(o);
      },
      get length() { return info(id, 'length', 0); },
      get closed() { return info(id, 'closed', 0); },
      get location() { return sharedWindow()?.location ?? location; },
      get document() {
        const doc = documentBinding ? info(id, 'proxyDocument', documentBinding) : info(id, 'document', 0);
        // A document of another origin (an opaque one included) is not exposed.
        if (doc === null && info(id, 'crossOrigin', 0)) throw new DOMException('Blocked a frame from accessing a cross-origin frame.', 'SecurityError');
        return doc;
      },
      // Same-origin frames: style queries of the frame's document.
      getComputedStyle(el, pseudo) { return (sharedWindow() || g).getComputedStyle(el, pseudo); },
      // Same-origin frames: the frame document's selection.
      getSelection() { const d = info(id, 'document', 0); return d ? d.getSelection() : null; },
      set location(v) { info(id, 'navigate', String(v)); },
    };
    Object.defineProperty(target, Symbol.toStringTag, { value: 'Window' });
    const local = new Set();
    let abortSignal;
    p = new Proxy(target, {
      get(t, key) {
        // (A discarded context keeps answering as the last document did.)
        if (!CROSS_ORIGIN_WINDOW_KEYS.has(key) && !sameOrigin(id) && !info(id, 'closed', 0)) {
          if (key === 'then' || key === Symbol.toStringTag || key === Symbol.hasInstance || key === Symbol.isConcatSpreadable) return undefined;
          if (!(typeof key === 'string' && key !== '' && String(Number(key) >>> 0) === key)) {
            // Named frames (`parent.frames['name']`) are not cross-origin properties
            // either, but an existing named child stays reachable below.
            if (typeof key === 'symbol' || info(id, 'named', key) < 0) throw crossOriginError(key);
          }
        }
        if (typeof key === 'string' && key !== '' && String(Number(key) >>> 0) === key) {
          const child = info(id, 'child', Number(key));
          return child < 0 ? undefined : windowFor(child);
        }
        if (Object.prototype.hasOwnProperty.call(t, key)) return t[key];
        const shared = sharedWindow();
        if (shared) {
          if (key === 'globalThis') return p;
          const value = Reflect.get(shared, key, shared);
          // A named child can come from the foreign Window's own lookup.
          // Return the same WindowProxy as indexed access in this realm.
          return value !== null && typeof value === 'object' ? info(id, 'observeWindow', value) : value;
        }
        // A same-origin frame's window is a Window: this realm's interface
        // stands in for the frame's (see below), so code that checks
        // `frame.contentWindow.constructor` sees Window, not Object.
        if (key === 'constructor' && typeof g.Window === 'function' && sameOrigin(id)) return g.Window;
        if (key in t) return t[key];
        // A same-origin frame's own globals (JSON, Array, ...): the frame
        // runs in another realm, so this realm's pristine built-ins stand
        // in for them (scripts take JSON / Array from a fresh about:blank
        // iframe to avoid a page's patched ones).
        if (BUILTINS.has(key) && sameOrigin(id)) return g[key];
        // Interface objects (DOMException, Element, Event, ...): a
        // same-origin frame's nodes are reflected in this realm with this
        // realm's prototypes, so this realm's interfaces stand in for the
        // frame's (`frame.contentWindow.DOMException`, `instanceof`).
        if (typeof key === 'string' && /^[A-Z]/.test(key) && typeof g[key] === 'function' && sameOrigin(id)) {
          // The signal is wrapped locally, but its timeout belongs to the
          // frame that supplied the interface.
          if (key === 'AbortSignal') {
            abortSignal = info(id, 'abortSignal', abortSignal);
            return abortSignal;
          }
          return g[key];
        }
        if (typeof key === 'string' && key !== '') {
          // Named access to a child frame (`parent.frames['name']`).
          const child = info(id, 'named', key);
          if (child >= 0) return windowFor(child);
          if (sameOrigin(id)) {
            if (key === 'frameElement') return info(id, 'frameElement', 0);
            if (key === 'navigation') return navigation;
            if (key === 'history') return history;
            // DOM interfaces: the frame's nodes are reached through this
            // realm's wrappers (and its prototypes), so its interface
            // objects are this realm's (`new frame.contentWindow.MouseEvent`
            // makes an event that dispatches into the frame).
            if (/^[A-Z]/.test(key) && typeof g[key] === 'function' && key !== 'Function') return g[key];
            return foreignValue(id, key);
          }
        }
        return undefined;
      },
      getPrototypeOf(t) {
        const shared = sharedWindow();
        if (shared) return Object.getPrototypeOf(shared);
        return typeof g.Window === 'function' && sameOrigin(id) ? g.Window.prototype : Object.getPrototypeOf(t);
      },
      has(t, key) {
        if (key in t) return true;
        const shared = sharedWindow();
        if (shared) return key in shared;
        return typeof key === 'string' && sameOrigin(id) && !!info(id, 'has', key);
      },
      set(t, key, v) {
        if (key === 'location') { info(id, 'navigate', String(v)); return true; }
        const shared = sharedWindow();
        if (shared && !info(id, 'closed', 0)) return Reflect.set(shared, key, v, shared);
        if (!sameOrigin(id)) throw new DOMException('Cannot write a cross-origin Window property', 'SecurityError');
        if (typeof key !== 'string') return false;
        // Primitives cross into the frame's realm, where its setters run.
        // Objects, functions and nodes cannot cross without losing their
        // identity (or at all): they stay on this realm's window object.
        if (v === null || (typeof v !== 'object' && typeof v !== 'function')) {
          if (local.delete(key)) delete t[key];
          return !!info(id, 'set', key, serialize(v));
        }
        if (!(key in t) || local.has(key)) { local.add(key); t[key] = v; return true; }
        return Reflect.set(t, key, v);
      },
    });
    ids.set(p, id);
    info(id, 'cacheProxy', p, target, documentBinding);
    return p;
  }

  // ---- scripting a same-origin frame's realm (the engine runs these
  // requests synchronously there; values cross as structured clones,
  // nodes as this realm's wrappers of the frame's nodes)
  const FN = '\u0000function';
  const foreignFns = new Map();
  function foreignValue(id, key) {
    const r = info(id, 'global', key);
    if (r === FN) {
      const cacheKey = id + ':' + key;
      let f = foreignFns.get(cacheKey);
      if (!f) {
        f = function (...args) { return fromForeign(info(id, 'call', key, serialize(args, undefined, undefined, true))); };
        foreignFns.set(cacheKey, f);
      }
      return f;
    }
    return fromForeign(r);
  }
  function fromForeign(r) {
    if (typeof r === 'string') { try { return deserialize(r, undefined, false, true); } catch (e) { return undefined; } }
    return r;
  }
  // In the frame: `foreignGet(name)` / `foreignCall(name, args)` answer a
  // node (as is), the function marker, or a serialized clone.
  function toForeign(v) {
    if (typeof v === 'function') return [];
    if (typeof Node === 'function' && v instanceof Node) return v;
    if (typeof g.Range === 'function' && v instanceof g.Range) return v;
    try { return serialize(v, undefined, undefined, true); } catch (e) { return undefined; }
  }
  const setProperty = Reflect.set;
  function foreignSet(name, value) { return setProperty(g, name, deserialize(value)); }
  function foreignHas(name) { return name in g; }
  function foreignGet(name) { return toForeign(g[name]); }
  function foreignCall(name, args) {
    const f = g[name];
    if (typeof f !== 'function') throw new TypeError(name + ' is not a function');
    return toForeign(f.apply(g, deserialize(args, undefined, false, true)));
  }
  function foreignHistory(replace, args) {
    const history = g.history;
    const method = replace ? history.replaceState : history.pushState;
    Reflect.apply(method, history, deserialize(args));
  }
  // Re-create an event from another realm and dispatch it at `node`.
  function foreignDispatch(node, iface, type, init) {
    const C = typeof g[iface] === 'function' && /Event$/.test(iface) ? g[iface] : Event;
    let opts = {};
    try { opts = JSON.parse(init); } catch (e) {}
    let ev;
    try { ev = new C(type, opts); } catch (e) { ev = new Event(type, opts); }
    return node.dispatchEvent(ev);
  }
  // The init dictionary of an event (its own members), as JSON.
  const INIT_KEYS = ['bubbles', 'cancelable', 'composed', 'detail', 'key', 'code', 'keyCode', 'which', 'charCode', 'location', 'repeat',
    'isComposing', 'ctrlKey', 'shiftKey', 'altKey', 'metaKey', 'clientX', 'clientY', 'screenX', 'screenY', 'movementX', 'movementY',
    'button', 'buttons', 'deltaX', 'deltaY', 'deltaZ', 'deltaMode', 'data', 'inputType', 'pointerId', 'pointerType', 'isPrimary',
    'width', 'height', 'pressure', 'tiltX', 'tiltY', 'twist', 'animationName', 'elapsedTime', 'pseudoElement', 'propertyName',
    'oldURL', 'newURL', 'persisted', 'state', 'newState', 'oldState'];
  function eventInit(ev) {
    const o = {};
    for (const k of INIT_KEYS) {
      let v;
      try { v = ev[k]; } catch (e) { continue; }
      if (v === undefined || typeof v === 'function' || (typeof v === 'object' && v !== null)) continue;
      o[k] = v;
    }
    if (ev.detail !== null && typeof ev.detail === 'object') { try { o.detail = JSON.parse(JSON.stringify(ev.detail)); } catch (e) {} }
    let iface = 'Event';
    try { iface = ev.constructor && ev.constructor.name || Object.prototype.toString.call(ev).slice(8, -1); } catch (e) {}
    return [iface, JSON.stringify(o)];
  }

  // ---- this window's frame accessors
  const g = globalThis;
  const own = {
    parent: () => windowFor(info(SELF, 'parent', 0)),
    top: () => windowFor(info(SELF, 'top', 0)),
    length: () => info(SELF, 'length', 0),
  };
  const replaceableOwn = (name, get) => defineData(g, name, {
    get,
    set(value) {
      const receiver = this === null || this === undefined ? g : this;
      if (receiver !== g) throw new TypeError('Illegal invocation');
      defineData(receiver, name, { __proto__: null, value, writable: true, enumerable: true, configurable: true });
    },
    configurable: true, enumerable: true,
  });
  replaceableOwn('parent', own.parent);
  // top is not [Replaceable]; the old shared loop incorrectly gave it a setter.
  Object.defineProperty(g, 'top', { get: own.top, set: undefined, configurable: true, enumerable: true });
  // Own-frame named access is handled by Window's named properties
  // object (webidl.js), using the live document instead of stale own
  // getters installed as a side effect of reading frames or length.
  const framesDesc = Object.getOwnPropertyDescriptor(g, 'frames');
  if (!framesDesc || framesDesc.configurable) {
    replaceableOwn('frames', () => g);
  }
  replaceableOwn('length', own.length);
  // Test automation: the frame id of the popup that is the top-level
  // context of `w`, or -1.
  defineData(g, '__rhAuxRoot', { __proto__: null, value(w) {
    const t = w.top;
    const id = t === g ? SELF : ids.get(t);
    return id !== undefined && id >= 0 && info(id, 'isAux', 0) ? id : -1;
  }, writable: true, enumerable: false, configurable: true });
  // An auxiliary browsing context (a popup opened by window.open) is its
  // own top-level context: it reports its opener and can close itself.
  if (info(SELF, 'isAux', 0)) {
    const closeSelf = { close() { info(SELF, 'close', 0); } }.close;
    defineData(g, 'close', { __proto__: null, value: closeSelf, writable: true, enumerable: true, configurable: true });
    defineData(g, 'closed', { get() { return info(SELF, 'closed', 0); }, set: undefined, configurable: true, enumerable: true });
    defineData(g, 'name', {
      get() { return info(SELF, 'name', 0) ?? ''; },
      set(value) { info(SELF, 'setName', String(value)); },
      configurable: true, enumerable: true,
    });
    defineData(g, 'opener', {
      get() { const o = info(SELF, 'opener', 0); return o < 0 ? null : windowFor(o); },
      set(value) {
        if (value === null) info(SELF, 'disown', 0);
        defineData(g, 'opener', { __proto__: null, value, writable: true, enumerable: true, configurable: true });
      },
      configurable: true, enumerable: true,
    });
  }
  for (let i = 0; i < 16; i++) {
    Object.defineProperty(g, String(i), {
      get() { const c = info(SELF, 'child', i); return c < 0 ? undefined : windowFor(c); },
      configurable: true,
    });
  }

  // The serializer, for the worker message routing (messaging.js,
  // worker.js; removed from the global after startup).
  function pack(value, transfer, sourcePort) {
    const list = transferList(transfer);
    if (sourcePort !== undefined && list.includes(sourcePort)) throw cloneError('Source MessagePort');
    const ports = list.filter(codec.isPort);
    const index = ports.length ? new Map(ports.map((port, i) => [port, i])) : null;
    // Transferable platform objects (streams) run their transfer steps first.
    let transferred = null;
    for (const item of list) {
      const t = codec.transferables.find((x) => x.is(item));
      if (t) (transferred = transferred || new Map()).set(item, t.take(item));
    }
    const d = serialize(value, index, list.length ? new Set(list) : null, false, transferred);
    // Payload getters may throw or detach an entry while serializing the graph.
    for (const item of list) {
      if (transferred && transferred.has(item)) continue;
      if (codec.offscreen.has(item)) codec.checkCanvasTransfer(item);
      else if (codec.isPort(item) ? codec.portDetached(item) : bufferDetached.call(item)) {
        throw cloneError('Detached transferable');
      }
    }
    for (const item of list) {
      if (transferred && transferred.has(item)) continue;
      if (codec.offscreen.has(item)) codec.detachCanvas(item);
      else if (!codec.isPort(item)) transferBuffer.call(item);
    }
    return { d, ports: ports.length ? ports.map(codec.movePort) : ports };
  }
  const codec = { serialize, deserialize, pack, windowMessageTransfer, offscreen: new WeakSet(), isPort: () => false, platform: [], transferables: [] };
  Object.defineProperty(g, '__rhClone', { value: codec, configurable: true });
  // (Geometry objects register their serialization in prelude.js.)

  // structuredClone with the same algorithm as postMessage.
  Object.defineProperty(g, 'structuredClone', {
    value: function structuredClone(value, options = {}) {
      // Called on another window of this agent (a same-origin frame's):
      // the clone belongs to that window's realm.
      if (this !== undefined && this !== null && this !== g && objectToString.call(this) === '[object Window]' && typeof this.structuredClone === 'function') {
        return Reflect.apply(this.structuredClone, this, arguments);
      }
      const packet = pack(value, options == null ? undefined : options.transfer);
      return deserialize(packet.d, packet.ports);
    },
    writable: true, configurable: true,
  });

  // ---- MessagePorts transferred to another frame. An empty target denotes
  // a Window message. The clone follows the first newline. Local messages
  // keep their sending header; for isolated frames the browser replaces it
  // with a delivery header and allocates receiver-local names (ports.rs).
  const bridges = new Map();
  let nextBridge = 0;
  // A WindowProxy survives navigation. The old port does not. Reclaim
  // stale bridges in batches, including when a peer vanished without close().
  // The browser revokes the underlying route immediately at detach time.
  let sweepAt = 32;
  function sweep(count) {
    if (!count || (bridges.size < sweepAt && bridges.size + count <= 1024)) return;
    for (const [key, b] of bridges) {
      if (info(b.frame, 'closed', 0) || b.nav !== info(b.frame, 'portNavigation', 0)) {
        bridges.delete(key);
        codec.disconnectPort(b.port);
      }
    }
    sweepAt = bridges.size + 32;
  }
  function sendPacket(frame, target, packet, origin) {
    sweep(packet.ports.length);
    let line = '@s' + target;
    for (const port of packet.ports) {
      const key = 'l' + bridgeNamespace + ':' + nextBridge++;
      attach(port, key, frame);
      line += ',' + key;
    }
    post(frame, line + '\n' + packet.d, origin);
  }

  function attach(port, key, frame) {
    bridges.set(key, { port, frame, nav: info(frame, 'portNavigation', 0) });
    codec.forwardPort(port, packet => {
      if (bridges.has(key)) sendPacket(frame, key, packet, '*');
    }, () => {
      if (bridges.delete(key)) post(frame, '@s' + key + '\n', '*');
    });
  }

  function receivePacket(text, origin, source, remote) {
    if (!text.startsWith(remote ? '@d' : '@s')) return;
    const end = text.indexOf('\n');
    if (end < 2) return;
    const keys = text.slice(2, end).split(','), target = keys.shift();
    const bridge = target ? bridges.get(target) : null;
    if (target && (!bridge || bridge.frame !== source)) return;
    const d = text.slice(end + 1);
    if (!d) {
      if (bridge && !keys.length) {
        bridges.delete(target);
        codec.disconnectPort(bridge.port);
      }
      return;
    }
    if (!bridge && !keys.length) return;
    if (remote && keys.length > 32) return;
    sweep(keys.length);
    if (remote && keys.length && bridges.size + keys.length > 1024) return;
    if (new Set(keys).size !== keys.length) return;
    for (const key of keys) {
      if (bridges.has(key) || !(remote ? /^r[1-9][0-9]{0,19}$/ : /^l[1-9][0-9]{0,19}:[0-9]{1,20}$/).test(key)) return;
    }
    const pairs = keys.map(() => codec.newChannel());
    const ports = pairs.map(pair => pair.port1);
    let value, data = d;
    try {
      if (!bridge || remote) value = deserialize(d, ports, remote);
      // A packet may subsequently cross a local frame or worker bridge.
      // Rebuild the graph from the restricted decoder's result before
      // letting any local consumer see it, including a port not yet started.
      if (remote && bridge) data = serialize(value, new Map(ports.map((p, i) => [p, i])));
    } catch (e) { return; }
    for (let i = 0; i < keys.length; ++i) attach(pairs[i].port2, keys[i], source);
    if (bridge) codec.enqueuePeer(bridge.port, { d: data, ports });
    else g.dispatchEvent(new MessageEvent('message', { data: value, origin, source: windowFor(source), ports }));
  }

  function deliver(text, origin, source, remote) {
    if (text.startsWith('@')) return receivePacket(text, origin, source, remote);
    let env;
    try { env = JSON.parse(text); } catch (e) { return; }
    if (!env || env.t !== 'msg' || typeof env.d !== 'string' ||
        !Array.isArray(env.ports) || env.ports.length !== 0) return;
    let value;
    try { value = deserialize(env.d, [], remote); } catch (e) { if (remote) return; value = null; }
    const ev = new MessageEvent('message', { data: value, origin, source: windowFor(source), ports: [] });
    g.dispatchEvent(ev);
  }

  return { serialize, deserialize, windowFor, deliver, postToFrame, foreignGet, foreignSet, foreignHas, foreignCall, foreignHistory, foreignDispatch, eventInit,
    registerWindow(proxy) { ids.set(proxy, -1); } };
})
