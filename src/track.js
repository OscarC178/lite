// track.js - round 5, LITE_SMART_WAIT only. Runs in the PAGE's own world (unlike
// agent.js) at document start, before any page script, so it can follow the timers,
// animation frames and requests that an agent action starts. "Armed" code is code
// that runs because of the action: the action itself, and callbacks of timers,
// frames and requests it started (to a limited depth). Only armed work is counted.
// It talks to agent.js by plain window events whose names start with a random prefix
// (PFX, new every lite start); a page that fakes them can only make a reply wait,
// up to the usual limits. No message handler is exposed to the page.
(() => {
  const P = 'PFX';
  const W = window;
  if (W[P]) return;
  Object.defineProperty(W, P, { value: 1 });
  // Web test 22: in a tab that is not drawn no animation frame ever comes, and a page that
  // waits for one (a component library closing a pop-up) waited for ever. There a frame
  // is a 33 ms timer; a drawn tab has the real thing.
  (() => {
    const R0 = W.requestAnimationFrame, C0 = W.cancelAnimationFrame, S0 = W.setTimeout, X0 = W.clearTimeout;
    if (typeof R0 !== 'function' || 'RAFEMU' === 'off') return;
    let seq = 0;
    const map = new Map();
    W.requestAnimationFrame = function (cb) {
      if (document.visibilityState === 'visible' || typeof cb !== 'function') return R0.call(W, cb);
      const id = 0x40000000 + ++seq;
      map.set(id, S0.call(W, () => { map.delete(id); cb(performance.now()); }, 33));
      return id;
    };
    W.cancelAnimationFrame = function (id) {
      if (map.has(id)) { X0.call(W, map.get(id)); map.delete(id); return undefined; }
      return C0.call(W, id);
    };
  })();
  const ST = W.setTimeout, CT = W.clearTimeout, RAF = W.requestAnimationFrame, CAF = W.cancelAnimationFrame;
  const F = W.fetch, QM = W.queueMicrotask ? W.queueMicrotask.bind(W) : (f) => Promise.resolve().then(f);
  const XS = W.XMLHttpRequest && W.XMLHttpRequest.prototype.send;
  const MP = W.MessagePort && W.MessagePort.prototype.postMessage;
  const DE = W.dispatchEvent.bind(W);
  const ev = (n) => { try { DE(new Event(P + n)); } catch (_) {} };
  const note = (...a) => { if (W.__trk) W.__trk.push([Math.round(performance.now()), ...a]); };
  // Speed round: gen goes up with every action, and an end is only reported for work of
  // the same gen (agent.js restarts its counts at 0 with each action).
  let gen = 0;
  const evEnd = (n, g) => { if (g === gen) ev(n); };
  // Speed round (LITE_LOAD_TRACK): what the page starts while loading is followed too, so
  // the first snapshot can come as soon as that work ends. `base` is true until the load event.
  let base = 'LOADT' === 'on';
  let armed = base, depth = 0;
  if (base) W.addEventListener('load', () => ST.call(W, () => { base = false; armed = false; dropLate(); }, 0), { once: true, capture: true });
  // Build 8: a read waits for loading's timers until 700 ms after the load event (drive.rs,
  // load_work_ms). One due later than that cannot fire in time, so it is not waited for at all.
  const dropLate = () => { const lim = performance.now() + 700; for (const [id, at] of [...due]) if (at > lim && timers.has(id)) { const e = timers.get(id); timers.delete(id); e(); } due.clear(); };
  const due = new Map();
  // Speed round: timers longer than TMAX (default 1500 ms) are not waited for: BBC and
  // Wikipedia set 3-5 s housekeeping timers on every scroll. agent.js is told ('l+'), so a
  // reply with no visible change can say that a longer timer is still running.
  const MAXD = 4, MAXMS = 'TMAX';
  // Armed until the current task ends (microtasks of armed code stay armed).
  const armTask = (d) => { armed = true; depth = d; ST.call(W, () => { armed = base; depth = 0; }, 0); };
  // Round 6 (idea 1, LITE_OBSERVER_WAIT): an action may scroll or resize something,
  // and the page may only react in an IntersectionObserver or ResizeObserver callback.
  // For two frames and one more task after the action, the reply waits, and observer
  // callbacks that run in that window are armed (so their timers and requests count).
  const OBS = 'OBSW' === 'on';
  let obsWin = 0;
  W.addEventListener(P + 'arm', () => {
    gen++; base = false;
    const g = gen;
    armTask(0);
    if (!OBS || !RAF) return;
    // In a tab that is not drawn (an agent's own tab) no frame comes, so this two-frame
    // window never closed and every click and fill waited 0.3 s for lite to give up on
    // it. Observer callbacks need a drawn frame too, so there is nothing to wait for.
    if (document.visibilityState !== 'visible') return;
    obsWin++;
    ev('t+');
    RAF.call(W, () => RAF.call(W, () => ST.call(W, () => { obsWin--; evEnd('t-', g); }, 0)));
  });
  const wrapObs = (name) => {
    const C = W[name];
    if (typeof C !== 'function' || !OBS) return;
    const N = function (cb, opts) {
      const f = typeof cb !== 'function' ? cb : function () {
        if (obsWin <= 0) return cb.apply(this, arguments);
        const pa = armed, pd = depth;
        armed = true; depth = 1;
        try { return cb.apply(this, arguments); } finally { QM(() => { armed = pa; depth = pd; }); }
      };
      return Reflect.construct(C, [f, opts], new.target || N);
    };
    N.prototype = C.prototype;
    try { Object.defineProperty(N, 'name', { value: name }); } catch (_) {}
    W[name] = N;
  };
  // Web test 22: an animation a script starts (element.animate) never advances in a tab
  // that is not drawn, and a page that waits for its end (a pop-up fading out, a panel
  // opening) waited for ever: the pop-up stayed over the page. There, an animation that
  // has an end is taken to its end at once.
  (() => {
    const EP = W.Element && W.Element.prototype, an = EP && EP.animate;
    if (typeof an !== 'function') return;
    EP.animate = function () {
      const a = an.apply(this, arguments);
      try {
        if (document.visibilityState !== 'visible' && a && a.effect && isFinite(a.effect.getComputedTiming().endTime)) {
          a.finish();
          // its "finish" event is sent when a frame is drawn, so never here: send it.
          let got = false;
          a.addEventListener('finish', () => { got = true; }, { once: true });
          W.setTimeout(() => { if (!got) { try { a.dispatchEvent(new AnimationPlaybackEvent('finish', { currentTime: a.currentTime })); } catch (_) {} } }, 0);
        }
      } catch (_) {}
      return a;
    };
  })();
  // Web test 23: a CSS animation or transition never ends in a tab that is not drawn (its
  // end is found when a frame is drawn), so a page that waits for "animationend" (a
  // modal closing) kept the closed modal over the page. There, each one that has an end
  // is taken to it and its end event is sent, once it is 120 ms old.
  (() => {
    const S0 = W.setTimeout, done = new WeakSet(), seen = new WeakMap();
    // Looked at every 60 ms only while there is something to end: in a page's first 5
    // seconds, for 3 seconds after an action, and while an animation is running. Otherwise
    // twice a second. This runs in every frame, and used to run at 60 ms for good.
    let busyTill = 5000, some = false;
    W.addEventListener(P + 'arm', () => { busyTill = performance.now() + 3000; if (slow) { slow = false; S0.call(W, tick, 60); } });
    let slow = false;
    if (typeof document.getAnimations !== 'function' || 'CSSEND' === 'off') return;
    const look = () => {
      some = false;
      if (document.visibilityState === 'visible') return;
      let list;
      try { list = document.getAnimations(); } catch (_) { return; }
      for (const a of list) {
        if (done.has(a)) continue;
        const isT = typeof CSSTransition === 'function' && a instanceof CSSTransition;
        const isA = typeof CSSAnimation === 'function' && a instanceof CSSAnimation;
        if (!isT && !isA) continue;
        let end;
        try { end = a.effect && a.effect.getComputedTiming().endTime; } catch (_) { continue; }
        if (!isFinite(end)) continue;
        some = true;
        // Not before it is 120 ms old: a page that steps its own states by frames (start,
        // then active) must be listening by the time the end comes.
        const t0 = seen.get(a), nowT = performance.now();
        if (t0 === undefined) { seen.set(a, nowT); continue; }
        if (nowT - t0 < 120) continue;
        done.add(a);
        const el = a.effect && a.effect.target;
        try { a.finish(); } catch (_) {}
        if (!el || !el.isConnected) continue;
        try {
          if (isT) el.dispatchEvent(new TransitionEvent('transitionend', { propertyName: a.transitionProperty, elapsedTime: (+end || 0) / 1000, bubbles: true }));
          else el.dispatchEvent(new AnimationEvent('animationend', { animationName: a.animationName, elapsedTime: (+end || 0) / 1000, bubbles: true }));
        } catch (_) {}
      }
    };
    // `turn` drops the slow timer an action has overtaken.
    let turn = 0;
    const tick = () => {
      const me = ++turn;
      look();
      slow = !some && performance.now() > busyTill;
      S0.call(W, () => { if (me === turn) tick(); }, slow ? 500 : 60);
    };
    S0.call(W, tick, 60);
  })();
  // Web test 29: a page the server drew whole (Nuxt, Next, a React or Vue root) shows its
  // buttons before its script has taken them over; a click made then does nothing and
  // the reply could not know. lite asks here (a cancelable event) whether that script
  // has taken the page over yet: the framework leaves its own marks on the root
  // controls. Asked only in the first 12 seconds of a page.
  let hqN = -1, hqT = 0;
  W.addEventListener(P + 'hq', (e) => {
    try {
      const t = performance.now();
      if (t > 12000) return;
      // Only a page whose server drew it for a script to take over: the marks those leave.
      let r = document.querySelector('#__nuxt, #__next, [data-server-rendered], [data-reactroot], #___gatsby');
      if (!r && (W.$RB || W.$RC || W.__NEXT_DATA__ || W.__NUXT__ || W.__remixContext || W.__staticRouterHydrationData || W.__UMI_LOADER_DATA__)) r = document.querySelector('body > #root, body > #app, body > #__app') || document.body;
      if (!r || !r.children.length) return;
      // Taken over = its controls carry the framework's own marks (React: __reactProps$…,
      // Vue: _vei, __vnode), and their number has stopped growing for 400 ms.
      const list = r.querySelectorAll('button, [role], input, select, textarea, a, label');
      let n = 0;
      const step = Math.max(1, Math.floor(list.length / 300));
      for (let i = 0; i < list.length; i += step) {
        const c = list[i];
        if (c.__vnode || c.__vueParentComponent || c.__vue__) { n++; continue; }
        const sy = Object.getOwnPropertySymbols(c);
        if (sy.length && sy.some((y) => y.description === '_vei')) { n++; continue; }
        const ks = Object.keys(c);
        for (let j = 0; j < ks.length; j++) if (ks[j].charCodeAt(0) === 95 && /^__react(Fiber|Props)\$/.test(ks[j])) { n++; break; }
      }
      // Vue marks the root itself once it has gone through the page.
      if (r.__vue_app__ || r._vnode) n += 100000;
      if (n !== hqN) { hqN = n; hqT = t; }
      if (n === 0 || t - hqT < 400) e.preventDefault();
    } catch (_) {}
  });
  // Web test 24: document.hasFocus() is false in a tab that is not drawn, so a page that
  // asks whether its field has focus (jQuery's :focus) took a typed search for one in a
  // field the person had left, and never ran it. There the document counts as focused.
  try {
    const hf = Document.prototype.hasFocus;
    Document.prototype.hasFocus = function () { return document.visibilityState !== 'visible' ? true : hf.call(this); };
    // ...and `:focus` matches nothing there, so el.matches(':focus') (jQuery's .is and
    // .filter) is answered for the focused element itself; a selector with a combinator
    // or a comma is left as it is.
    for (const nm of ['matches', 'webkitMatchesSelector']) {
      const m0 = Element.prototype[nm];
      if (typeof m0 !== 'function') continue;
      Element.prototype[nm] = function (sel) {
        const r = m0.apply(this, arguments);
        if (r || typeof sel !== 'string' || sel.indexOf(':focus') < 0 || document.visibilityState === 'visible') return r;
        if (/[\s>+~,]/.test(sel.trim()) || !/:focus(?![-\w])/.test(sel)) return r;
        let a = document.activeElement;
        while (a && a.shadowRoot && a.shadowRoot.activeElement) a = a.shadowRoot.activeElement;
        if (a !== this || this === document.body) return r;
        const rest = sel.trim().replace(/:focus(?![-\w])/g, '');
        try { return rest ? m0.call(this, rest) : true; } catch (_) { return r; }
      };
    }
  } catch (_) {}
  // Web test 20: a smooth scroll needs drawn frames too: a link to a heading inside a box
  // never moved it. A script's smooth scroll is done at once while the tab is not drawn.
  (() => {
    const fix = (a) => {
      if (document.visibilityState !== 'visible' && a.length === 1 && a[0] && typeof a[0] === 'object' && a[0].behavior === 'smooth') return [Object.assign({}, a[0], { behavior: 'instant' })];
      return a;
    };
    const wrapS = (o, k) => { const f = o && o[k]; if (typeof f !== 'function') return; o[k] = function () { return f.apply(this, fix(arguments)); }; };
    for (const k of ['scrollTo', 'scrollBy', 'scroll']) { wrapS(W, k); wrapS(W.Element && W.Element.prototype, k); }
    wrapS(W.Element && W.Element.prototype, 'scrollIntoView');
  })();
  // Web test 20: in a tab that is not drawn WebKit never runs IntersectionObserver
  // callbacks, so a scrollspy never marked its link and lazy parts never loaded. There an
  // observer made by the page is this stand-in: it measures its targets against the root
  // after a scroll, after an action, and five times a second, and calls back on a change.
  (() => {
    const NIO = W.IntersectionObserver;
    if (typeof NIO !== 'function' || 'IOEMU' === 'off') return;
    const live = new Set();
    let queued = false, timer = 0;
    const margins = (s, w, h) => {
      const p = String(s || '0px').trim().split(/\s+/).map((x) => [parseFloat(x) || 0, /%$/.test(x)]);
      const t = p[0] || [0, false], r = p[1] || t, b = p[2] || t, l = p[3] || r;
      const v = (m, size) => (m[1] ? (m[0] / 100) * size : m[0]);
      return [v(t, h), v(r, w), v(b, h), v(l, w)];
    };
    const run = (o) => {
      if (!o.targets.size) return;
      let R;
      const root = o.root && o.root.nodeType === 1 ? o.root : null;
      if (root) { if (!root.isConnected) return; const q = root.getBoundingClientRect(); R = { left: q.left, top: q.top, right: q.right, bottom: q.bottom }; }
      else R = { left: 0, top: 0, right: W.innerWidth, bottom: W.innerHeight };
      const m = margins(o.rootMargin, R.right - R.left, R.bottom - R.top);
      R = { left: R.left - m[3], top: R.top - m[0], right: R.right + m[1], bottom: R.bottom + m[2] };
      const out = [];
      for (const [el, st] of o.targets) {
        const r = el.getBoundingClientRect();
        let inter = el.isConnected && el.getClientRects().length > 0 && (!root || root.contains(el))
          && r.right >= R.left && r.left <= R.right && r.bottom >= R.top && r.top <= R.bottom;
        let ix = { left: Math.max(r.left, R.left), top: Math.max(r.top, R.top), right: Math.min(r.right, R.right), bottom: Math.min(r.bottom, R.bottom) };
        // boxes between the target and the root that cut their contents off
        for (let p = inter ? el.parentElement : null; p && p !== root && p !== document.documentElement; p = p.parentElement) {
          if (p.scrollHeight - p.clientHeight < 2 && p.scrollWidth - p.clientWidth < 2) continue;
          const cs = getComputedStyle(p);
          if (cs.overflowX === 'visible' && cs.overflowY === 'visible') continue;
          const q = p.getBoundingClientRect();
          ix = { left: Math.max(ix.left, q.left), top: Math.max(ix.top, q.top), right: Math.min(ix.right, q.right), bottom: Math.min(ix.bottom, q.bottom) };
          if (ix.right < ix.left || ix.bottom < ix.top) { inter = false; break; }
        }
        const area = r.width * r.height;
        const ia = inter ? Math.max(0, ix.right - ix.left) * Math.max(0, ix.bottom - ix.top) : 0;
        const ratio = inter ? (area > 0 ? Math.min(1, ia / area) : 1) : 0;
        let idx = -1;
        if (inter) { idx = 0; for (const t of o.thresholds) if (ratio >= t) idx++; else break; }
        if (st.idx === idx && st.inter === inter) continue;
        st.idx = idx; st.inter = inter;
        const mk = (x) => (x ? new DOMRectReadOnly(x.left, x.top, Math.max(0, x.right - x.left), Math.max(0, x.bottom - x.top)) : new DOMRectReadOnly(0, 0, 0, 0));
        out.push({ time: performance.now(), target: el, rootBounds: mk(R), boundingClientRect: r, intersectionRect: mk(inter ? ix : null), isIntersecting: inter, intersectionRatio: ratio });
      }
      if (out.length) { o.records = o.records.concat(out); const rs = o.records; o.records = []; try { o.cb.call(o.self, rs, o.self); } catch (e) { ST.call(W, () => { throw e; }, 0); } }
    };
    const runAll = () => { queued = false; for (const o of [...live]) { try { run(o); } catch (_) {} } };
    const soon = () => { if (!queued) { queued = true; ST.call(W, runAll, 0); } };
    const need = () => {
      if (live.size && !timer) timer = SI0.call(W, () => { if (!live.size) { CI0.call(W, timer); timer = 0; return; } runAll(); }, 200);
    };
    const SI0 = W.setInterval, CI0 = W.clearInterval;
    W.addEventListener('scroll', soon, true);
    W.addEventListener('resize', soon, true);
    W.addEventListener(P + 'arm', () => { if (live.size) { soon(); ST.call(W, runAll, 60); } });
    class LiteIO {
      constructor(cb, opts) {
        if (typeof cb !== 'function') throw new TypeError('IntersectionObserver: the callback is not a function');
        opts = opts || {};
        let th = opts.threshold === undefined ? [0] : Array.isArray(opts.threshold) ? opts.threshold.slice() : [opts.threshold];
        th = th.map(Number).filter((x) => x >= 0 && x <= 1).sort((a, b) => a - b); if (!th.length) th = [0];
        this._o = { cb, self: this, root: opts.root || null, rootMargin: opts.rootMargin || '0px', thresholds: th, targets: new Map(), records: [] };
      }
      get root() { return this._o.root; }
      get rootMargin() { return this._o.rootMargin; }
      get thresholds() { return this._o.thresholds.slice(); }
      observe(el) { if (!el || el.nodeType !== 1) throw new TypeError('IntersectionObserver.observe: not an element'); if (!this._o.targets.has(el)) this._o.targets.set(el, { idx: -2, inter: null }); live.add(this._o); need(); soon(); }
      unobserve(el) { this._o.targets.delete(el); if (!this._o.targets.size) live.delete(this._o); }
      disconnect() { this._o.targets.clear(); live.delete(this._o); }
      takeRecords() { const r = this._o.records; this._o.records = []; return r; }
    }
    const N = function (cb, opts) {
      // A drawn tab has the real one.
      if (document.visibilityState === 'visible') return Reflect.construct(NIO, [cb, opts], new.target || N);
      return Reflect.construct(LiteIO, [cb, opts]);
    };
    N.prototype = NIO.prototype;
    try { Object.defineProperty(N, 'name', { value: 'IntersectionObserver' }); } catch (_) {}
    W.IntersectionObserver = N;
  })();
  wrapObs('IntersectionObserver');
  wrapObs('ResizeObserver');
  const wrap = (fn, d, end) => function () {
    end();
    const pa = armed, pd = depth;
    armed = true; depth = d;
    try { return fn.apply(this, arguments); } finally { QM(() => { armed = pa; depth = pd; }); }
  };
  // Web test 19: a repeating timer the action starts (a progress bar that fills over 5 s)
  // is told to agent.js as a long one, so "no visible change" says the page is still at work.
  const SI = W.setInterval;
  if (typeof SI === 'function') W.setInterval = function () { if (armed) ev('l+'); return SI.apply(this, arguments); };
  const timers = new Map();
  // Build 12: what may still bring new text, whoever started it: timers of 5 s or less that
  // have not fired, and open WebSockets and EventSources. agent.js asks by a cancelable event,
  // and only when the address changed and the text did not (lite.ready).
  const waiting = new Set(), lines = new Set();
  const openLine = () => { for (const s of lines) if (s.readyState === 2 || s.readyState === 3) lines.delete(s); return lines.size > 0; };
  for (const name of ['WebSocket', 'EventSource']) {
    const C = W[name];
    if (typeof C !== 'function') continue;
    W[name] = new Proxy(C, { construct(t, a, n) { const s = Reflect.construct(t, a, n); openLine(); lines.add(s); return s; } });
    try { C.prototype.constructor = W[name]; } catch (_) {}
  }
  W.addEventListener(P + 'way', (e) => { if (waiting.size || openLine()) e.preventDefault(); });
  W.setTimeout = function (fn, ms, ...a) {
    if (typeof fn !== 'function' || +ms > 5000) return laterOn.call(this, fn, ms, ...a);
    const f = fn;
    const id = laterOn.call(this, function () { waiting.delete(id); return f.apply(this, arguments); }, ms, ...a);
    waiting.add(id);
    return id;
  };
  const laterOn = function (fn, ms, ...a) {
    if (armed && +ms >= MAXMS) ev('l+');
    if (!armed || typeof fn !== 'function' || depth >= MAXD || +ms >= MAXMS) return ST.call(this, fn, ms, ...a);
    let done = false;
    const g = gen;
    const end = () => { if (!done) { done = true; evEnd('t-', g); } };
    note('timer', +ms || 0, depth);
    ev('t+');
    const id = ST.call(this, wrap(fn, depth + 1, () => { timers.delete(id); end(); }), ms, ...a);
    if (base) due.set(id, performance.now() + (+ms || 0));
    timers.set(id, end);
    return id;
  };
  // (a timer may be stopped by either name)
  const CI = W.clearInterval;
  if (typeof CI === 'function') W.clearInterval = function (id) { waiting.delete(+id); return CI.call(this, id); };
  W.clearTimeout = function (id) {
    waiting.delete(+id);
    const e = timers.get(id);
    if (e) { timers.delete(id); e(); }
    return CT.call(this, id);
  };
  const frames = new Map();
  if (RAF) {
    W.requestAnimationFrame = function (fn) {
      // Web test 33: to depth 4, as timers are (was 2). A menu that opens on a timer and
      // then takes two frames to lose its "enter-from" class had those frames uncounted, so
      // the reply came, and the next query ran, while its items were still see-through.
      if (!armed || typeof fn !== 'function' || depth >= MAXD) return RAF.call(this, fn);
      let done = false;
      const g = gen;
      // prod7: frames are also counted on their own ('f+'/'f-'), so a tab that cannot
      // draw (hidden, or no frames reach the window) waits for its timers, not frames.
      const end = () => { if (!done) { done = true; evEnd('t-', g); evEnd('f-', g); } };
      ev('t+'); ev('f+');
      const id = RAF.call(this, wrap(fn, depth + 1, () => { frames.delete(id); end(); }));
      frames.set(id, end);
      return id;
    };
    W.cancelAnimationFrame = function (id) {
      const e = frames.get(id);
      if (e) { frames.delete(id); e(); }
      return CAF.call(this, id);
    };
  }
  // Requests: counted from start to finish; what runs on their answer is armed.
  const netEnd = (d, g) => { armTask(Math.min(d + 1, MAXD)); evEnd('n-', g); };
  // Answers of followed requests: reading their body (text(), json() ...) is followed too.
  const followed = new WeakMap();
  if (F) {
    W.fetch = function (...a) {
      if (!armed) return F.apply(this, a);
      const d = depth, g = gen;
      note('fetch', String(a[0] && a[0].url || a[0]).slice(0, 90), depth);
      ev('n+');
      let p;
      try { p = F.apply(this, a); } catch (e) { ev('n-'); throw e; }
      return p.then((r) => { try { followed.set(r, d); } catch (_) {} netEnd(d, g); return r; }, (e) => { netEnd(d, g); throw e; });
    };
    const RP = W.Response && W.Response.prototype;
    for (const k of ['text', 'json', 'arrayBuffer', 'blob', 'formData']) {
      const o = RP && RP[k];
      if (typeof o !== 'function') continue;
      RP[k] = function (...a) {
        const p = o.apply(this, a);
        if (!followed.has(this)) return p;
        const d = followed.get(this), g = gen;
        ev('n+');
        return p.then((v) => { netEnd(d, g); return v; }, (e) => { netEnd(d, g); throw e; });
      };
    }
  }
  if (XS) {
    W.XMLHttpRequest.prototype.send = function (...a) {
      if (armed) {
        const d = depth, g = gen;
        note('xhr', '', depth);
        ev('n+');
        this.addEventListener('loadend', () => { note('xhr end'); netEnd(d, g); }, { once: true });
      }
      return XS.apply(this, a);
    };
  }
  // Framework schedulers post to a MessageChannel; keep the next task armed too.
  if (MP) {
    W.MessagePort.prototype.postMessage = function (...a) {
      if (armed) { const d = depth, g = gen; ev('t+'); ST.call(W, () => evEnd('t-', g), 0); ST.call(W, () => armTask(d), 0); }
      return MP.apply(this, a);
    };
  }
})();
