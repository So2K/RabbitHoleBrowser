// Cross-context messaging: window.postMessage (as a task, with structured
// cloning and transferable ports), MessageChannel / MessagePort,
// BroadcastChannel, dedicated and shared workers (each in its own realm,
// see workers.rs / worker.js), Worklet.
(function () {
  'use strict';
  const { Promise } = globalThis; // the built-in one: pages (Zone.js) replace the global
  // The engine's own timers, bound now: internal tasks (port messages,
  // idle callbacks, observer deliveries, ...) must not go through a page's
  // replacement of these globals, which may wrap, delay or drop them.
  const { setTimeout, clearTimeout, setInterval, clearInterval, requestAnimationFrame, cancelAnimationFrame, queueMicrotask } = globalThis;
  const g = globalThis;
  const N = g.__rhNative;
  const define = (name, value) => Object.defineProperty(g, name, { value, writable: true, configurable: true });
  const hidden = (o, k, v) => Object.defineProperty(o, k, { value: v, writable: true, configurable: true });
  const tag = (C, name) => Object.defineProperty(C.prototype, Symbol.toStringTag, { value: name, configurable: true });
  const S = Symbol('messaging');
  const C = g.__rhClone;
  if (g.__rhStreams && g.__rhStreams.installTransfer) g.__rhStreams.installTransfer(C);
  const knownPorts = new WeakSet();
  const ILLEGAL = () => { throw new TypeError('Illegal constructor'); };
  const domError = (msg, name) => new g.DOMException(msg, name);
  // Message, close and broadcast deliveries are host tasks: they keep
  // their own queue position, do not take the nesting level of a timer
  // chain (so they are not clamped to 4 ms) and clearTimeout ids cannot
  // reach them.
  const task = (f) => N.deferTask(f, 0);
  const origin = () => g.location.origin;

  function cloneWithPorts(data, transfer) {
    const packet = C.pack(data, transfer);
    return { data: C.deserialize(packet.d, packet.ports), ports: packet.ports };
  }

  // --------------------------------------------------------------- ports
  class MessagePort extends g.EventTarget {
    constructor() { super(); ILLEGAL(); }
    postMessage(message, transfer) {
      const closed = this[S].closed;
      const packet = C.pack(message, transfer, this);
      if (!closed) enqueuePeer(this, packet);
    }
    start() { startPort(this); }
    close() { disconnectPort(this); }
  }
  function disconnectPort(port) {
    const st = port[S], peer = st.entangled;
    st.closed = st.detached = true;
    st.entangled = null;
    if (peer) {
      peer[S].entangled = null;
      if (peer[S].onClose) flush(peer);
    }
  }
  C.disconnectPort = disconnectPort;
  const startPort = (port) => { port[S].started = true; flush(port); };
  tag(MessagePort, 'MessagePort');
  N.installHandlers(MessagePort.prototype, ['message', 'messageerror']);
  // Setting onmessage implicitly starts the port.
  const onmsg = Object.getOwnPropertyDescriptor(MessagePort.prototype, 'onmessage');
  Object.defineProperty(MessagePort.prototype, 'onmessage', { get: onmsg.get, set(v) { onmsg.set.call(this, v); startPort(this); }, configurable: true, enumerable: true });
  function newPort() { const p = Object.create(MessagePort.prototype); knownPorts.add(p); hidden(p, S, { entangled: null, queue: [], started: false, closed: false, scheduled: false }); return p; }
  C.isPort = value => knownPorts.has(value);
  C.portDetached = port => !!port[S].detached;
  C.movePort = port => {
    const old = port[S], copy = newPort(), state = copy[S];
    state.entangled = old.entangled;
    if (state.entangled) state.entangled[S].entangled = copy;
    state.queue = old.queue;
    state.closed = old.closed;
    old.queue = [];
    old.entangled = null;
    old.closed = old.detached = true;
    return copy;
  };
  function enqueuePeer(port, packet) {
    const target = port[S].entangled;
    if (!target) return;
    target[S].queue.push(packet);
    if (target[S].started) flush(target);
  }
  // A realm bridge relays the serialized graph unchanged. Only the receiving
  // event materializes its objects; event.ports lists MessagePorts exclusively.
  C.enqueuePeer = enqueuePeer;
  C.forwardPort = (port, forward, onClose) => {
    if (onClose) port[S].onClose = onClose;
    port[S].forward = forward;
    port[S].started = true;
    flush(port);
  };
  function flush(port) {
    const st = port[S];
    if (st.scheduled) return;
    if (!st.queue.length) {
      // Finish forwarding messages queued before close(), even if the
      // endpoint moved to another document before the first task ran.
      if (!st.entangled && st.onClose) {
        const close = st.onClose;
        st.onClose = null;
        task(close);
      }
      return;
    }
    st.scheduled = true;
    // One task per message: microtasks queued by a handler (promise
    // reactions installing the next handler) run before the next message.
    task(() => {
      st.scheduled = false;
      if (!st.queue.length || !st.started) return;
      const packet = st.queue.shift();
      if (st.forward) st.forward(packet);
      else {
        let data;
        try { data = C.deserialize(packet.d, packet.ports); }
        catch (_) { port.dispatchEvent(new g.MessageEvent('messageerror')); flush(port); return; }
        port.dispatchEvent(N.trustEvent(new g.MessageEvent('message', { data, ports: packet.ports, origin: '' })));
      }
      flush(port);
    });
  }
  class MessageChannel {
    constructor() {
      const a = newPort(), b = newPort();
      a[S].entangled = b; b[S].entangled = a;
      hidden(this, S, { a, b });
    }
    get port1() { return this[S].a; }
    get port2() { return this[S].b; }
  }
  C.newChannel = () => new MessageChannel();
  tag(MessageChannel, 'MessageChannel');
  define('MessagePort', MessagePort);
  define('MessageChannel', MessageChannel);

  // ------------------------------------------------------- window.postMessage
  hidden(g, 'postMessage', function postMessage(message, targetOrigin, transfer) {
    // Called by another realm of this agent (a same-origin frame)?
    const foreign = N.incumbentWindow() !== g;
    const options = targetOrigin && typeof targetOrigin === 'object' ? targetOrigin : undefined;
    if (options) targetOrigin = options.targetOrigin;
    targetOrigin = targetOrigin === undefined ? '/' : String(targetOrigin);
    const list = C.windowMessageTransfer(options, transfer);
    if (targetOrigin !== '*' && targetOrigin !== '/') {
      let u;
      try { u = new URL(targetOrigin); } catch (e) { throw domError(`Failed to execute 'postMessage' on 'Window': Invalid target origin '${targetOrigin}' in a call to 'postMessage'.`, 'SyntaxError'); }
      if (!foreign && u.origin !== origin()) return;
    }
    if (foreign) {
      // Posted from the calling realm, like through its WindowProxy of
      // this window; a clone failure is this window's DOMException.
      try {
        return N.postFromIncumbent(message, targetOrigin, list);
      } catch (e) {
        if (e && e.name === 'DataCloneError' && !(e instanceof g.DOMException)) throw domError(e.message, 'DataCloneError');
        throw e;
      }
    }
    const { data, ports } = cloneWithPorts(message, list);
    task(() => g.dispatchEvent(N.trustEvent(new g.MessageEvent('message', { data, origin: origin(), source: g, ports }))));
  });

  // ------------------------------------------------------- BroadcastChannel
  const channels = new Set();
  // Deliver a broadcast (a serialized message) to this realm's channels of
  // that name, in creation order, each as its own task.
  function broadcastLocal(name, d, sender) {
    for (const c of channels) {
      if (c === sender || c[S].closed || c[S].name !== name) continue;
      task(() => {
        if (c[S].closed) return;
        let data, failed = false;
        try { data = C.deserialize(d, []); } catch (e) { failed = true; }
        if (failed) { c.dispatchEvent(new g.MessageEvent('messageerror', { origin: origin() })); return; }
        const event = N.trustEvent(new g.MessageEvent('message', { data, origin: origin() }));
        // MessageEventInit defaults undefined to null. The broadcast
        // algorithm initializes data with the deserialized value itself.
        if (data === undefined) Object.defineProperty(event, 'data', { value: data, configurable: true, enumerable: true });
        c.dispatchEvent(event);
      });
    }
  }
  // Relay a broadcast to the other realms: dedicated workers created here
  // (except the one it came from) and, when `up`, this worker's owner.
  function broadcastRelay(name, d, fromId, up) {
    const info = N.workerInfo();
    // A worker that has called close() sends nothing.
    if (info && info.closing) return;
    // Aliases of one shared worker (one object per connection) count once.
    const fromKey = fromId === null ? null : (workerObjects.get(fromId) || {})[S]?.key;
    const sent = new Set();
    for (const [id, w] of workerObjects) {
      const st = w[S];
      if (id === fromId || st.terminated) continue;
      if (st.key !== undefined) {
        if (st.key === fromKey || sent.has(st.key)) continue;
        sent.add(st.key);
      } else if (!(w instanceof Worker)) continue;
      send(id, { t: 'bc', name, d });
    }
    if (up && info) N.workerPost(JSON.stringify({ t: 'bc', name, d }));
  }
  // From a child worker: deliver here, then on to the others.
  C.broadcastFromChild = (id, m) => { broadcastLocal(m.name, m.d, null); broadcastRelay(m.name, m.d, id, true); };
  // From this worker's owner: deliver here and to the children.
  C.broadcastFromOwner = (m) => { broadcastLocal(m.name, m.d, null); broadcastRelay(m.name, m.d, null, false); };
  class BroadcastChannel extends g.EventTarget {
    constructor(name) {
      super();
      if (arguments.length < 1) throw new TypeError("Failed to construct 'BroadcastChannel': 1 argument required, but only 0 present.");
      hidden(this, S, { name: String(name), closed: false });
      channels.add(this);
    }
    get name() { return this[S].name; }
    postMessage(message) {
      if (arguments.length < 1) throw new TypeError("Failed to execute 'postMessage' on 'BroadcastChannel': 1 argument required, but only 0 present.");
      if (this[S].closed) throw domError("Failed to execute 'postMessage' on 'BroadcastChannel': Channel is closed", 'InvalidStateError');
      const name = this[S].name;
      const { d } = C.pack(message);
      broadcastLocal(name, d, this);
      // Other agents: this realm's dedicated workers and, from a worker,
      // its owner (and through it the owner's other workers).
      broadcastRelay(name, d, null, true);
    }
    close() { this[S].closed = true; channels.delete(this); }
  }
  tag(BroadcastChannel, 'BroadcastChannel');
  N.installHandlers(BroadcastChannel.prototype, ['message', 'messageerror']);
  define('BroadcastChannel', BroadcastChannel);

  // ---------------------------------------------------------------- workers
  // Each worker runs in its own realm (see workers.rs): messages are
  // structured clones serialized to JSON; MessagePorts are bridged by id.
  const workerObjects = new Map();
  const workerBridges = new Map();
  let nextWorkerBridge = 0;
  const send = (id, msg) => N.workerSend(id, JSON.stringify(msg));
  function bridgeTo(id, port, b) {
    workerBridges.set(b, port);
    C.forwardPort(port, packet => send(id, { t: 'port', b, ...workerPacket(id, packet) }));
  }
  function workerPacket(id, packet) {
    const ports = packet.ports.map(port => {
      const b = 'o' + nextWorkerBridge++;
      bridgeTo(id, port, b);
      return b;
    });
    return { d: packet.d, ports };
  }
  function incomingWorkerPorts(id, bridges) {
    return (bridges || []).map((b) => {
      const ch = new MessageChannel();
      bridgeTo(id, ch.port2, b);
      return ch.port1;
    });
  }
  function baseURL() { return (g.document && g.document.baseURI) || g.location.href; }
  N.registerProto('__worker_deliver', function deliver(id, text) {
    let m;
    try { m = JSON.parse(text); } catch (e) { return; }
    if (m.t === 'port') {
      const p = workerBridges.get(m.b);
      if (p) {
        const ports = incomingWorkerPorts(id, m.ports);
        C.enqueuePeer(p, { d: m.d, ports });
      }
      return;
    }
    if (m.t === 'bc') { C.broadcastFromChild(id, m); return; }
    const w = workerObjects.get(id);
    if (!w || w[S].terminated) return;
    if (m.t === 'error') {
      // A worker that failed to load (fetch, MIME type, parse, link) gets a
      // plain event; an exception thrown by running it is an ErrorEvent.
      const ev = m.plain ? new g.Event('error') : new g.ErrorEvent('error', { message: m.message, filename: m.filename, cancelable: true });
      w.dispatchEvent(N.trustEvent(ev));
      return;
    }
    if (m.t === 'msg') {
      let data;
      const ports = incomingWorkerPorts(id, m.ports);
      try { data = C.deserialize(m.d, ports); } catch (e) { w.dispatchEvent(new g.MessageEvent('messageerror', {})); return; }
      w.dispatchEvent(N.trustEvent(new g.MessageEvent('message', { data, ports })));
    }
  });
  // WorkerOptions (and SharedWorkerOptions): a dictionary, with its
  // enumerations checked.
  function workerOptions(options, iface, shared) {
    if (options !== undefined && options !== null && typeof options !== 'object' && typeof options !== 'function') {
      throw new TypeError(`Failed to construct '${iface}': The provided value is not of type '${shared ? 'SharedWorkerOptions' : 'WorkerOptions'}'.`);
    }
    options = options || {};
    const name = options.name === undefined ? '' : String(options.name);
    const type = options.type === undefined ? 'classic' : String(options.type);
    if (type !== 'classic' && type !== 'module') throw new TypeError(`Failed to construct '${iface}': The provided value '${type}' is not a valid enum value of type WorkerType.`);
    const credentials = options.credentials === undefined ? 'same-origin' : String(options.credentials);
    if (credentials !== 'omit' && credentials !== 'same-origin' && credentials !== 'include') throw new TypeError(`Failed to construct '${iface}': The provided value '${credentials}' is not a valid enum value of type RequestCredentials.`);
    const extendedLifetime = shared ? !!options.extendedLifetime : false;
    return { name, type, credentials, extendedLifetime };
  }
  class Worker extends g.EventTarget {
    constructor(url, options) {
      super();
      if (arguments.length < 1) throw new TypeError("Failed to construct 'Worker': 1 argument required, but only 0 present.");
      const urlString = String(url);
      const o = workerOptions(options, 'Worker', false);
      let u;
      try { u = new URL(urlString, baseURL()); } catch (e) { throw domError(`Failed to construct 'Worker': The URL '${url}' is invalid.`, 'SyntaxError'); }
      const id = N.workerStart(u.href, o.name, null, o.type === 'module');
      hidden(this, S, { id, terminated: false });
      workerObjects.set(id, this);
    }
    postMessage(message, transfer) {
      const st = this[S];
      if (st.terminated) return;
      send(st.id, { t: 'msg', ...workerPacket(st.id, C.pack(message, transfer)) });
    }
    terminate() {
      const st = this[S];
      if (st.terminated) return;
      st.terminated = true;
      workerObjects.delete(st.id);
      N.workerTerminate(st.id);
    }
  }
  // (The options are optional: the interface object's length is 1.)
  Object.defineProperty(Worker, 'length', { value: 1, configurable: true });
  tag(Worker, 'Worker');
  N.installHandlers(Worker.prototype, ['message', 'messageerror', 'error']);
  define('Worker', Worker);
  class SharedWorker extends g.EventTarget {
    constructor(url, options) {
      super();
      if (arguments.length < 1) throw new TypeError("Failed to construct 'SharedWorker': 1 argument required, but only 0 present.");
      const urlString = String(url);
      // (DOMString or SharedWorkerOptions): an object is the dictionary,
      // anything else is the name.
      if (options !== undefined && options !== null && typeof options !== 'object' && typeof options !== 'function') options = { name: String(options) };
      const o = workerOptions(options, 'SharedWorker', true);
      let u;
      try { u = new URL(urlString, baseURL()).href; } catch (e) { throw domError(`Failed to construct 'SharedWorker': The URL '${url}' is invalid.`, 'SyntaxError'); }
      const key = u + '\n' + o.name + '\u0001' + [o.type, o.credentials, o.extendedLifetime].join(',');
      const id = N.workerStart(u, o.name, key, o.type === 'module');
      const ch = new MessageChannel();
      hidden(this, S, { port: ch.port1, id, terminated: false, key });
      workerObjects.set(id, this);
      const b = 'o' + nextWorkerBridge++;
      bridgeTo(id, ch.port2, b);
      send(id, { t: 'connect', b });
    }
    get port() { return this[S].port; }
  }
  Object.defineProperty(SharedWorker, 'length', { value: 1, configurable: true });
  tag(SharedWorker, 'SharedWorker');
  N.installHandlers(SharedWorker.prototype, ['error']);
  define('SharedWorker', SharedWorker);

  // Worklets (CSS paint / audio): module graphs are fetched (with the
  // document's Content Security Policy) but there is no rendering pipeline
  // to call them.
  class Worklet {
    constructor() { ILLEGAL(); }
    addModule(url) {
      let href;
      try { href = new URL(String(url), document.baseURI).href; } catch (e) { return Promise.reject(domError(`The URL '${url}' is invalid.`, 'SyntaxError')); }
      const src = N.workletLoad(href, 'paint');
      // Settled in a later task, as after an asynchronous fetch (the
      // requests' Resource Timing entries are delivered by then).
      return new Promise((resolve, reject) => setTimeout(() => (src === null ? reject(domError('Unable to load a worklet\'s module.', 'AbortError')) : resolve()), 0));
    }
  }
  tag(Worklet, 'Worklet');
  define('Worklet', Worklet);
  if (g.CSS) for (const k of ['paintWorklet', 'layoutWorklet', 'animationWorklet']) hidden(g.CSS, k, Object.create(Worklet.prototype));
})();
