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
  // Site test 56 (naiveui.com): a select's list opened blank. In a tab that is never
  // drawn (an agent's tab) WebKit does not run the step that tells ResizeObserver
  // callbacks about sizes, so a page that sizes a list, a chart or a panel that way got
  // nothing, ever. Each observer is the real one, plus a watch on its targets' sizes
  // that calls the page when the real one stays silent. Once any real callback has come
  // (a drawn tab), the watch stops for good.
  (function () {
    const N = W.ResizeObserver;
    if (!N || N.__lite) return;
    let real = false;
    const all = new Set();
    let timer = 0, gap = 120;
    const size = (el) => { const r = el.getBoundingClientRect(); return [Math.round(r.width * 100) / 100, Math.round(r.height * 100) / 100]; };
    const entry = (el) => {
      const cs = getComputedStyle(el), f = (v) => parseFloat(v) || 0;
      const r = el.getBoundingClientRect();
      const cw = Math.max(0, r.width - f(cs.paddingLeft) - f(cs.paddingRight) - f(cs.borderLeftWidth) - f(cs.borderRightWidth));
      const ch = Math.max(0, r.height - f(cs.paddingTop) - f(cs.paddingBottom) - f(cs.borderTopWidth) - f(cs.borderBottomWidth));
      const box = (w, h) => [{ inlineSize: w, blockSize: h }];
      return { target: el, contentRect: new DOMRectReadOnly(f(cs.paddingLeft), f(cs.paddingTop), cw, ch),
        borderBoxSize: box(r.width, r.height), contentBoxSize: box(cw, ch), devicePixelContentBoxSize: box(cw, ch) };
    };
    const tick = () => {
      timer = 0;
      if (real) return;
      let any = false, changed = false;
      for (const o of all) {
        const list = [];
        for (const [el, was] of o.t) {
          if (!el.isConnected) { if (was[0] || was[1]) { o.t.set(el, [0, 0]); } continue; }
          any = true;
          const now = size(el);
          if (was[0] !== now[0] || was[1] !== now[1]) { o.t.set(el, now); try { list.push(entry(el)); } catch (_) {} }
        }
        if (list.length) changed = true;
        if (list.length) { try { o.cb.call(o.self, list, o.self); } catch (e) { ST.call(W, () => { throw e; }, 0); } }
      }
      // Quiet pages are looked at less often (to 600 ms); a change or a new target
      // brings it back to 120 ms.
      gap = changed ? 120 : Math.min(600, gap + 60);
      if (any || all.size) timer = ST.call(W, tick, gap);
    };
    const kick = () => { gap = 120; if (!real && !timer) timer = ST.call(W, tick, 30); };
    class RO {
      constructor(cb) {
        const me = { cb, self: this, t: new Map() };
        this.__m = me;
        this.__n = new N((list, o) => { real = true; cb.call(this, list, this); });
      }
      observe(el, opt) { this.__n.observe(el, opt); if (el && el.nodeType === 1 && !this.__m.t.has(el)) { this.__m.t.set(el, [-1, -1]); all.add(this.__m); kick(); } }
      unobserve(el) { this.__n.unobserve(el); this.__m.t.delete(el); if (!this.__m.t.size) all.delete(this.__m); }
      disconnect() { this.__n.disconnect(); this.__m.t.clear(); all.delete(this.__m); }
    }
    RO.__lite = true;
    try { Object.defineProperty(RO, 'name', { value: 'ResizeObserver' }); } catch (_) {}
    W.ResizeObserver = RO;
  })();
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
  if (base) W.addEventListener('load', () => ST.call(W, () => { base = false; armed = false; }, 0), { once: true, capture: true });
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
    // Site test 80 (ionicframework.com): the same for an animation that is made first
    // and played later (or played again from its start): play() left it running at
    // time 0 for good, so a dialog stayed slid out of its frame and its buttons were
    // "off screen". A script-made animation with an end is taken to its end when played.
    try {
      const AP = W.Animation && W.Animation.prototype, pl = AP && AP.play;
      if (typeof pl === 'function') {
        const played = new WeakMap();
        AP.play = function () {
          const r = pl.apply(this, arguments);
          try {
            if (document.visibilityState !== 'visible' && !this.animationName && !this.transitionProperty && this.effect && isFinite(this.effect.getComputedTiming().endTime) && this.playbackRate > 0) {
              const a = this;
              // (QA: a page that plays the animation again from its finish handler would
              // go round for ever; after 3 ends in one second it is left to the page.)
              const now = performance.now(), c = played.get(a) || [0, now];
              if (now - c[1] > 1000) { c[0] = 0; c[1] = now; }
              c[0]++; played.set(a, c);
              if (c[0] > 3) return r;
              a.finish();
              let got = false;
              a.addEventListener('finish', () => { got = true; }, { once: true });
              W.setTimeout(() => { if (!got) { try { a.dispatchEvent(new AnimationPlaybackEvent('finish', { currentTime: a.currentTime })); } catch (_) {} } }, 0);
            }
          } catch (_) {}
          return r;
        };
        // Site test 101 (mdui.org): element.animate() starts its animation without a
        // call of play(), so the rule above missed it: a panel opened 0.6 s after the
        // click, after the reply ("no visible change"). The same for it.
        const EA = W.Element && W.Element.prototype, an = EA && EA.animate;
        if (typeof an === 'function') {
          EA.animate = function () {
            const a = an.apply(this, arguments);
            try {
              if (a && document.visibilityState !== 'visible' && a.effect && isFinite(a.effect.getComputedTiming().endTime) && a.playbackRate > 0) {
                const now = performance.now(), c = played.get(this) || [0, now];
                if (now - c[1] > 1000) { c[0] = 0; c[1] = now; }
                c[0]++; played.set(this, c);
                if (c[0] <= 12) a.finish();
              }
            } catch (_) {}
            return a;
          };
        }
      }
    } catch (_) {}
  })();
  // Site test 73 (carbon components svelte): the examples sit in frames marked
  // loading=lazy, which load when they come into view on a drawn page; in a tab that is
  // never drawn they stayed empty for good. There, such a frame is told to load at once.
  (() => {
    try {
      // (QA: the first 12 only. A page of dozens of lazy embeds would load them all at
      // once: slow, and a lot of memory.)
      let eagerN = 0;
      const eager = (f) => { try { if (eagerN < 12 && f.getAttribute('loading') === 'lazy') { eagerN++; f.setAttribute('loading', 'eager'); } } catch (_) {} };
      new MutationObserver((ms) => {
        if (document.visibilityState === 'visible') return;
        for (const m of ms) {
          if (m.type === 'attributes') { if (m.target.tagName === 'IFRAME') eager(m.target); continue; }
          for (const n of m.addedNodes) {
            if (n.nodeType !== 1) continue;
            if (n.tagName === 'IFRAME') eager(n);
            else if (n.firstElementChild && n.getElementsByTagName) { const fs = n.getElementsByTagName('iframe'); for (let k = 0; k < fs.length && k < 50; k++) eager(fs[k]); }
          }
        }
      }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['loading'] });
      // Site test 106 (hyperui.dev): a page with more than 12 lazy previews: the 13th on
      // stayed empty for good, even when scrolled to (nothing is drawn, so nothing ever
      // "comes into view"), and a search of the page said it had seen all of it. When
      // the page is scrolled, the lazy frames in or within a screen of the window are
      // told to load, as they would be for a person who scrolled there.
      let scT = 0;
      const near = () => {
        scT = 0;
        if (document.visibilityState === 'visible') return;
        try {
          const fs = document.querySelectorAll('iframe[loading=lazy]');
          const vh = W.innerHeight || 800, vw = W.innerWidth || 1200;
          let n = 0;
          for (let k = 0; k < fs.length && k < 400 && n < 8; k++) {
            const r = fs[k].getBoundingClientRect();
            if (r.width < 1 && r.height < 1) continue;
            if (r.bottom > -vh && r.top < 2 * vh && r.right > -vw && r.left < 2 * vw) { n++; fs[k].setAttribute('loading', 'eager'); }
          }
        } catch (_) {}
      };
      W.addEventListener('scroll', () => { if (!scT) scT = ST.call(W, near, 120); }, { capture: true, passive: true });
      // ...and the rest follow two at a time, every half second (60 at most), so a page
      // of many previews is whole within seconds without loading them all at once.
      let moreN = 0;
      const more = () => {
        if (document.visibilityState !== 'visible') {
          try {
            const fs = document.querySelectorAll('iframe[loading=lazy]');
            for (let k = 0; k < fs.length && k < 2 && moreN < 60; k++) { moreN++; fs[k].setAttribute('loading', 'eager'); }
            if (!fs.length && document.readyState === 'complete' && ++idleN > 20) return;
            if (fs.length) idleN = 0;
          } catch (_) {}
        }
        if (moreN < 60) ST.call(W, more, 500);
      };
      let idleN = 0;
      ST.call(W, more, 1500);
    } catch (_) {}
  })();
  // Web test 23: a CSS animation or transition never ends in a tab that is not drawn (its
  // end is found when a frame is drawn), so a page that waits for "animationend" (a
  // modal closing) kept the closed modal over the page. There, each one that has an end
  // is taken to it and its end event is sent, once it is 120 ms old.
  (() => {
    const S0 = W.setInterval, done = new WeakSet(), seen = new WeakMap();
    if (typeof document.getAnimations !== 'function' || 'CSSEND' === 'off') return;
    const roots = [], held = new Map();
    const waapi = new WeakMap();
    const known = new WeakSet();
    let lastScan = 0;
    try {
      const AS = Element.prototype.attachShadow;
      if (typeof WeakRef === 'function' && typeof AS === 'function') {
        Element.prototype.attachShadow = function (init) {
          const r = AS.call(this, init);
          try { if (!known.has(r)) { known.add(r); if (roots.length < 3000 && typeof r.getAnimations === 'function') roots.push(new WeakRef(r)); } } catch (_) {}
          return r;
        };
      }
    } catch (_) {}
    S0.call(W, () => {
      if (document.visibilityState === 'visible') return;
      let list;
      try { list = document.getAnimations(); } catch (_) { return; }
      // Site test 112 (designsystem.porsche.com): shadow roots that came with the HTML
      // (declarative ones) are made by no script, so they were never asked: an opened
      // modal's panel stayed at opacity 0 and its text read as hidden. Once a second
      // the page is looked through for roots not yet known (two levels of nesting a
      // pass; not on pages of more than 20,000 elements).
      try {
        const nowS = performance.now();
        if (typeof WeakRef === 'function' && nowS - lastScan > 1000 && roots.length < 3000) {
          lastScan = nowS;
          const look = (root, depth) => {
            const all = root.querySelectorAll('*');
            if (all.length > 20000) return;
            for (let i = 0; i < all.length; i++) {
              const r = all[i].shadowRoot;
              if (!r) continue;
              if (!known.has(r)) { known.add(r); if (roots.length < 3000 && typeof r.getAnimations === 'function') roots.push(new WeakRef(r)); }
              if (depth > 0) look(r, depth - 1);
            }
          };
          look(document, 2);
        }
      } catch (_) {}
      // Site test 66 (tdesign): the page's content sits in a web component whose shadow
      // tree fades in by a transition on opacity and visibility; WebKit's list above
      // leaves shadow trees out, the transition never ran, and the whole page stayed
      // invisible after a link in the side menu. Shadow roots made by script are asked too.
      if (roots.length) {
        let w = 0;
        for (let i = 0; i < roots.length; i++) {
          const r = roots[i].deref();
          if (!r) continue;
          roots[w++] = roots[i];
          if (!r.host || !r.host.isConnected) continue;
          try { const more = r.getAnimations(); if (more.length) list = list.concat(more); } catch (_) {}
        }
        roots.length = w;
      }
      // QA: an animation held as work under way that the page cancelled, paused or took
      // away before its end was never let go: the action waited to its limit, and after
      // 40 of them no fade on the page was waited for. Let go here.
      if (held.size) {
        const inList = new Set(list);
        for (const [a, g] of held) {
          let ps = 'idle';
          try { ps = a.playState; } catch (_) {}
          if (!inList.has(a) || (ps !== 'running' && !a.pending)) { evEnd('t-', g); held.delete(a); }
        }
      }
      for (const a of list) {
        if (done.has(a)) continue;
        const isT = typeof CSSTransition === 'function' && a instanceof CSSTransition;
        const isA = typeof CSSAnimation === 'function' && a instanceof CSSAnimation;
        if (!isT && !isA) {
          // Site test 109 (rewind-ui.dev): an animation made by script (element.animate)
          // and then played backwards to close a dialog: nothing advances it in a tab
          // that is not drawn, so it stayed "running" and the closed dialog stayed
          // shown for good. One that has an end and has been running for 120 ms is
          // taken to it (backwards ones to their start); its own finish event follows.
          try {
            if (a.playState !== 'running' || !a.effect) { waapi.delete(a); continue; }
            const endW = a.effect.getComputedTiming().endTime;
            if (!isFinite(endW) || !a.playbackRate) continue;
            const w = waapi.get(a), nowW = performance.now();
            if (!w) { waapi.set(a, [nowW, 0]); if (endW <= 1000 && held.size < 40) { held.set(a, gen); ev('t+'); } continue; }
            if (nowW - w[0] < 120 || w[1] >= 20) continue;
            w[1]++; w[0] = nowW;
            if (held.has(a)) { evEnd('t-', held.get(a)); held.delete(a); }
            a.finish();
          } catch (_) {}
          continue;
        }
        let end;
        try { end = a.effect && a.effect.getComputedTiming().endTime; } catch (_) { continue; }
        if (!isFinite(end)) continue;
        // Not before it is 120 ms old: a page that steps its own states by frames (start,
        // then active) must be listening by the time the end comes.
        const t0 = seen.get(a), nowT = performance.now();
        if (t0 === undefined) {
          seen.set(a, nowT);
          // Site test 66: a fade that decides whether something is seen at all is work
          // under way, so an action's reply waits for it to be finished here.
          // Site test 69 (webawesome.com): a dialog closes when its closing animation
          // ends; the click's reply came first and said "no visible change". Any
          // animation of a second or less is waited for the same way (40 at a time).
          if (((isT && /^(visibility|opacity)$/.test(a.transitionProperty || '')) || end <= 1000) && held.size < 40) { held.set(a, gen); ev('t+'); }
          continue;
        }
        if (nowT - t0 < 120) continue;
        if (held.has(a)) { evEnd('t-', held.get(a)); held.delete(a); }
        done.add(a);
        const el = a.effect && a.effect.target;
        try { a.finish(); } catch (_) {}
        if (!el || !el.isConnected) continue;
        try {
          if (isT) el.dispatchEvent(new TransitionEvent('transitionend', { propertyName: a.transitionProperty, elapsedTime: (+end || 0) / 1000, bubbles: true }));
          else { sent.set(el, [a.animationName, performance.now()]); el.dispatchEvent(new AnimationEvent('animationend', { animationName: a.animationName, elapsedTime: (+end || 0) / 1000, bubbles: true })); }
        } catch (_) {}
      }
    }, 60);
    // Site test 58 (shadcn-vue.com): a dialog marked closed stayed on the page. Its
    // closing animation lasts 0 s: it is over at once, is never in the list above, and
    // its end event (sent with a drawn frame) never comes. An element whose class,
    // state or style changed and that now names an animation which is not running gets
    // that animation's end 130 ms later, unless the end above was already sent.
    const sent = new WeakMap(), named = new WeakMap();
    const T0 = W.setTimeout;
    const look = (el) => {
      if (!el.isConnected) return;
      let name;
      try { name = getComputedStyle(el).animationName; } catch (_) { return; }
      const was = named.get(el);
      named.set(el, name);
      if (!name || name === 'none' || name === was) return;
      // QA: an element seen for the first time may have ended this animation long ago (a
      // toast that slid in); only an animation of no length is given its end then.
      if (was === undefined) {
        try { if (!getComputedStyle(el).animationDuration.split(',').every((d) => parseFloat(d) === 0)) return; } catch (_) { return; }
      }
      // Counted as work under way, so an action's reply waits for it (the closed dialog
      // is gone in the same reply).
      const g = gen; ev('t+');
      T0.call(W, () => {
        evEnd('t-', g);
        try {
          if (!el.isConnected || document.visibilityState === 'visible' || getComputedStyle(el).animationName !== name) return;
          if (el.getAnimations().some((a) => a.animationName && a.playState !== 'finished')) return;
          const p = sent.get(el);
          if (p && name.split(',').some((x) => x.trim() === p[0]) && performance.now() - p[1] < 1000) return;
          for (const one of name.split(',').map((x) => x.trim()).filter((x) => x && x !== 'none')) {
            sent.set(el, [one, performance.now()]);
            el.dispatchEvent(new AnimationEvent('animationend', { animationName: one, elapsedTime: 0, bubbles: true }));
          }
        } catch (_) {}
      }, 130);
    };
    try {
      new MutationObserver((list) => {
        if (document.visibilityState === 'visible') return;
        const els = new Set();
        let added = 0;
        for (const m of list) {
          // Site test 113 (gluestack.io): a closed modal stayed on the page for good.
          // The library takes the dialog out and puts a copy of it straight under the
          // body with a fade-out animation already on it, and removes the copy at the
          // animation's end: an element that is new, not one whose class changed. Elements
          // just added are looked at too.
          if (m.type === 'childList') {
            // (six a batch at most, and none from a batch that adds many: a list being
            // filled is not a dialog closing; the 6,000-element page's click was 15 ms slower)
            if (m.addedNodes.length > 3 || added >= 6) continue;
            for (let i = 0; i < m.addedNodes.length; i++) {
              const n = m.addedNodes[i];
              if (n.nodeType !== 1) continue;
              added++; els.add(n);
            }
          } else if (m.target.nodeType === 1) els.add(m.target);
          if (els.size >= 40) break;
        }
        for (const el of els) look(el);
      }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'data-state', 'style', 'hidden', 'open', 'data-status', 'data-open', 'data-closed'] });
    } catch (_) {}
  })();
  // Web test 29: a page the server drew whole (Nuxt, Next, a React or Vue root) shows its
  // buttons before its script has taken them over; a click made then does nothing and
  // the reply could not know. lite asks here (a cancelable event) whether that script
  // has taken the page over yet: the framework leaves its own marks on the root
  // controls. Asked only in the first 12 seconds of a page.
  let hqN = -1, hqT = 0;
  let sv5 = null, svL = 0, svC = 0, svS = 0;
  // When a page script last put a click, pointer or key handler on anything (read only
  // for the Svelte rule below, in a page's first 12 seconds).
  try {
    const ET = W.EventTarget && W.EventTarget.prototype, ael = ET && ET.addEventListener;
    if (typeof ael === 'function') {
      ET.addEventListener = function (type) {
        if (svL >= 0 && (type === 'click' || type === 'pointerdown' || type === 'keydown' || type === 'mousedown')) {
          const t = performance.now();
          // (on an element of the page: the window and the document get theirs early,
          // from scripts that have nothing to do with the page's controls)
          if (t > 12000) svL = -1; else if (W.__svelte && this && this.nodeType === 1 && this !== document.documentElement && this !== document.body) svL = t;
        }
        return ael.apply(this, arguments);
      };
    }
  } catch (_) {}
  W.addEventListener(P + 'hq', (e) => {
    try {
      const t = performance.now();
      if (t > 12000) return;
      // Site test 86 (shadcn-svelte.com): a SvelteKit page drawn by the server (Svelte 5:
      // its markup holds the comment marks <!--[-->) leaves no marks on its controls. A
      // click straight after `open` did nothing 5 times in 6. Such a page is taken over
      // once Svelte's own object is on the window and its handlers are on the page.
      if (sv5 === null && document.body) {
        sv5 = false;
        if (document.body.hasAttribute('data-sveltekit-preload-data') || document.querySelector('[data-sveltekit-preload-data]')) {
          const tw = document.createTreeWalker(document.body, NodeFilter.SHOW_COMMENT);
          for (let k = 0, c = tw.nextNode(); c && k < 400; c = tw.nextNode(), k++) if (c.data === '[') { sv5 = true; break; }
        }
      }
      if (sv5) {
        // Taken over = the page's script has put its click, pointer or key handlers on
        // (none are there before), and 300 ms have passed since the last one.
        // QA (27 Dec): bounded, so a page that never does (no script at all: csr off;
        // no handlers on its elements) is not held till it is 12 s old. No Svelte object
        // 1.5 s after the page has loaded, or no handler 2.5 s after the object came:
        // nothing more is waited for.
        if (!W.__svelte) {
          if (document.readyState === 'complete') { if (!svC) svC = t; if (t - svC > 1500) return; }
          return e.preventDefault();
        }
        if (!svS) svS = t;
        if (!svL) { if (t - svS > 2500) return; return e.preventDefault(); }
        if (t - svL < 300) e.preventDefault();
        return;
      }
      // Only a page whose server drew it for a script to take over: the marks those leave.
      // Site test 88 (react-bootstrap, a Docusaurus site): its root is #__docusaurus.
      let r = document.querySelector('#__nuxt, #__next, [data-server-rendered], [data-reactroot], #___gatsby, #__docusaurus');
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
  W.setTimeout = function (fn, ms, ...a) {
    if (armed && +ms >= MAXMS) ev('l+');
    if (!armed || typeof fn !== 'function' || depth >= MAXD || +ms >= MAXMS) return ST.call(this, fn, ms, ...a);
    let done = false;
    const g = gen;
    const end = () => { if (!done) { done = true; evEnd('t-', g); } };
    note('timer', +ms || 0, depth);
    ev('t+');
    const id = ST.call(this, wrap(fn, depth + 1, () => { timers.delete(id); end(); }), ms, ...a);
    timers.set(id, end);
    return id;
  };
  W.clearTimeout = function (id) {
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
  const carry = [];
  if (MP) {
    W.MessagePort.prototype.postMessage = function (...a) {
      if (armed) { const d = depth, g = gen; ev('t+'); ST.call(W, () => evEnd('t-', g), 0); ST.call(W, () => armTask(d), 0); const nowC = performance.now(); while (carry.length && nowC - carry[0][1] >= 200) carry.shift(); if (carry.length < 20) carry.push([d, nowC]); }
      return MP.apply(this, a);
    };
    // Site test 112 (designsystem.porsche.com): the timer above often comes after the
    // message itself, so what the message's handler started (React's render, then a
    // web component's frame that opens a modal) was not followed: the click's reply
    // came 40 ms in with "no visible change" and the modal opened 25 ms later. A
    // port's handler is now armed on entry when a followed task posted to a port
    // within the last 200 ms.
    const carried = function (h) {
      return function () {
        const nowC = performance.now();
        while (carry.length && nowC - carry[0][1] >= 200) carry.shift();
        const c = carry.shift();
        if (c) armTask(c[0]);
        return h.apply(this, arguments);
      };
    };
    try {
      const od = Object.getOwnPropertyDescriptor(W.MessagePort.prototype, 'onmessage');
      if (od && od.set && od.get) {
        const raw = new WeakMap();
        Object.defineProperty(W.MessagePort.prototype, 'onmessage', {
          configurable: true, enumerable: od.enumerable,
          get() { const v = od.get.call(this); return (v && raw.get(v)) || v; },
          set(h) { if (typeof h !== 'function') return od.set.call(this, h); const w = carried(h); raw.set(w, h); return od.set.call(this, w); },
        });
      }
    } catch (_) {}
  }
})();
