// agent.js - runs in lite's isolated script world "lite", never in the page's own
// world, so page scripts cannot see or change it. Injected at document start into the
// main frame only (iframes are not covered in round 1).
//
// PART A (here now): tell lite when the user edits a form, so that tab is kept awake
// and its text is never lost (T5, acceptance test A-b).
//
// PART B goes below the marked line: snapshot, refs, actions, auto-settle (idea 23).
// Keep Part A's block as it is; lite listens on the message handler "lite" and
// expects JSON strings with a "t" (type) field.
(() => {
  if (window.__lite || window.__liteLinked) return;
  // r9t frames: this file is now injected into every frame. The top frame starts at
  // once. A sub-frame only opens a link to lite (frameLink, at the end) and starts the
  // agent when lite first asks it something, so frames cost nothing until then. Each
  // frame numbers its refs from its own base (k * 100000), so refs never clash.
  const IS_FRAME = window !== window.top;
  const boot = (BASE) => {
  const lite = (window.__lite = {});
  const post = (m) => {
    try { webkit.messageHandlers.lite.postMessage(JSON.stringify(m)); } catch (_) {}
  };
  lite.post = post;

  // --- Part A: edited-form watch -------------------------------------------------
  // "input" fires for typing into <input>, <textarea> and contenteditable. We report
  // only the first edit per document; lite clears the flag on the next navigation.
  // Password fields count as edits too, but their values are never read or sent.
  // Round 2: when lite's frame watcher is in (LITE_FRAME_WATCH, default on) it does
  // this job in every frame with trusted events only, so this old listener stays quiet.
  let edited = false;
  document.addEventListener('input', () => {
    if (edited || window.__liteFrameWatch) return;
    edited = true;
    post({ t: 'edited' });
  }, true);

  // --- Part B starts here ----------------------------------------------------------
  // Everything below is called by lite (src/tabs.rs) through
  // call_async_javascript_function in this same isolated world. Each call returns a
  // plain object; lite turns it into the JSON reply.

  // Every document gets a random id. lite remembers the id of the page an agent last
  // took a snapshot of and passes it with each action: if the page has changed since,
  // the action is refused (refs from an old page are never reused by accident).
  lite.doc = Math.random().toString(36).slice(2, 10);

  // ---- refs: number <-> element. A number stays on its element for the life of the
  // document and is never given to another element. WeakRef so we keep nothing alive.
  const ids = new WeakMap();
  const els = new Map();
  let next = BASE + 1;
  const refOf = (el) => {
    let n = ids.get(el);
    if (!n) {
      if (next >= BASE + 99999) return 0; // this frame's ref range is used up (no ref)
      n = next++; ids.set(el, n); els.set(n, new WeakRef(el));
    }
    return n;
  };
  const byRef = (n) => { const w = els.get(n); return w ? w.deref() : null; };

  // ---- quiet tracker for auto-settle (idea 23): time of the last DOM change.
  let lastMut = performance.now();
  // Speed round: elements the page changed since the last action (at most 200), so a
  // separate `wait TEXT` can tell text that was written again from text left over.
  const touched = new Set();
  let noteTouched = false;
  // Web test 7: elements whose class, style or picture changed since the last action (a
  // row that turned green, a face that changed) with no new text: such a change read as
  // "no visible change". At most 200 are kept.
  const looks = new Set();
  // Site test 61 (and six before it): elements the page itself added or changed since the
  // last action, so a control that only scrolled into view is not listed as "new".
  const moved = new Set();
  new MutationObserver((ms) => {
    lastMut = performance.now();
    for (const m of ms) {
      if (looks.size >= 200) break;
      if (m.type !== 'attributes' || !/^(class|style|src|hidden|checked|aria-(checked|selected|pressed|current|invalid))$/.test(m.attributeName || '')) continue;
      const e = m.target;
      if (e.nodeType === 1 && !(e.hasAttribute && e.hasAttribute('data-lite'))) looks.add(e);
    }
    for (const m of ms) {
      if (moved.size >= 400) break;
      if (m.type === 'attributes') { if (m.target.nodeType === 1 && !/^data-lite/.test(m.attributeName || '')) moved.add(m.target); }
      else if (m.type === 'childList') { for (const nd of m.addedNodes) if (nd.nodeType === 1) moved.add(nd); else if (nd.parentElement) moved.add(nd.parentElement); }
      else if (m.target.parentElement) moved.add(m.target.parentElement);
    }
    if (!noteTouched) return;
    for (const m of ms) {
      if (touched.size >= 200) break;
      if (m.type === 'attributes') continue;
      const e = m.target.nodeType === 1 ? m.target : m.target.parentElement;
      if (e) touched.add(e);
    }
  })
    .observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  // Web test 18: a script-driven fade (jQuery's: inline opacity stepping between 0 and 1)
  // is under way when that opacity differs from the last time lite asked. A tab's words
  // that fade in were not yet shown when the click's reply was made.
  let fadeSum = -1;
  const fadeNow = () => {
    let sum = 0, any = false;
    try {
      for (const e of document.querySelectorAll('[style*="opacity"]')) { const o = parseFloat(e.style.opacity); if (o > 0 && o < 1) { sum += o; any = true; } }
    } catch (_) { return false; }
    const moving = any && fadeSum >= 0 && sum !== fadeSum;
    fadeSum = any ? sum : -1;
    return moving || (any && fadeSum >= 0 && sum === 0);
  };
  // Web test 33: a menu that fades in by a CSS transition is still see-through for a
  // moment after the action that opened it has replied, and a query in that moment
  // called its items hidden. A short, finite animation on a see-through element is
  // under way: a read waits for it (700 ms at most, in drive.rs).
  const movingNow = () => {
    try {
      // ...and before it starts: Vue (and libraries built on it) mark an element that is
      // about to fade with a class ending in -enter-from, and take it off two frames later;
      // those frames are not always counted for the action. Only while the page changed
      // within the last second, so a class left on for good costs nothing.
      // Site test 43 (ui.shadcn.com): Base UI marks a pop-up that is about to appear with
      // data-starting-style (see-through) and takes the mark off a frame later.
      if (performance.now() - lastMut < 1000 && document.querySelector('[class*="-enter-from"], [class*="-leave-from"], [data-starting-style]')) return true;
      if (!document.getAnimations) return false;
      let k = 0;
      for (const a of allAnims()) {
        if (++k > 60) break;
        if ((a.playState !== 'running' && !a.pending) || !a.effect || !a.effect.getComputedTiming) continue;
        const t = a.effect.getComputedTiming();
        if (!isFinite(t.endTime) || t.endTime > 2000) continue;
        const el = a.effect.target;
        if (el && parseFloat(getComputedStyle(el).opacity) < 0.5) return true;
      }
    } catch (_) { /* no animations here */ }
    return false;
  };
  // Web test 20: boxes inside the page that scroll on their own (a scrollspy pane, a chat
  // log). Found once per page and again after 5 s; their positions are read before and
  // after an action so a reply can say that one moved (the page's own position had not).
  let boxList = null, boxAt = 0, boxDoc = null;
  const boxTops = () => {
    try {
      const now = performance.now();
      if (!boxList || boxDoc !== document || now - boxAt > 5000) {
        boxList = []; boxAt = now; boxDoc = document;
        const all = document.body ? document.body.getElementsByTagName('*') : [];
        for (let i = 0; i < all.length && i < 4000 && boxList.length < 30; i++) {
          const e = all[i];
          if (e.scrollHeight - e.clientHeight < 8 || e.clientHeight < 20) continue;
          const o = getComputedStyle(e).overflowY;
          if (o === 'auto' || o === 'scroll') boxList.push(e);
        }
      }
      return boxList.filter((e) => e.isConnected).map((e) => [e, e.scrollTop]);
    } catch (_) { return []; }
  };
  // Web test 29: a page the server drew whole shows its buttons before its script has
  // taken them over; a click made then does nothing, and the reply said it was made. An
  // action waits here (up to 12 s from the page's start) until track.js says the script
  // has them. On any other page this returns at once.
  lite.hydWait = async () => {
    const t0 = performance.now();
    for (;;) {
      let pend = false;
      try { const q = new Event(TRK + 'hq', { cancelable: true }); dispatchEvent(q); pend = q.defaultPrevented; } catch (_) { pend = false; }
      if (!pend || performance.now() - t0 > 12000) return;
      await new Promise((r) => setTimeout(r, 100));
    }
  };
  // Site test 38 (get.foundation): a click straight after `open` was reported done and the
  // page did not react: the page was still fetching its own script files when the 2 s
  // limit for a page that keeps loading ran out. ps: script files of the page's own site
  // that the document names and that have not arrived yet (counted only while loading).
  // Site test 112 (designsystem.porsche.com): WebKit's document.getAnimations() leaves
  // shadow trees out, so a modal that fades in inside a web component was not waited
  // for ("no visible change", then its buttons "not shown"). The open shadow roots of
  // the page (two levels of nesting, looked up once a second at most, not on pages of
  // more than 20,000 elements) are asked as well.
  let shRoots = [], shAt = -1e9;
  const allAnims = () => {
    let list = document.getAnimations();
    const now = performance.now();
    if (now - shAt > 1000) {
      shAt = now; shRoots = [];
      const lookIn = (root, depth) => {
        const all = root.querySelectorAll('*');
        if (all.length > 20000) return;
        for (let i = 0; i < all.length && shRoots.length < 500; i++) {
          const r = all[i].shadowRoot;
          if (!r || typeof r.getAnimations !== 'function') continue;
          shRoots.push(r);
          if (depth > 0) lookIn(r, depth - 1);
        }
      };
      try { lookIn(document, 2); } catch (_) {}
    }
    for (const r of shRoots) {
      try { if (r.host && r.host.isConnected) { const m = r.getAnimations(); if (m.length) list = list.concat(m); } } catch (_) {}
    }
    return list;
  };
  const pendingScripts = () => {
    if (document.readyState === 'complete') return 0;
    try {
      const got = new Set(performance.getEntriesByType('resource').map(e => e.name));
      let n = 0;
      for (const sc of document.scripts) {
        if (!sc.src || sc.async || !sc.src.startsWith(location.origin + '/')) continue;
        if (!got.has(sc.src)) n++;
      }
      return n;
    } catch (e) { return 0; }
  };
  let navWant = null;
  // Site test 59 (base-ui.com): a click that opened a select replied "no visible change"
  // 120 ms before its list showed (the page opens it on a timer, late in a hidden tab).
  // The control just acted on says it is open (aria-expanded) and names its list
  // (aria-controls), and that list is not there yet: still starting (0.9 s at most).
  let actEl = null, actT = 0, actWasOpen = false, actHover = false;
  // Site test 81 (shopify.dev): a click on a button inside an open <dialog> closed it
  // (`open` went at once), but it stays drawn until its closing transition ends, late in
  // a tab that is not drawn: the reply said "no visible change" and the dialog went a
  // second later. The dialog the click was in is watched: closed but still drawn is
  // still closing (1.2 s at most).
  let actDlg = null;
  let actRole = null;
  const dlgOf = (el) => {
    for (let x = el, k = 0; x && k < 40; x = x.assignedSlot || x.parentElement || (x.parentNode && x.parentNode.host), k++) {
      if (x.tagName === 'DIALOG') return x.open ? x : null;
    }
    return null;
  };
  const dlgClosing = () => {
    try {
      // Site test 109: a click inside a role=dialog that then says it is closing (aria-hidden,
      // data-state, or its own class or style changed) but is still drawn: its closing
      // animation is under way, and the reply came before it went (no `gone:` lines,
      // and its words still read as shown). Waited for, 1.2 s at most.
      if (actRole && performance.now() - actT < 1200) {
        const d = actRole.el;
        if (!d.isConnected || !d.checkVisibility || !d.checkVisibility({ opacityProperty: true, visibilityProperty: true })) actRole = null;
        else if ((d.getAttribute('aria-hidden') === 'true' && actRole.hid !== 'true') || (d.getAttribute('data-state') === 'closed' && actRole.st !== 'closed')
          // (QA: a class or style change alone counts for 500 ms only: a dialog that stays
          // open and marks a step or an error that way cost every click in it 1.2 s)
          || (performance.now() - actT < 500 && (d.className !== actRole.cls || d.getAttribute('style') !== actRole.sty))) return true;
      }
      return !!(actDlg && performance.now() - actT < 1200 && actDlg.isConnected && !actDlg.open && actDlg.checkVisibility && actDlg.checkVisibility());
    } catch (_) { return false; }
  };
  const popupDue = () => {
    try {
      if (!actEl || performance.now() - actT > 1500 || !actEl.isConnected) return false;
      // A control that opens a pop-up was clicked while closed, is not open yet, and the
      // page still has a short timer to run: the opening is what that timer brings
      // (measured: the list came 0.55 s after the click).
      // Site test 79 (atlassian.design): a tooltip that the page shows from a timer the
      // hover started (0.3 s there) came after the reply, which named only a style
      // change. While such a timer is still to run and no tooltip is shown, a hover is
      // still starting.
      // Site test 83 (ui.nuxt.com): that page's tooltips come 0.7 s after the pointer,
      // 1.3 s in a tab that is not drawn: 1.5 s.
      if (actHover && pendT > 0 && performance.now() - actT < 1500) {
        let tip = false;
        for (const t of document.querySelectorAll('[role=tooltip]')) if (shown(t)) { tip = true; break; }
        if (!tip) return true;
      }
      // Site test 77 (oruga-ui.com): a hover replied "no visible change" while the
      // tooltip the trigger names (aria-describedby) was displayed but still fully
      // see-through for its first frames. That is still starting too (0.8 s at most).
      if (performance.now() - actT < 800) {
        for (let e = actEl, k = 0; e && e.nodeType === 1 && k < 4; e = e.parentElement, k++) {
          const d = e.getAttribute('aria-describedby');
          if (!d) continue;
          const root = e.getRootNode(), t = root.getElementById ? root.getElementById(d.split(/\s+/)[0]) : null;
          if (t && t.getAttribute('role') === 'tooltip') {
            const cs = getComputedStyle(t);
            if (cs.display !== 'none' && +cs.opacity === 0) return true;
          }
          break;
        }
      }
      if (actEl.getAttribute('aria-expanded') !== 'true') return !actWasOpen && actEl.hasAttribute('aria-haspopup') && pendT > 0 && performance.now() - actT < 800;
      const id = actEl.getAttribute('aria-controls') || actEl.getAttribute('aria-owns');
      if (!id) return false;
      const p = document.getElementById(id.split(/\s+/)[0]);
      if (!p || !shown(p)) return true;
      // ...or it is there but still see-through (it fades in from a timer).
      for (let e = p, k = 0; e && e.nodeType === 1 && k < 5; e = e.parentElement, k++) {
        const cs = getComputedStyle(e);
        if (+cs.opacity === 0 || cs.visibility === 'hidden') return true;
      }
      return false;
    } catch (_) { return false; }
  };
  // Site test 96 (clarity.design): an app that fetches its page's code in pieces after
  // the load event (import() of chunk files) was read 0.3 s before the last piece came:
  // the header alone, "whole page". Those fetches are not seen as requests. A page under
  // 8 s old on which a script file of its own site arrived in the last 450 ms is still
  // starting (the script has yet to run, and often asks for the next one).
  let lastJs = -1e9;
  try {
    new PerformanceObserver((list) => {
      for (const e of list.getEntries()) {
        if (e.initiatorType !== 'script' && !/\.m?js(\?|$)/.test(e.name)) continue;
        if (!e.name.startsWith(location.origin + '/')) continue;
        if (e.responseEnd > lastJs) lastJs = e.responseEnd;
      }
    }).observe({ type: 'resource', buffered: true });
  } catch (_) {}
  const jsDue = () => { const t = performance.now(); return t < 8000 && t - lastJs < 450; };
  lite.idle = () => ({ ps: pendingScripts(), js: jsDue(), start: popupDue() || dlgClosing() || (performance.now() - lastMut < 1000 && !!document.querySelector('[data-starting-style]')) || !!(navWant && navWant.hash && navWant.from === location.href && performance.now() - navWant.t < 2500) || !!(navWant && performance.now() - navWant.t < 900 && (navWant.from === location.href
      // Site test 49 (mantine.dev): the address had changed and the old page's heading was
      // still there. The new page's title is waited for too (within the same 0.9 s).
      || (navWant.title === document.title && performance.now() - navWant.t < 900))), doc: lite.doc, href: location.href.split('#')[0], ms: Math.round(performance.now() - lastMut), ready: document.readyState, fade: fadeNow(), moving: movingNow(),
    pt: Math.max(pendT, 0), pn: Math.max(pendN, 0), pf: Math.max(pendF, 0),
    // Site test 93 (garden.zendesk.com): a page that keeps itself invisible for its
    // first second or two (visibility: hidden on the body, till its script has drawn it)
    // was read in that time: no text, "100% read". It has controls, so it did not count
    // as blank; a page under 12 s old that has headings or paragraphs and shows no text
    // at all does now.
    // (QA: the cheap tests come first, since this is asked every 15 ms while an action
    // settles; and the page must hold a heading or paragraph with words that is not
    // drawn, so a page of pictures or a canvas with no text is not waited for.)
    blank: /^http/.test(location.protocol) && !!document.body
      && (!document.querySelector('a[href],button,input,img,canvas,video,svg,iframe') ? !document.body.innerText.trim()
          : (performance.now() < 12000 && (() => { try { const h = document.querySelector('h1, h2, p'); return !!h && !!h.textContent.trim() && !drawnChain(h) && !document.body.innerText.trim(); } catch (_) { return false; } })())) });
  // Round 5 (LITE_SMART_WAIT): counts of timers/frames (pendT) and requests (pendN)
  // that the last action started, reported by track.js in the page's world.
  let pendT = 0, pendN = 0, longT = 0; // longT: timers too long to wait for
  let pendF = 0; // prod7: of pendT, the animation frames (cannot come in a tab that cannot draw)
  // Speed round: lite.calm(q, ms) answers as soon as nothing the action started is left
  // and the page has been still for q ms, or after ms at the latest.
  // prod7: noFrames (a tab that cannot draw) leaves pending animation frames out.
  lite.calm = (q, ms, noFrames) => new Promise((done) => {
    const t0 = performance.now();
    const look = () => {
      const now = performance.now(), still = now - lastMut;
      // Web test 22: frames now come in a tab that is not drawn too (track.js gives them by
      // timer), so pending frames are waited for there as well.
      const pt = pendT - (noFrames && 'RAFEMU' === 'off' ? Math.max(pendF, 0) : 0);
      // Web test 5: a section that opens with a slide was read before its words showed
      // (the reply had the button's new state and no text). While a CSS transition the
      // action started is still under way the reply waits, 700 ms at most.
      let moving = false;
      if (now - t0 < 700) {
        try { moving = allAnims().some((a) => a instanceof CSSTransition && (a.playState === 'running' || a.playState === 'pending')); } catch (e) { moving = false; }
      }
      if ((pt <= 0 && pendN <= 0 && still >= q && !moving && !dlgClosing()) || now - t0 >= ms) return done(lite.idle());
      setTimeout(look, pt <= 0 && pendN <= 0 ? Math.max(1, q - still) : 4);
    };
    look();
  });
  const TRK = IS_FRAME ? null : (window.__liteOpts || {}).track; // track.js is top-frame only
  if (TRK) {
    addEventListener(TRK + 'l+', () => { longT++; }, true);
    for (const [k, t, n] of [['t+', 1, 0], ['t-', -1, 0], ['n+', 0, 1], ['n-', 0, -1]]) {
      addEventListener(TRK + k, () => { pendT += t; pendN += n; }, true);
    }
    addEventListener(TRK + 'f+', () => { pendF++; }, true);
    addEventListener(TRK + 'f-', () => { pendF--; }, true);
  }

  // Round 9 (LITE_SIMILAR_NAMES, default on): for a "not defined" error, list names in
  // the page's inline scripts and inline handlers that differ only by letter case or by
  // up to 2 letters. Reads script text from the DOM only; runs nothing in the page.
  const dist = (a, b) => {
    if (Math.abs(a.length - b.length) > 2) return 9;
    let prev = Array.from({ length: b.length + 1 }, (_, j) => j);
    for (let i = 1; i <= a.length; i++) {
      const cur = [i];
      for (let j = 1; j <= b.length; j++)
        cur[j] = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
      prev = cur;
    }
    return prev[b.length];
  };
  const similar = (msg) => {
    if ((window.__liteOpts || {}).similar === false) return '';
    const m = String(msg).match(/Can't find variable: ([A-Za-z_$][\w$]*)|([A-Za-z_$][\w$]*) is not defined/);
    if (!m) return '';
    const miss = m[1] || m[2];
    try {
      let src = '';
      for (const s of document.querySelectorAll('script:not([src])')) src += ' ' + (s.textContent || '').slice(0, 200000);
      for (const el of document.querySelectorAll('[onclick],[onsubmit],[onchange],[oninput],[onload]'))
        for (const a of el.attributes) if (a.name.startsWith('on')) src += ' ' + a.value;
      const names = new Set(src.match(/[A-Za-z_$][\w$]*/g) || []);
      names.delete(miss);
      const lo = miss.toLowerCase();
      const hits = [...names].filter((n) => n.length > 2 && (n.toLowerCase() === lo || (miss.length > 4 && dist(n, miss) <= 2)))
        .sort((a, b) => (a.toLowerCase() === lo ? 0 : 1) - (b.toLowerCase() === lo ? 0 : 1) || dist(a, miss) - dist(b, miss)).slice(0, 5);
      // r9t: point at the command that shows the similar function's code.
      return hits.length ? `; similar names in the page's inline scripts: ${hits.join(', ')} (see it: litectl scripts --for ${hits[0]})`
        : ((window.__liteOpts || {}).fix7 !== false && document.querySelector('script[src]')
          // r9u fix7: external scripts are not read here; say so and name the command that reads them all.
          ? `; no similar name in the inline scripts; external scripts not searched here: litectl scripts --for ${miss} searches every script and lists similar names`
          : '; no similar name in the page\'s inline scripts (litectl scripts lists them)');
    } catch (_) { return ''; }
  };

  // r9u fix10 (LITE_FIX10): a TypeError on null from getElementById('X') (or
  // querySelector('#X')) when no element has that id: name the ids of the page's fields,
  // closest spelling first, with their labels, so the agent sees the right id at once.
  const nullId = (msg) => {
    if ((window.__liteOpts || {}).fix10 === false) return '';
    const s = String(msg);
    if (!/null|undefined/.test(s)) return '';
    const m = s.match(/getElementById\(\s*['"`]([^'"`]+)['"`]\s*\)|querySelector\(\s*['"`]#([\w-]+)['"`]\s*\)/);
    if (!m) return '';
    const miss = m[1] || m[2];
    try {
      if (document.getElementById(miss)) return '';
      // Score: shared leading letters and shared word parts ("serving-count" ~ "servings").
      const score = (id) => {
        let p = 0;
        while (p < id.length && p < miss.length && id[p].toLowerCase() === miss[p].toLowerCase()) p++;
        const parts = miss.toLowerCase().split(/[^a-z0-9]+/).filter((w) => w.length > 2);
        return p + parts.filter((w) => id.toLowerCase().includes(w.slice(0, Math.max(3, w.length - 1)))).length * 5;
      };
      const els = [...document.querySelectorAll('input[id],select[id],textarea[id],button[id],output[id],[contenteditable][id]')]
        .filter((el) => el.type !== 'hidden');
      const lab = (el) => {
        const l = (el.labels && el.labels[0] && el.labels[0].textContent) || el.getAttribute('aria-label') || el.placeholder || el.textContent || '';
        return clean(l, 30);
      };
      const ids = els.map((el) => [el.id, score(el.id), lab(el)]).sort((a, b) => b[1] - a[1]).slice(0, 6)
        .map(([id, , l]) => l ? `"${id}" (${l})` : `"${id}"`);
      return `; no element has id "${miss}"` + (ids.length ? `; ids of fields on the page: ${ids.join(', ')}` : '; no field on the page has an id');
    } catch (_) { return ''; }
  };

  // ---- page errors (for `litectl console`). Events on window reach listeners in
  // every world, so the page cannot see that we listen. At most 50 per document.
  let nerr = 0;
  const err = (m) => { if (nerr++ < 50) post({ t: 'console', m: clean(m, 300) }); };
  let actErrs = null; // prod6: page errors while an action's events are dispatched
  addEventListener('error', (e) => {
    if (e.message && actErrs) actErrs.push(clean(e.message, 160));
    if (e.message) {
      // r9u fix10: the field-id hint is kept whole (a longer line cap when it is there).
      const ni = nullId(e.message);
      const line = `error: ${e.message} (${(e.filename || '').split('/').pop()}:${e.lineno || 0})${similar(e.message)}${ni}`;
      if (ni) { if (nerr++ < 50) post({ t: 'console', m: clean(line, 600) }); } else err(line);
    }
    else if (e.target && e.target !== window && (e.target.src || e.target.href))
      err(`failed to load <${e.target.tagName.toLowerCase()}> ${e.target.src || e.target.href}`);
  }, true);
  addEventListener('unhandledrejection', (e) => {
    const r = e.reason;
    err(`unhandled rejection: ${r && r.message ? r.message : String(r)}`);
  });

  // ---- helpers
  const clean = (s, n) => {
    s = String(s || '').replace(/\s+/g, ' ').trim();
    return s.length > n ? s.slice(0, n - 1) + '…' : s;
  };
  // Loop 1 (red team 3): page text that must go into one of lite's own lines (error,
  // did): cut short, and with every character a shell or a reader could take for the
  // end of the quote or the start of a command replaced. Never used in `next:`.
  // An apostrophe inside a word (I'm) is shown as the typographic one, not as a dot.
  const pq = (t, n) => clean(t, n).replace(/(\w)'(\w)/g, '$1\u2019$2').replace(/["'`\\$;|&<>(){}\[\]]/g, '·');
  const ROLES = new Set(['button', 'link', 'checkbox', 'radio', 'tab', 'menuitem', 'menuitemcheckbox',
    'menuitemradio', 'option', 'switch', 'textbox', 'combobox', 'searchbox', 'slider', 'treeitem']);

  // r9u fix6 (LITE_FIX6): a menu opener marked aria-haspopup (often a <span> whose
  // clicks a document-level handler takes) and an <a> with no href but an onclick or a
  // data-* attribute (a script-driven link: <a data-page=...>) are controls too.
  const FIX6 = (window.__liteOpts || {}).fix6 !== false;
  // r9u fix8: find without repeats, a compact whole article (LITE_FIX8=off: as fix7).
  const FIX8 = (window.__liteOpts || {}).fix8 !== false;
  // r9u fix9 (LITE_FIX9): see agent_opts in tabs.rs.
  const FIX9 = (window.__liteOpts || {}).fix9 !== false;
  // prod3 (LITE_PROD3=off: as prod2): safer click-by-name rules, replies that name what
  // was clicked, off-screen text counted as hidden. See nameHits.
  const P3 = true;
  // prod3: characters that show nothing (zero-width space and joiners, word joiner, byte
  // order mark, soft hyphen) are dropped and no-break spaces become spaces before names
  // are compared, so "Del\u200Bete" is "Delete" and "Delete\u00A0all" is "Delete all".
  const unhide = (s) => P3 ? String(s || '').replace(/[\u200B-\u200D\u2060\uFEFF\u00AD]/g, '').replace(/[\u00A0\u2007\u202F]/g, ' ') : String(s || '');
  // prod3: words that make a control dangerous to press by a shortened name. `click Delete`
  // may click the one control named "Delete draft", but never "Delete all".
  // prod4 (LITE_PROD4=off or LITE_PROD4_NAMES=off: as prod3): see the prod4 notes below.
  const P4 = (window.__liteOpts || {}).prod4 === true;
  // prod5 (fault 7b, LITE_SHOWN_EXACT): see the clash rule in nameHits3.
  const P5S = (window.__liteOpts || {}).prod5_shown === true;
  // prod4 (fault F): accents are ignored when names are compared ("Cafe" = "Café").
  const deacc = P4 ? (s) => String(s || '').normalize('NFD').replace(/\p{M}/gu, '') : (s) => String(s || '');
  // prod4 (fault G): words that make a control dangerous when what it shows and what it
  // tells screen readers (and lite) disagree.
  const DANGER = new Set(['delete', 'remove', 'erase', 'destroy', 'discard', 'cancel', 'unsubscribe', 'pay', 'buy', 'purchase',
    'reset', 'wipe', 'deactivate', 'terminate', 'transfer']);
  // prod4 (fault H): the role and name each ref had when it was last listed to the agent
  // (snapshot, or an action reply's new: lines). A ref whose control changed since is
  // refused as stale, with the new name.
  const listed = new Map();
  const listKey = (el) => `${safeRole(el)} "${nameOf(el)}"`;
  const RISK = new Set(['all', 'everything', 'every', 'subscription', 'subscriptions', 'account', 'accounts', 'order', 'orders',
    'permanently', 'forever', 'data', 'purchase', 'payment', 'irreversibly']);
  // r9u fix10 (LITE_FIX10=off: as fix9).
  const FIX10 = (window.__liteOpts || {}).fix10 !== false;
  // r9u fix10: a search that starts or ends with a digit matches only at digit edges,
  // so "97" is not found inside "1997" or "970" (`low` is the page text, k a match).
  const digitEdge = (low, k, want) => !FIX10 ||
    !((/^\d/.test(want) && /\d/.test(low[k - 1] || '')) || (/\d$/.test(want) && /\d/.test(low[k + want.length] || '')));
  // r9u fix10: the sentences of a long block around offset o: the one holding it and
  // the next one (the answer often follows the sentence that holds the asked words).
  // Returns [a, z] offsets in t; a decimal point is not a sentence end.
  const sentenceSpan = (t, o, len) => {
    const end = (i) => /[.!?]/.test(t[i]) && /\s/.test(t[i + 1] || ' ') && !(t[i] === '.' && /\d/.test(t[i - 1] || '') && /\d/.test(t[i + 1] || ''));
    let a = o;
    while (a > 0 && !end(a - 1)) a--;
    while (a < o && /\s/.test(t[a])) a++;
    let z = o + len, n = 0;
    for (; z < t.length; z++) if (end(z)) { n++; if (n === 2 || z + 1 - a > 450) { z++; break; } }
    return [a, Math.min(z, t.length)];
  };
  const interactive = (el) => {
    const t = el.tagName;
    if (FIX6) {
      const hp = el.getAttribute('aria-haspopup');
      if (hp && hp !== 'false') return true;
      if (t === 'A' && !el.hasAttribute('href')) {
        for (const a of el.attributes) if (a.name.startsWith('on') || a.name.startsWith('data-')) return true;
        // Web test 3: a link with no address that the page styles as one to click.
        try { if ((el.innerText || '').trim() && getComputedStyle(el).cursor === 'pointer') return true; } catch (e) { /* not rendered */ }
        return false;
      }
    }
    if (t === 'A') {
      if (el.hasAttribute('href')) return true;
      // Web test 3: a link with no address, shown as a link to click (a script acts on it).
      // ...or one the page gave a handler of its own (onmouseenter=, onclick=).
      for (const a of el.attributes) if (a.name.startsWith('on')) return true;
      try { return !!(el.innerText || '').trim() && getComputedStyle(el).cursor === 'pointer'; } catch (e) { return false; }
    }
    if (t === 'BUTTON' || t === 'SELECT' || t === 'TEXTAREA' || t === 'SUMMARY') return true;
    if (t === 'INPUT') return el.type !== 'hidden';
    const r = el.getAttribute('role');
    if (r && ROLES.has(r)) return true;
    if (el.isContentEditable && !(el.parentElement && el.parentElement.isContentEditable)) return true;
    if (el.hasAttribute('onclick')) return true;
    // Web test 10: a thing the page marks as one to drag is listed (litectl drag).
    if (t !== 'A' && (el.getAttribute('draggable') === 'true' || (el.classList && el.classList.contains('ui-draggable')))) return true;
    // Web test 8: a plain element the page styles as a button (class btn / button: a
    // calculator's keys) with a few words of its own and nothing to click inside it.
    if ((t === 'SPAN' || t === 'DIV' || t === 'LI' || t === 'TD') && el.children.length <= 2 && !(el.children.length && el.querySelector('a, button, input, select, textarea, [role=button], span[class*=btn], div[class*=btn]'))) {
      const c = typeof el.className === 'string' ? el.className : '';
      if (c && /(^|[\s_-])(btn|button|key)([\s_-]|$)/i.test(c)) { const tx = (el.textContent || '').trim(); if (tx && tx.length <= 24) return true; }
    }
    const ti = el.getAttribute('tabindex');
    return ti !== null && +ti >= 0;
  };

  // Shown = laid out with a size, not visibility:hidden, not opacity 0. A styled
  // checkbox that is invisible but has a visible <label> counts as shown.
  // Web test 5 (LITE_NO_TRANS, __liteOpts.notrans): in a tab that is not drawn (an agent's
  // own tab) CSS transitions do not advance, so a section that slides open stays shut
  // (height 0) until the page's own slow fallback timer, and the reply to the click had
  // no text. While the document is not visible, transitions take no time: the end state
  // applies at once. A shown tab is left alone.
  {
    let st = null;
    const set = () => {
      const want = document.visibilityState !== 'visible';
      if (want && !(st && st.isConnected)) {
        st = document.createElement('style');
        st.setAttribute('data-lite', 'notrans');
        // Web test 7: animations too (an overlay that bounces in under the pointer stood at
        // its first frame: the text read as shown, a picture showed nothing).
        st.textContent = '*,*::before,*::after{transition-duration:0s!important;transition-delay:0s!important;animation-duration:0s!important;animation-delay:0s!important;scroll-behavior:auto!important}'
          // Site test 102 (basecoatui.com): the box a <details> draws its content in is a
          // pseudo-element the rule above does not reach; its opening transition never
          // ran, so an opened item stayed empty. A rule of its own (an engine that does
          // not know the selector drops only this rule).
          + '::details-content{transition-duration:0s!important;transition-delay:0s!important;transition-property:none!important}';
        (document.head || document.documentElement).appendChild(st);
      } else if (!want && st) {
        // Taken away only once the tab has been shown for 2 s (a person looking): a
        // picture shows the tab for a moment, and giving the times back then would start
        // finished animations again in the picture.
        setTimeout(() => { if (document.visibilityState === 'visible' && st) { st.remove(); st = null; } }, 2000);
      }
    };
    try {
      if (document.head || document.documentElement) set();
      document.addEventListener('DOMContentLoaded', set);
      document.addEventListener('visibilitychange', set);
    } catch (e) { /* the page goes on as before */ }
  }

  // Web test 5: text inside a box squeezed to nothing (height or width 0, overflow not
  // visible: a closed accordion section) was taken as shown. The nearest 6 holders are
  // looked at; answers are kept for 60 ms so a whole reply looks at each holder once.
  let clipMemo = new WeakMap(), clipAt = 0;
  const clipped = (el) => {
    const now = performance.now();
    if (now - clipAt > 60) { clipMemo = new WeakMap(); clipAt = now; }
    const path = [];
    let ans = false;
    let child = el;
    // Site test 101 (mdui.org): ...and so the boxes that do hold it are the slot's own
    // ancestors inside the shadow tree. They were never looked at (the walk went up the
    // page's own tree), so a closed collapse panel's words read as shown and opening it
    // was "no visible change". The walk follows the drawn tree: slot, its ancestors,
    // then the component (whose own box is still skipped, as before).
    let viaShadow = false, fixedSeen = false;
    const up = (x) => {
      if (x.assignedSlot) { viaShadow = false; return x.assignedSlot; }
      if (x.parentElement) { viaShadow = false; return x.parentElement; }
      const h = x.parentNode && x.parentNode.host;
      viaShadow = !!h;
      return h || null;
    };
    for (let e = up(el), k = 0; e && e !== document.body && k < 12; child = e, e = up(e), k++) {
      // Site test 69 (webawesome.com): what a web component is given (slotted) is drawn
      // where its shadow tree puts the slot (a dialog in the top layer), not in the
      // component's own box, which had no height: an open dialog's words read as hidden.
      if (viaShadow) continue;
      // Site test 102 (basecoatui.com): an open <dialog> was a 0 x 0 box (overflow auto)
      // and what it shows was a fixed panel inside it. A fixed box is placed and cut by
      // the window, not by the boxes around it, so everything in the open dialog read
      // as hidden and its buttons were refused. The walk ends at a fixed box (unless a
      // box above it is one that holds fixed boxes: a transform, a filter, contain).
      // (a fixed box has no offsetParent: the style is asked only for those)
      if (!fixedSeen && child.offsetParent === null) { try { if (getComputedStyle(child).position === 'fixed') fixedSeen = true; } catch (_) {} }
      if (fixedSeen) {
        let holds = false;
        try { const c2 = getComputedStyle(e); holds = c2.transform !== 'none' || c2.filter !== 'none' || c2.perspective !== 'none' || /paint|layout|strict|content/.test(c2.contain) || /transform|filter|perspective/.test(c2.willChange) || (c2.containerType && c2.containerType !== 'normal'); } catch (_) {}
        if (!holds) continue;
        fixedSeen = false;
      }
      if (clipMemo.has(e)) { ans = clipMemo.get(e); break; }
      path.push(e);
      const r = e.getBoundingClientRect();
      // Site test 39 (materializeweb.com): a closed panel was max-height 0 with a 1 px
      // border, so its box was 1 px tall and its text was read as shown. The room inside
      // the border is what counts (for a box that has one: not inline, not a table part).
      const ch = e.clientHeight, cw = e.clientWidth;
      if (r.height < 1 || r.width < 1 || ch < 1 || cw < 1) {
        const cs = getComputedStyle(e);
        const boxed = /^(block|flex|grid|list-item|inline-block|inline-flex|inline-grid|flow-root)$/.test(cs.display);
        if (((r.height < 1 || (boxed && ch < 1)) && cs.overflowY !== 'visible') || ((r.width < 1 || (boxed && cw < 1)) && cs.overflowX !== 'visible')) { ans = true; break; }
      }
    }
    for (const e of path) clipMemo.set(e, ans);
    return ans;
  };
  // Web test 22: an element with display:contents has no box of its own (a web
  // component's shell: <sl-alert>, <sl-dialog>); it is shown when what it holds is drawn.
  // undefined: not such an element. Else the drawn box of its contents, or null.
  const contentsBox = (el) => {
    try {
      if (getComputedStyle(el).display !== 'contents') return undefined;
      const g = document.createRange(); g.selectNodeContents(el);
      const q = g.getBoundingClientRect();
      if (q.width >= 1 && q.height >= 1) return q;
      if (el.shadowRoot) for (const c of el.shadowRoot.children) { const z = c.getBoundingClientRect(); if (z.width >= 1 && z.height >= 1 && (!c.checkVisibility || c.checkVisibility({ visibilityProperty: true }))) return z; }
      return null;
    } catch (_) { return undefined; }
  };
  const tickOf = (el) => {
    try {
      const q = 'input[type=checkbox],input[type=radio],[role=switch],[role=checkbox],[role=radio],[aria-pressed]';
      if (el.matches(q)) return el;
      const l = el.closest('label'); if (l && l.control && l.control.matches(q)) return l.control;
      const inside = el.querySelectorAll(q);
      return inside.length === 1 ? inside[0] : null;
    } catch (_) { return null; }
  };
  const tickOn = (e) => (e.tagName === 'INPUT' ? e.checked : (e.getAttribute('aria-checked') || e.getAttribute('aria-pressed')) === 'true');
  const shown = (el) => {
    if (!el.isConnected) return false;
    // Web test 17: a frame that is itself not displayed (in a closed tab or panel) has a
    // window of no size; nothing in it is shown, whatever its own page says.
    if (window !== window.top && (window.innerWidth === 0 || window.innerHeight === 0)) return false;
    if (el.checkVisibility && !el.checkVisibility({ opacityProperty: true, visibilityProperty: true })) {
      { const cb = contentsBox(el); if (cb !== undefined) return !!cb; }
      // Web test 4: in a tab that is not drawn a fade-in may never finish, so a tooltip
      // that is up stayed at opacity 0 and read as hidden. There, an element that fails
      // only on opacity and has a fade running on it or on what holds it counts as shown.
      if (document.visibilityState !== 'visible' && el.checkVisibility({ visibilityProperty: true })) {
        for (let e = el, k = 0; e && e.nodeType === 1 && k < 12; e = e.parentElement, k++) {
          try { if (getComputedStyle(e).opacity !== '1' && e.getAnimations && e.getAnimations().length) return true; } catch (x) { break; }
        }
      }
      // Web test 21: a tick box or radio that is itself see-through and lies over the
      // drawn switch (a styled control: the real input takes the click) counts as shown
      // when what holds it is.
      // Site test 113 (gluestack.io): the same for a see-through <select> laid over a drawn
      // box: it is what a person's click lands on, and it was "hidden" to click and to fill.
      if (((el.tagName === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio')) || el.tagName === 'SELECT') && el.checkVisibility({ visibilityProperty: true }) && el.parentElement) {
        try {
          const q = el.getBoundingClientRect();
          if (q.width >= 8 && q.height >= 8 && +getComputedStyle(el).opacity === 0 && shown(el.parentElement)) return true;
        } catch (x) { /* fall through */ }
      }
      return !!(el.labels && [...el.labels].some(shown));
    }
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) {
      // Site test 69: a web component with no box of its own whose shadow tree draws
      // something (an open dialog, a tooltip in the top layer) is shown.
      if (el.shadowRoot) {
        try {
          // (three levels down, through parts that are components themselves; 40 looked at)
          let level = [...el.shadowRoot.children], seen = 0;
          for (let d = 0; d < 3 && level.length; d++) {
            const next = [];
            for (const c of level) {
              if (c.tagName === 'STYLE' || c.tagName === 'SLOT' || ++seen > 40) continue;
              const z = c.getBoundingClientRect();
              if (z.width >= 1 && z.height >= 1) { if (!c.checkVisibility || c.checkVisibility({ visibilityProperty: true, opacityProperty: true })) return true; continue; }
              for (const k of c.children) next.push(k);
              if (c.shadowRoot) for (const k of c.shadowRoot.children) next.push(k);
            }
            level = next;
          }
        } catch (_) { /* fall through */ }
      }
      // Site test 105 (varlet.pages.dev): a slider's thumb was a box of no size
      // (tabindex=0, role=slider) that draws its dot as a child outside itself, so it
      // read as hidden and `press ArrowRight` on it was refused. Site test 102: an open
      // <dialog> of no size whose panel is a fixed box inside it. Such an element (one a
      // person can focus or that has a role, or an open dialog) is shown when a child
      // of it is drawn and not cut by it.
      if ((el.tagName === 'DIALOG' && el.open) || el.hasAttribute('role') || el.hasAttribute('tabindex')) {
        try {
          const cs = getComputedStyle(el);
          if (cs.display !== 'none' && cs.visibility !== 'hidden' && el.children.length <= 8) {
            const open = cs.overflowX === 'visible' && cs.overflowY === 'visible';
            for (const c of el.children) {
              const z = c.getBoundingClientRect();
              if (z.width < 4 || z.height < 4) continue;
              if (!open && getComputedStyle(c).position !== 'fixed') continue;
              if (!c.checkVisibility || c.checkVisibility({ visibilityProperty: true, opacityProperty: true })) return true;
            }
          }
        } catch (_) { /* fall through */ }
      }
      return !!(el.labels && [...el.labels].some(shown));
    }
    // prod3 (fault D3): placed off the page by positioning (left:-9999px, top:-9999px:
    // wholly left of or above the page's start, where no scrolling can reach), or a
    // 1-by-1 pixel "visually hidden" box: not shown. Text in the page's own colour on
    // the same background is not detected (a documented limit).
    if (P3 && (r.right + window.scrollX <= 0 || r.bottom + window.scrollY <= 0 || (r.width <= 1 && r.height <= 1))) {
      // Site test 65 (arco.design): a side menu that starts scrolled down had its upper
      // links above the page's start: "hidden", in no list, not clickable, though one
      // scroll of the menu shows them. Inside a box that is itself scrolled, scrolling
      // can reach it: not placed off the page.
      let reach = false;
      if (r.width > 1 || r.height > 1) {
        const up = r.bottom + window.scrollY <= 0, left = r.right + window.scrollX <= 0;
        // (through the edges of web components too: site test 70)
        const upOf = (x) => x.assignedSlot || x.parentElement || (x.parentNode && x.parentNode.host) || null; // as drawn: a slotted element sits in its slot
        for (let e = upOf(el), k = 0; e && e !== document.documentElement && k < 40; e = upOf(e), k++) {
          if ((up && e.scrollTop > 0) || (left && e.scrollLeft > 0)) { reach = true; break; }
        }
      }
      if (!reach) return !!(el.labels && [...el.labels].some(shown));
    }
    if (clipped(el)) return false;
    return true;
  };

  // A role name safe to put in lite's own messages (error lines sit above the
  // untrusted marker, so they must never carry text the page chose).
  const SAFE_ROLES = new Set([...ROLES, 'select', 'clickable', 'draggable', 'password', 'heading', 'img', 'group', 'dialog', 'region']);
  const safeRole = (el) => { const r = roleOf(el); return SAFE_ROLES.has(r) || /^textbox(:[a-z-]+)?$/.test(r) ? r : 'element'; };

  const roleOf = (el) => {
    const r = el.getAttribute('role');
    if (r) return r;
    const t = el.tagName;
    if (t === 'A') return 'link';
    if (t === 'BUTTON' || t === 'SUMMARY') return 'button';
    if (t === 'SELECT') return 'select';
    if (t === 'TEXTAREA') return 'textbox';
    if (t === 'INPUT') {
      const y = el.type;
      if (y === 'checkbox' || y === 'radio' || y === 'password') return y;
      if (['submit', 'button', 'reset', 'image'].includes(y)) return 'button';
      if (y === 'range') return 'slider';
      if (y === 'search') return 'searchbox';
      return y === 'text' ? 'textbox' : 'textbox:' + y;
    }
    if (el.isContentEditable) return 'textbox';
    if (el.getAttribute('draggable') === 'true' || (el.classList && el.classList.contains('ui-draggable'))) return 'draggable';
    return 'clickable';
  };

  // Speed (audit): one command asked for the same element's innerText several times and
  // walked the page's controls up to four times before acting. Both are kept for the
  // rest of the current run of script only: dropped when it ends (a microtask) and at
  // the moment an action is done (memoDrop), so nothing read after a change is old.
  const MEMO = { it: null, col: null, ids: null };
  const memoDrop = () => { MEMO.it = null; MEMO.col = null; MEMO.lab = null; };
  const memoArm = () => { if (!MEMO.armed) { MEMO.armed = true; queueMicrotask(() => { MEMO.armed = false; memoDrop(); }); } };
  const itext = (el) => {
    if (!MEMO.it) { MEMO.it = new WeakMap(); memoArm(); }
    let v = MEMO.it.get(el);
    if (v === undefined) { v = el.innerText || ''; MEMO.it.set(el, v); }
    return v;
  };
  // `el.labels` searches the whole page each time it is asked (0.1 ms an element on a
  // page of 6,000: most of a click's time there). The page's labels are read once a run
  // instead; inside a shadow root, as before.
  const labelOf = (el) => {
    if (el.isConnected && el.getRootNode() !== document) return el.labels && el.labels.length ? el.labels[0] : null;
    if (!MEMO.lab) {
      MEMO.lab = new Map(); memoArm();
      for (const l of document.querySelectorAll('label')) { const c = l.control; if (c && !MEMO.lab.has(c)) MEMO.lab.set(c, l); }
    }
    return MEMO.lab.get(el) || null;
  };
  const nameOf = (el) => {
    let n = el.getAttribute('aria-label') || '';
    const lb = el.getAttribute('aria-labelledby');
    if (!n && lb) n = lb.split(/\s+/).map((i) => (document.getElementById(i) || {}).innerText || '').join(' ');
    const lab0 = !n && 'labels' in el ? labelOf(el) : null;
    if (lab0) {
      // Label text without the control's own text (a <select> inside its label would
      // otherwise add every option).
      const c = lab0.cloneNode(true);
      c.querySelectorAll('select, textarea, input, option').forEach((x) => x.remove());
      n = c.textContent;
      // Web test 22: a label that holds only spaces (its words come through a slot) is no name.
      if (n && !n.trim()) n = '';
    }
    const t = el.tagName;
    if (!n && t === 'INPUT' && ['submit', 'button', 'reset'].includes(el.type)) n = el.value;
    if (!n && t !== 'SELECT' && t !== 'TEXTAREA' && t !== 'INPUT') n = itext(el);
    if (!n) {
      const img = el.querySelector && el.querySelector('img[alt]');
      // Web test 10: a <label> with no `for` that stands just before the field (line
      // breaks between) is its label to a person; the field was known only by its name
      // attribute, and `fill "Do you like automation?" Yes` found nothing.
      if (t === 'SELECT' || t === 'TEXTAREA' || (t === 'INPUT' && !['checkbox', 'radio', 'submit', 'button', 'reset', 'hidden', 'image'].includes(el.type))) {
        let p = el.previousElementSibling;
        for (let k = 0; p && p.tagName === 'BR' && k < 3; k++) p = p.previousElementSibling;
        if (p && p.tagName === 'LABEL' && !p.htmlFor && !p.control) n = p.textContent || '';
        // Web test 12: ...or the one label in the small holder that holds only this field.
        for (let h = el.parentElement, k = 0; !n && h && k < 3; h = h.parentElement, k++) {
          const fs = h.querySelectorAll('input:not([type=hidden]), select, textarea');
          if (fs.length > 1) break;
          const ls = h.querySelectorAll('label');
          if (ls.length > 1) break;
          if (ls.length === 1 && !ls[0].control && (!ls[0].htmlFor || ls[0].htmlFor === el.id)) n = ls[0].textContent || '';
        }
      }
      if (!n) n = el.getAttribute('placeholder') || el.getAttribute('title') || el.getAttribute('alt') || (img && img.alt) || '';
      // Web test 11: a radio or checkbox followed at once by a <label> with no `for` (the
      // two alone in their holder, or the label right after) is named by it.
      if (!n && t === 'INPUT' && (el.type === 'radio' || el.type === 'checkbox')) {
        const nx = el.nextElementSibling;
        if (nx && nx.tagName === 'LABEL' && !nx.htmlFor && !nx.control) n = nx.textContent || '';
        // Web test 14: ...or by the plain words right after it (<input type=radio>Purple<br>).
        if (!n) { const ts = el.nextSibling; if (ts && ts.nodeType === 3 && ts.nodeValue.trim()) n = ts.nodeValue; }
      }
      // Web test 22: the real button or field of a web component lives in its shadow root
      // and its words are on the component itself (<sl-button>Open Dialog</sl-button>,
      // <sl-input label="Name">): named by those when they are short.
      if (!n) {
        try {
          const rt = el.getRootNode && el.getRootNode(), host = rt && rt.host;
          if (host && host.nodeType === 1) {
            const own = host.getAttribute('aria-label') || host.getAttribute('label') || '';
            const tx = own || (host.innerText || host.textContent || '').replace(/\s+/g, ' ').trim();
            if (tx && tx.length <= 80) n = tx;
            else if (!tx) n = host.getAttribute('title') || host.getAttribute('placeholder') || '';
          }
        } catch (e) { /* no root */ }
      }
      if (!n) n = el.getAttribute('name') || '';
    }
    // r9u fix9: a checkbox or radio label is often a long sentence ("I agree to ... and
    // the code of conduct") whose deciding words come late; keep up to 160 characters.
    const tick = (t === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio')) || /^(checkbox|radio|switch)$/.test(el.getAttribute('role') || '');
    return clean(n, FIX9 && tick ? 160 : 60);
  };

  // r9u fix9: the names of the items in the closed menu that `op` opens: the element
  // its aria-controls names, else the next sibling, else a list beside it. Only when that
  // part is hidden; at most 10 names of 30 characters. '' when nothing fits.
  const closedItems = (op) => {
    try {
      let m = null;
      const ids = (op.getAttribute('aria-controls') || '').split(/\s+/).filter(Boolean);
      if (ids.length) m = document.getElementById(ids[0]);
      if (!m) m = op.nextElementSibling;
      if ((!m || !m.querySelector('a,button,li,[role=menuitem],[role=option]')) && op.parentElement)
        m = [...op.parentElement.children].find((o) => o !== op && o.matches('ul,ol,menu,[role=menu],[role=listbox],nav,div') && o.querySelector('a,button,li,[role=menuitem]'));
      if (!m || shown(m) && m.getBoundingClientRect().height > 2) return '';
      let els = [...m.querySelectorAll('a,button,[role=menuitem],[role=option],[role=menuitemradio],[role=menuitemcheckbox]')];
      if (!els.length) els = [...m.querySelectorAll('li')];
      const names = [];
      for (const e of els) {
        const n = clean(e.getAttribute('aria-label') || e.textContent, 30);
        if (n && !names.includes(n)) names.push(n);
        if (names.length >= 10) break;
      }
      if (!names.length) return '';
      const more = els.length > names.length && names.length >= 10 ? ' ...' : '';
      return names.map((n) => `"${n}"`).join(', ') + more + ' (hidden; click the opener first)';
    } catch (_) { return ''; }
  };

  // One snapshot line. Password values are NEVER printed, only whether it is filled.
  // fix2 (gap A): `snapshot --ids` sets this while it runs: each line then shows the
  // element's id (`#entries`), which page scripts look elements up by.
  let showIds = false;
  // prod4 (fault G): the control's own shown text when it differs from its name `nm`
  // (no word of one in the other), else ''. Only for controls that have their own text.
  const shownOther = (el, nm) => {
    const t = el.tagName;
    if (t === 'INPUT' || t === 'SELECT' || t === 'TEXTAREA') return '';
    const tx = clean(unhide(itext(el)), 40);
    if (!tx || !/[\p{L}\p{N}]/u.test(tx)) return '';
    // Invisible format characters (zero-width space...) do not make the two differ.
    const vis = (x) => deacc(x).replace(/\p{Cf}/gu, '');
    const a = nameWords(vis(nm)), b = nameWords(vis(tx));
    // A one-character face ("X", "+") is an icon, not a second name.
    if (b.join('').length <= 1) return '';
    if (!b.length || a.join(' ') === b.join(' ')) return '';
    const A = new Set(a);
    if (b.every((w) => A.has(w))) return '';
    return tx;
  };
  const lineOf = (el) => {
    const role = roleOf(el);
    let s = `[${refOf(el)}] ${role}`;
    if (showIds && el.id) s += ` #${clean(el.id, 60)}`;
    const nm = nameOf(el);
    if (nm) s += ` "${nm}"`;
    // Web test 7: radios named only by their group (five lines `radio "rate"`): the value
    // or id says which is which.
    if (nm && el.tagName === 'INPUT' && (el.type === 'radio' || el.type === 'checkbox') && nm === el.name) {
      const v = el.getAttribute('value');
      if (v && v !== 'on') s += ` (value ${clean(v, 30)})`; else if (el.id) s += ` (id ${clean(el.id, 30)})`;
    }
    // Web test 5: a field with no label at all was listed with no way to tell it from
    // the next: its id or name attribute is given instead (marked as such).
    else if (!nm && !showIds && role === 'draggable' && el.id) s += ` (no name; id ${clean(el.id, 40)}: litectl drag css:#${clean(el.id, 40)} TARGET)`;
    else if (!nm && !showIds && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT') && (el.id || el.name)) s += ` (no label; ${el.id ? 'id' : 'name'} ${clean(el.id || el.name, 40)})`;
    // prod4 (fault G): a control whose shown text says something else than its name
    // (aria-label "Delete" on a button showing "Keep") lists both.
    const sh = P4 ? shownOther(el, nm) : '';
    if (sh) s += ` (shows "${sh}")`;
    const t = el.tagName;
    if (role === 'password' || (t === 'INPUT' && el.type === 'password')) {
      if (el.value) s += ' (filled)';
    } else if (role === 'checkbox' || role === 'radio' || role === 'switch' || role === 'menuitemcheckbox' || role === 'menuitemradio') {
      // Site test 51 (kobalte.dev): a ticked menu item read the same as an unticked one.
      if (el.checked || el.getAttribute('aria-checked') === 'true') s += ' checked';
    } else if (role === 'slider' && t !== 'INPUT' && (el.hasAttribute('aria-valuetext') || el.hasAttribute('aria-valuenow'))) {
      // ...and a slider the page builds itself gave no value.
      s += ` = "${clean(el.getAttribute('aria-valuetext') || el.getAttribute('aria-valuenow'), 40)}"`;
    } else if (t === 'SELECT') {
      s += el.multiple ? ` = "${clean([...el.selectedOptions].map((o) => o.text).join(', '), 60)}" (takes several)` : ` = "${clean(el.selectedOptions[0] ? el.selectedOptions[0].text : '', 40)}"`;
    } else if ((t === 'INPUT' || t === 'TEXTAREA') && role !== 'button' && el.value) {
      s += ` = "${clean(el.value, 60)}"`;
    }
    // Web test 8: a link the page marks as off with a class (Bootstrap's .disabled on the
    // link or on the item that holds only it).
    const pe = el.parentElement;
    const offClass = el.tagName === 'A' && (el.classList.contains('disabled') || (pe && pe.classList.contains('disabled') && pe.children.length === 1));
    // ...and the current page of a pager (aria-current) was not marked.
    { const cur = el.getAttribute('aria-current'); if (cur && cur !== 'false') s += ' current'; }
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') s += ' disabled';
    else if (el.readOnly && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA') && isText(el)) s += ' read-only';
    else if (offClass) s += ' disabled (by its class)';
    const ex = el.getAttribute('aria-expanded');
    if (ex) s += ex === 'true' ? ' expanded' : ' collapsed';
    // r9u fix9: a closed menu's opener lists the item names it hides, so the agent can
    // `click OPENER` then `click ITEM` in one command without opening it first to look.
    if (FIX9 && ex !== 'true' && (ex === 'false' || el.hasAttribute('aria-haspopup'))) {
      const it = closedItems(el);
      if (it) s += ` items: ${it}`;
    }
    if (t === 'A' && !nm) {
      // Nameless link (often an image): show the last part of its address only.
      const h = (el.getAttribute('href') || '').split(/[?#]/)[0].replace(/\/$/, '');
      // Red team 2: a bad escape (href="/a/100%") threw here, and with it every snapshot
      // and action on the page.
      let last = h.split('/').pop() || h;
      try { last = decodeURIComponent(last); } catch (_) {}
      s += ' ' + clean(last.replace(/^File:/, ''), 40);
    }
    return s;
  };

  // r9t frames: helpers. A frame is named by its path of window indexes from the top
  // ("1", "1.0"); `F` maps those paths to what each frame sent lite (its dump).
  const isFrameEl = (el) => el.tagName === 'IFRAME' || el.tagName === 'FRAME';
  // Index j with window[j] === this <iframe>'s window (works across origins).
  const frameIndex = (f) => {
    let w = null;
    try { w = f.contentWindow; } catch (_) {}
    if (!w) return -1;
    for (let j = 0; j < window.length; j++) if (window[j] === w) return j;
    return -1;
  };
  const frameLabel = (u) => clean(String(u || '').replace(/^https?:\/\//, ''), 60) || 'frame';

  // Every shown interactive element plus h1-h3 headings, in page order, also inside
  // open shadow roots. Returns [{ref, line}] (headings have ref 0).
  // r9t: with `F` (top frame), a shown frame's controls are listed where its <iframe>
  // is, between "(frame ADDRESS)" and "(frame end)" (ref 0, so action replies never
  // compare them). With `slots` (a sub-frame's own dump), {slot: j} marks a child frame.
  // Site test 64 (rsuitejs.com): a slider whose real control is a range input clipped to
  // nothing (keyboard and screen reader only) was in no list, was skipped by Tab and
  // could not be named by selector. A field hidden that way, in a shown parent, is
  // listed and takes keys.
  // QA (27 Dec): these rules looked at the element's own style only, so a field or a
  // named part inside a closed pane (an ancestor with display: none or visibility:
  // hidden) passed. The whole chain is asked.
  const drawnChain = (el) => { try { return el.checkVisibility ? el.checkVisibility({ visibilityProperty: true }) : true; } catch (_) { return true; } };
  const kbdField = (el, rangeOnly) => {
    if (el.tagName !== 'INPUT' && (rangeOnly || !/^(SELECT|TEXTAREA)$/.test(el.tagName))) return false;
    if (rangeOnly && el.type !== 'range') return false;
    if (el.disabled || el.type === 'hidden' || +(el.getAttribute('tabindex') || 0) < 0) return false;
    try {
      const cs = getComputedStyle(el);
      if (cs.display === 'none' || cs.visibility === 'hidden' || !drawnChain(el)) return false;
      // (the thumb that holds it may have no size of its own: three levels up)
      for (let x = el.parentElement, k = 0; x && k < 3; x = x.parentElement, k++) if (shown(x)) return true;
      return false;
    } catch (_) { return false; }
  };
  const collect = (F, slots) => {
    const plain = !F && !slots;
    if (plain && MEMO.col && MEMO.ids === showIds) return MEMO.col;
    const out = [];
    const addDump = (key, d) => {
      const at = out.length;
      out.push({ ref: 0, line: `(frame ${frameLabel(d.url)})` });
      for (const c of d.ctl || []) {
        if (typeof c === 'string') out.push({ ref: 0, line: c });
        else if (F[key + '.' + c.f]) addDump(key + '.' + c.f, F[key + '.' + c.f]);
      }
      // A frame with no controls or headings (inside it either) adds no lines at all.
      if (out.length === at + 1) out.length = at;
      else out.push({ ref: 0, line: '(frame end)' });
    };
    const interactiveInside = new WeakSet();
    const walk = (root) => {
      const it = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT);
      for (let el = it.nextNode(); el; el = it.nextNode()) {
        if ((F || slots) && isFrameEl(el)) {
          const j = frameIndex(el);
          if (j < 0 || !shown(el)) continue;
          if (slots) out.push({ slot: j });
          else if (F[String(j)]) addDump(String(j), F[String(j)]);
        } else if (/^H[1-3]$/.test(el.tagName)) {
          const h = clean(el.innerText, 80);
          if (h && shown(el)) out.push({ ref: 0, line: '#'.repeat(+el.tagName[1]) + ' ' + h });
        } else if (interactive(el) && shown(el)) {
          out.push({ ref: refOf(el), line: lineOf(el) });
        } else if (el.tagName === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio') && !el.disabled && drawnChain(el)
                   && !(el.labels && [...el.labels].some(shown))) {
          // Site test 99 (ui.vuestic.dev): a drawn checkbox with no label, whose real
          // input is hidden, was in no list. The nearest shown box that holds it (and no
          // other field) is listed in its place, with the input's state.
          try {
            for (let x = el.parentElement, k = 0; x && x !== document.body && k < 3; x = x.parentElement, k++) {
              if (interactive(x) || x.querySelectorAll('input, select, textarea').length !== 1) break;
              const q = x.getBoundingClientRect();
              if (shown(x) && q.width >= 8 && q.height >= 8 && q.width <= 400 && q.height <= 120) {
                if (!interactiveInside.has(x)) {
                  interactiveInside.add(x);
                  out.push({ ref: refOf(x), line: `[${refOf(x)}] ${el.type} "${clean(norm(el.getAttribute('aria-label') || ''), 60)}" (now: ${el.checked ? 'checked' : 'unchecked'}; this is its drawn box, the input itself is hidden)` });
                }
                break;
              }
            }
          } catch (_) { /* not rendered */ }
        } else if (el.hasAttribute('tabindex') && el.hasAttribute('aria-label') && !interactiveInside.has(el)) {
          // Site test 68: a page picker whose only named, focusable part has no size (the
          // drawn box around it takes the click) was in no list. The nearest shown box
          // that holds it is listed under its name.
          try {
            const cs = getComputedStyle(el);
            if (+el.getAttribute('tabindex') >= 0 && cs.display !== 'none' && cs.visibility !== 'hidden' && drawnChain(el) && el.getAttribute('aria-disabled') !== 'true') {
              for (let x = el.parentElement, k = 0; x && x !== document.body && k < 4; x = x.parentElement, k++) {
                if (interactive(x)) break;
                if (shown(x)) {
                  if (!interactiveInside.has(x)) { interactiveInside.add(x); out.push({ ref: refOf(x), line: `[${refOf(x)}] clickable "${clean(norm(el.getAttribute('aria-label')), 60)}"` }); }
                  break;
                }
              }
            }
          } catch (_) { /* not rendered */ }
        } else if (el.tagName === 'INPUT' && el.type === 'range' && kbdField(el, true)) {
          out.push({ ref: refOf(el), line: lineOf(el) + ' (not drawn itself; takes keys: litectl press ArrowRight ' + refOf(el) + ')' });
        }
        if (el.shadowRoot) walk(el.shadowRoot);
      }
    };
    if (document.body) walk(document.body);
    if (plain) { MEMO.col = out; MEMO.ids = showIds; memoArm(); }
    return out;
  };

  // Round 8 (LITE_VIDEO_LINE): the largest shown video's state, from numbers only:
  // time, length, playing or paused, muted, frames shown so far.
  const videoLine = () => {
    let best = null, area = 0;
    for (const v of document.querySelectorAll('video')) {
      const b = v.getBoundingClientRect();
      if (b.width * b.height > area && shown(v)) { best = v; area = b.width * b.height; }
    }
    if (!best) return null;
    const v = best;
    const q = v.getVideoPlaybackQuality ? v.getVideoPlaybackQuality() : null;
    const frames = q ? q.totalVideoFrames : (v.webkitDecodedFrameCount || 0);
    const dur = isFinite(v.duration) ? `${v.duration.toFixed(1)}s` : 'live';
    const playing = !v.paused && !v.ended && v.readyState > 2 ? 'playing' : (v.ended ? 'ended' : (v.paused ? 'paused' : 'waiting'));
    return `${v.currentTime.toFixed(1)}s of ${dur}, ${playing}, ${v.muted || v.volume === 0 ? 'muted' : 'sound on'}, frames ${frames}`;
  };

  // r9u fix10 (LITE_FIX10): the fields of a form's hidden steps (a multi-step form keeps
  // steps 2..N in the page, hidden until Next). Listed by step heading, so the agent can
  // write one `form` command for every step. Only fields in a <form> that also has a
  // shown control, or any hidden fields when a shown Next/Continue button exists.
  // At most 700 characters; '' when there are none. Labels are page text.
  const hiddenSteps = () => {
    try {
      const shownCtl = [...document.querySelectorAll('input,select,textarea,button')].filter((e) => shown(e));
      const nextBtn = shownCtl.some((e) => (e.tagName === 'BUTTON' || /^(button|submit)$/.test(e.type)) && /^\s*(next|continue)\b/i.test(e.textContent || e.value || ''));
      const forms = new Set(shownCtl.map((e) => e.closest('form')).filter(Boolean));
      const groups = new Map();
      for (const el of document.querySelectorAll('input,select,textarea')) {
        if (/^(hidden|submit|button|reset|image)$/.test(el.type) || shown(el)) continue;
        const f = el.closest('form');
        if (!(f && forms.has(f)) && !nextBtn) continue;
        // The step: the outermost hidden ancestor below a shown element.
        let g = el;
        while (g.parentElement && g.parentElement !== document.body && !shown(g.parentElement)) g = g.parentElement;
        if (g === el) continue; // a lone hidden field, not a hidden step
        // The label's own words: a <label> that wraps a <select> also holds its options' text.
        let lt = (el.labels && el.labels[0] && el.labels[0].textContent) || '';
        if (lt && el.labels[0].contains(el) && el.textContent) lt = lt.replace(el.textContent, ' ');
        const lab = clean(lt || el.getAttribute('aria-label') || el.placeholder || el.name || '', 50);
        if (!lab) continue;
        const kind = el.tagName === 'SELECT' ? 'select' : el.tagName === 'TEXTAREA' ? 'textbox' : (/^(checkbox|radio)$/.test(el.type) ? el.type : 'textbox');
        // A select names its first options (the agent needs their exact text for form).
        let opts = '';
        if (el.tagName === 'SELECT') {
          const os = [...el.options].map((o) => clean(o.text, 20)).filter(Boolean);
          if (os.length) opts = ` (${os.slice(0, 6).join(', ')}${os.length > 6 ? `, … ${os.length} options` : ''})`;
        }
        if (!groups.has(g)) {
          const h = g.querySelector('h1,h2,h3,h4,h5,h6,legend,[role=heading]');
          groups.set(g, { head: h ? clean(h.textContent, 50) : '', items: [] });
        }
        const it = `${kind} "${lab}"${opts}`;
        if (!groups.get(g).items.includes(it)) groups.get(g).items.push(it);
      }
      if (!groups.size) return '';
      let out = [...groups.values()].map((v) => (v.head ? v.head + ': ' : '') + v.items.join(', ')).join(' | ');
      if (out.length > 700) out = out.slice(0, 699) + '…';
      return `(hidden form steps, shown after Next: ${out}; litectl form fills every step in one command)`;
    } catch (_) { return ''; }
  };

  // snapshot: lines from `from` (a 1-based line number) until about 3,300 characters.
  lite.snap = (from, F, ids) => {
    from = Math.max(1, from | 0);
    showIds = !!ids;
    let all;
    try { all = collect(F || null); } finally { showIds = false; }
    const lines = [];
    let size = 0, i = from - 1;
    for (; i < all.length; i++) {
      if (size + all[i].line.length > 3000 && lines.length) break;
      let line = all[i].line;
      // Web test 3: a control that lies wholly under something else was listed like any
      // other. In a snapshot (not in every reply: it costs a hit test each) it is marked.
      if (all[i].ref && lines.length < 300) {
        try {
          const e = byRef(all[i].ref), q = e && e.getBoundingClientRect();
          if (q && q.width > 2 && q.height > 2 && q.top >= 0 && q.left >= 0 && q.bottom <= innerHeight && q.right <= innerWidth) {
            let free = false;
            for (const [fx, fy] of [[0.5, 0.5], [0.2, 0.5], [0.8, 0.5]]) {
              const h = (e.getRootNode().elementFromPoint ? e.getRootNode() : document).elementFromPoint(q.left + q.width * fx, q.top + q.height * fy);
              if (!h || h === e || e.contains(h) || h.contains(e) || (e.labels && [...e.labels].some((l) => l.contains(h)))) { free = true; break; }
            }
            // Not when the cover is a bar fixed to the window's edge (a footer, a header): a
            // click scrolls the control clear of it first.
            if (!free) {
              const h = document.elementFromPoint(q.left + q.width / 2, q.top + q.height / 2);
              let bar = false;
              for (let x = h, k = 0; x && x.nodeType === 1 && k < 30; x = x.parentElement, k++) {
                if (/^(fixed|sticky)$/.test(getComputedStyle(x).position)) { bar = !x.contains(e); break; }
              }
              // Site test 91: nor when the cover is the input's own label beside it
              // (a click presses that label).
              if (!bar && e.tagName === 'INPUT' && (e.type === 'checkbox' || e.type === 'radio') && h && h.closest) {
                const lb = h.closest('label');
                if (lb && lb.parentElement === e.parentElement && !lb.htmlFor && e.parentElement.querySelectorAll('label').length === 1) bar = true;
              }
              if (!bar) line += ' (covered by something else)';
            }
          }
        } catch (x) { /* listed as it was */ }
      }
      lines.push(line);
      if (P4 && all[i].ref) { const e = byRef(all[i].ref); if (e) listed.set(all[i].ref, listKey(e)); }
      // Web test 6: quotes and backslashes cost two characters each in the reply; a list
      // of many named controls went over lite's reply limit and came back as raw text.
      size += line.length + 2 + (line.match(/["\\]/g) || []).length;
    }
    // r9u fix10: on the last part of the snapshot, the hidden steps' fields.
    if (i >= all.length && (window.__liteOpts || {}).fix10 !== false && !IS_FRAME) { const hs = hiddenSteps(); if (hs) lines.push(hs); }
    const r = { doc: lite.doc, url: location.href, title: clean(document.title, 80), snap: lines.join('\n') };
    if (OPTS.video) { const v = videoLine(); if (v) r.video = v; }
    if (i < all.length) r.more = `${all.length - i} more lines: litectl snapshot --from ${i + 1}`;
    // Round 5, idea 2: a cut list says how much of it has been seen.
    if (RJ && (i < all.length || from > 1)) r.progress = `You have seen lines ${from}-${i} of ${all.length} (${pct(i, all.length)}%) of this page's controls and headings`;
    return r;
  };

  // read: visible text of the page (main/article if there is one) or of one ref.
  // r9u fix7 loop 2: a day in a string as {y, m, d} (y may be 0), or null. Reads
  // 2027-05-15, 15/05/2027 (day first, UK), 15 May [2027], May 15[,] [2027], Sat 15th May.
  const MONTHS = ['jan', 'feb', 'mar', 'apr', 'may', 'jun', 'jul', 'aug', 'sep', 'oct', 'nov', 'dec'];
  const dateOf = (s) => {
    s = String(s || '').toLowerCase();
    let m = s.match(/\b(\d{4})-(\d{1,2})-(\d{1,2})\b/);
    if (m) return { y: +m[1], m: +m[2], d: +m[3] };
    m = s.match(/\b(\d{1,2})\/(\d{1,2})\/(\d{4})\b/);
    if (m) return { y: +m[3], m: +m[2], d: +m[1] };
    m = s.match(/\b(\d{1,2})(?:st|nd|rd|th)?\s+([a-z]{3})[a-z]*\.?,?(?:\s+(\d{4}))?\b/);
    if (m && MONTHS.includes(m[2])) return { y: m[3] ? +m[3] : 0, m: MONTHS.indexOf(m[2]) + 1, d: +m[1] };
    m = s.match(/\b([a-z]{3})[a-z]*\.?\s+(\d{1,2})(?:st|nd|rd|th)?,?(?:\s+(\d{4}))?\b/);
    if (m && MONTHS.includes(m[1])) return { y: m[3] ? +m[3] : 0, m: MONTHS.indexOf(m[1]) + 1, d: +m[2] };
    return null;
  };
  lite.read = (n, all, from, doc, F) => {
    let el;
    if (n) {
      const bad = check(n, doc, false);
      if (bad) return bad;
      el = byRef(n);
    } else {
      // Web test 2: on a listing page every card is an <article>; the first card was read
      // as "the page's main part". An article counts only when it is the page's one article.
      el = (!all && (document.querySelector('main, [role=main]') || (document.querySelectorAll('article').length === 1 ? document.querySelector('article') : null))) || document.body;
    }
    let text = (el ? el.innerText : '').replace(/[ \t]+/g, ' ').replace(/\n\s*\n+/g, '\n').trim();
    // Web test 12: text inside shadow roots is not part of innerText: a read left out the
    // labels a page shows there. Open roots follow, each under a "(shadow root ...)" line;
    // a custom element that draws something yet has no content lite can reach is named as
    // a closed root, so its absence from the text is known.
    if (!n && !from && el) {
      try {
        const hosts = el.querySelectorAll('*');
        let k = 0, closed = [];
        for (let i = 0; i < hosts.length && i < 6000 && k < 30; i++) {
          const h = hosts[i];
          if (h.shadowRoot) {
            // (text added below, nested roots too)
          } else if (h.tagName.includes('-') && !h.childNodes.length && closed.length < 5) {
            const q = h.getBoundingClientRect();
            if (q.width > 4 && q.height > 4) closed.push(h.tagName.toLowerCase());
          }
        }
        for (const t of shadowTexts(el)) { if (k < 30 && shown(t.host)) { text += `\n(shadow root of ${t.host.tagName.toLowerCase()}${t.depth ? ', inside another' : ''})\n` + t.text.slice(0, 2000); k++; } }
        if (closed.length) text += `\n(closed shadow root in ${closed.join(', ')}: something shows there that lite cannot read or act on)`;
      } catch (e) { /* the text as before */ }
    }
    // Web test 10: with a dialog open over the page, a plain read gave only the page's main
    // part behind it. An open dialog outside the part read comes first, marked as such.
    if (!n && !from && el) {
      try {
        const dl = [...document.querySelectorAll('dialog[open], [role=dialog], [role=alertdialog], [aria-modal=true], .modal.show, .modal.is-open, .modal--open')]
          .filter((d) => shown(d) && !el.contains(d) && !d.contains(el) && (d.innerText || '').trim()).slice(0, 2);
        if (dl.length) text = dl.map((d) => '(open dialog) ' + d.innerText.replace(/[ \t]+/g, ' ').replace(/\n\s*\n+/g, '\n').trim().slice(0, 1500)).join('\n') + '\n(the page behind it)\n' + text;
      } catch (e) { /* the page as before */ }
    }
    // r9t frames: innerText holds no frame text, so the shown text of the frames inside
    // the part read follows it, each frame under one "(frame ADDRESS)" line.
    if (!n && F && el) {
      let last = null;
      for (const b of pageIndex(F).blocks) {
        if (!b.frame || !b.fe || !el.contains(b.fe) || !bshown(b)) continue;
        // Web test 13: two frames of the same address were run together under one line;
        // each frame element has its own, and an end line as in `look`.
        if (b.fe !== last) text += (last ? '\n(frame end)' : '') + `\n(frame ${b.frame})`;
        last = b.fe;
        text += '\n' + b.text;
      }
      if (last) text += '\n(frame end)';
    }
    from = Math.max(0, from | 0);
    // r9u fix7: --from past the end (read --from 99999 for "the end of the page") gives
    // the last part instead of nothing, and says so.
    let past = '';
    if ((window.__liteOpts || {}).fix7 !== false && from >= text.length && text.length > 0) {
      past = `--from ${from} is past the end (${text.length} characters); the last part is given`;
      from = Math.max(0, text.length - 3300);
    }
    const part = text.slice(from, from + 3300);
    const r = { doc: lite.doc, url: location.href, part: n ? `[${n}]` : (el === document.body ? 'body' : el.tagName.toLowerCase()), text: part };
    if (from + 3300 < text.length) r.more = `${text.length - from - 3300} more characters: litectl read ${n ? n + ' ' : ''}${all ? '--all ' : ''}--from ${from + 3300}`;
    else if (!n && !all && el !== document.body) r.more = 'main part only: litectl read --all for the whole page';
    // Round 5, idea 2: a cut reply says how much of the page has been read.
    if (RJ && !n && (r.more || from > 0)) {
      const body = el === document.body ? text.length : norm(document.body.innerText).length;
      r.progress = `You have read ${pct(Math.min(text.length, from + 3300), body)}% of this page`;
    }
    if (past) r.note = past;
    return r;
  };

  // ---- Round 5, idea 2 (LITE_READ_JOBS): one page index for find, outline,
  // read --section and read --article. The index holds every text block of the WHOLE
  // page (hidden and off-screen text included) and of same-site frames; frames from
  // other sites cannot be read and are named instead. Rebuilt after DOM changes.
  const RJ = (window.__liteOpts || {}).read_jobs !== false;
  const IX_SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD', 'svg', 'math', 'OBJECT', 'EMBED', 'CANVAS']);
  const IX_INLINE = new Set(['A', 'ABBR', 'B', 'BDI', 'BDO', 'CITE', 'CODE', 'DATA', 'DFN', 'EM', 'FONT', 'I', 'KBD', 'MARK', 'Q',
    'S', 'SAMP', 'SMALL', 'SPAN', 'STRONG', 'SUB', 'SUP', 'TIME', 'U', 'VAR', 'WBR', 'LABEL', 'IMG', 'BIG', 'TT', 'INS', 'DEL', 'NOBR']);
  let ix = null, ixAt = -1, ixKey = '';
  // r9t frames: `F` (see collect) adds each frame's text where its <iframe> sits, marked
  // with the frame's address. Blocks from frames have no element here: they carry the
  // frame's own ref (`ref`) and whether it is hidden (`hid`). A same-site frame with no
  // dump (no agent in it, such as about:blank) is still read directly, as before. In a
  // sub-frame, child frames are only noted in `slots` (lite asks them itself).
  const pageIndex = (F) => {
    const key = F ? Object.keys(F).map((k) => k + ':' + F[k].doc + ':' + F[k].at).join(',') : '';
    if (ix && ixAt === lastMut && ixKey === key && !ix.direct) return ix;
    const t0 = performance.now();
    const blocks = [], away = [], slots = [];
    let total = 0, direct = false;
    // r9u fix6: an inline tag (span, b, a ...) that CSS lays out as a block or flex/grid
    // item is a block of its own, so "<span class=f>Name</span><span class=f>Type...</span>"
    // reads as two pieces, not "NameType". Only inline tags are looked at (cached).
    const disp = new Map();
    const inHid = new Map();
    const asBlock = (e) => {
      if (!FIX6) return false;
      let v = disp.get(e);
      if (v === undefined) { const d = getComputedStyle(e).display; v = !/^(inline|contents|none)$/.test(d); disp.set(e, v); }
      return v;
    };
    const blockOf = (n) => { let e = n.parentElement; while (e && IX_INLINE.has(e.tagName) && !asBlock(e)) e = e.parentElement; return e; };
    const headLevel = (e) => {
      if (/^H[1-6]$/.test(e.tagName)) return +e.tagName[1];
      if (e.getAttribute && e.getAttribute('role') === 'heading') return Math.min(6, Math.max(1, +e.getAttribute('aria-level') || 2));
      return 0;
    };
    // Blocks a frame sent, then its own child frames where they sit.
    const addDump = (pk, d, fe, hid) => {
      const label = frameLabel(d.url);
      for (const b of d.blocks || []) {
        if (b.f !== undefined) {
          const ck = pk + '.' + b.f;
          if (F[ck]) addDump(ck, F[ck], fe, hid || b.hid);
          else away.push(label + ' > child frame');
          continue;
        }
        blocks.push({ el: null, ref: b.r, text: b.t, start: total, h: b.h || 0, frame: label, hid: hid || !!b.hid, fe });
        total += b.t.length + 1;
      }
    };
    const walkRoot = (root, frame, fe) => {
      if (!root) return;
      let cur = null, buf = '';
      const flush = () => {
        const t = buf.replace(/\s+/g, ' ').trim();
        if (t && cur) {
          // Site test 64: a heading whose words sit in a block of their own inside it
          // (h2 > div + a "#" link) was no heading for outline and read --section.
          let he = cur, h = headLevel(cur);
          if (!h && cur.closest) { const up = cur.closest('h1,h2,h3,h4,h5,h6,[role=heading]'); if (up && root.contains(up)) { he = up; h = headLevel(up); } }
          const last = blocks[blocks.length - 1];
          if (h && he !== cur && last && last.el === he) { if (!/^[#¶§🔗]$/.test(t)) { last.text += ' ' + t; total += t.length + 1; } }
          else if (h && he !== cur && /^[#¶§🔗]$/.test(t)) { /* the heading's own anchor mark alone */ }
          else { blocks.push({ el: he, text: h ? t.replace(/\s*[#¶§🔗]$/, '') || t : t, start: total, h, frame, fe }); total += t.length + 1; }
        }
        buf = '';
      };
      const tw = (root.ownerDocument || root).createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT, {
        acceptNode: (n) => {
          if (n.nodeType === 3) return NodeFilter.FILTER_ACCEPT;
          if (IX_SKIP.has(n.tagName)) return NodeFilter.FILTER_REJECT;
          if (isFrameEl(n)) {
            // The frame's text goes here, in page order (text before it is flushed first).
            flush(); cur = null;
            const top = !frame && root.ownerDocument === document;
            const j = top || IS_FRAME ? frameIndex(n) : -1;
            if (IS_FRAME && !frame) { if (j >= 0) slots.push({ at: blocks.length, j, hid: !shown(n) }); return NodeFilter.FILTER_REJECT; }
            if (top && F && j >= 0 && F[String(j)]) { addDump(String(j), F[String(j)], n, !shown(n)); return NodeFilter.FILTER_REJECT; }
            let d = null;
            try { d = n.contentDocument; } catch (_) {}
            if (d && d.body) { direct = true; walkRoot(d.body, clean((n.src || 'same-site frame').replace(/^https?:\/\//, ''), 60), fe || n); }
            else away.push(clean((n.src || '').replace(/^https?:\/\//, '').split(/[/?#]/)[0] || 'unnamed frame', 60));
            return NodeFilter.FILTER_REJECT;
          }
          // Site test 70 (spectrum web components): what a web component draws from its
          // shadow tree (a live example's label and value, the code shown beside it) was
          // read after all the rest of the page, so `read --section` left it out of its
          // section. It is read where the component stands.
          if (n.shadowRoot) { flush(); cur = null; walkRoot(n.shadowRoot, frame, fe); }
          return NodeFilter.FILTER_SKIP;
        },
      });
      for (let n = tw.nextNode(); n; n = tw.nextNode()) {
        let b = blockOf(n);
        // Site test 73: words in an inline element that is not displayed (a label a
        // style rule hides at this width) inside a shown block were read as shown.
        // They are a block of their own, read as hidden.
        for (let x = n.parentElement; x && x !== b; x = x.parentElement) {
          let h = inHid.get(x);
          if (h === undefined) { h = !!(x.checkVisibility && !x.checkVisibility()); inHid.set(x, h); }
          if (h) { b = x; break; }
        }
        // Site test 101 (mdui.org): words given to a web component as bare text sit in
        // the slot its shadow tree gives them, and there the slot itself is the box (a
        // closed panel: height 0, overflow hidden). Such words are a block of the slot,
        // so they read as hidden while it is shut.
        if (n.parentElement && n.parentElement.shadowRoot && n.assignedSlot) {
          const sl = n.assignedSlot;
          let own = inHid.get(sl);
          if (own === undefined) { try { own = getComputedStyle(sl).display !== 'contents' ? 1 : 0; } catch (_) { own = 0; } inHid.set(sl, own); }
          if (own === 1) b = sl;
        }
        if (b !== cur) { flush(); cur = b; }
        buf += n.data;
      }
      flush();
    };
    walkRoot(document.body, null, null);
    // The whole page as one string (blocks joined by a space), so a match may run
    // across blocks, such as table cells or inline list items.
    const low = blocks.map((b) => b.text).join(' ').toLowerCase();
    // `direct`: a frame read straight from its document changes without this page's
    // own changes being seen, so such an index is never reused.
    ix = { blocks, total, away, low, slots, direct, ms: Math.round(performance.now() - t0) };
    ixAt = lastMut; ixKey = key;
    return ix;
  };
  // A block's ref and whether it is shown (blocks from frames carry their own).
  const bref = (b) => (b.el ? refOf(b.el) : b.ref);
  const bshown = (b) => (b.el ? shown(b.el) : !b.hid);
  const pct = (n, total) => {
    if (!total) return 100;
    const v = Math.min(100, (100 * n) / total);
    return v > 0 && v < 1 ? Math.max(0.1, Math.round(v * 10) / 10) : Math.round(v);
  };
  const words = (t) => (t.match(/\S+/g) || []).length;
  // The heading block that a block falls under (nearest heading before it).
  const sectionOf = (I, i) => { for (let j = i; j >= 0; j--) if (I.blocks[j].h) return I.blocks[j]; return null; };
  // End (exclusive) of the section that starts at heading block i.
  const sectionEnd = (I, i) => {
    const lv = I.blocks[i].h;
    // Site test 94 (primer.style): a live example held a heading for screen readers only
    // ("Repository navigation", not shown), and it ended the section "Default" after its
    // one word: `read --section Default` gave the heading alone and "all of this part".
    // A heading that is not shown does not end a section whose own heading is shown.
    const own = bshown(I.blocks[i]);
    for (let j = i + 1; j < I.blocks.length; j++) if (I.blocks[j].h && I.blocks[j].h <= lv && !(own && !bshown(I.blocks[j]))) return j;
    return I.blocks.length;
  };
  const off = () => ({ ok: false, error: 'this command is off (LITE_READ_JOBS=off)' });
  // Frame addresses are page text, so they go in their own field (below the marker).
  const awayNote = (I) => I.away.length ? `${I.away.length} frame(s) from other sites could not be read: ${[...new Set(I.away)].slice(0, 5).join(', ')}` : null;

  // find TEXT: every match on the whole page, with the text around it and a ref.
  // Web test 16: the text of every open shadow root, nested ones too (a root inside a
  // root was left out of `read`, and `find` did not look in any). Bounded.
  // A shadow root's child's words: what it shows; never the text of a style sheet or a
  // script (a font's CSS was given as page text).
  const shText = (c) => {
    if (!c || c.tagName === 'STYLE' || c.tagName === 'SCRIPT' || c.tagName === 'LINK' || c.tagName === 'TEMPLATE') return '';
    if (c.innerText) return c.innerText;
    return c.querySelector && c.querySelector('style, script') ? '' : (c.textContent || '');
  };
  const shadowTexts = (rootEl) => {
    const out = [];
    const walk = (root, depth) => {
      if (depth > 4 || out.length >= 60) return;
      const all = root.querySelectorAll('*');
      for (let i = 0; i < all.length && i < 6000 && out.length < 60; i++) {
        const h = all[i];
        if (!h.shadowRoot) continue;
        let st = '';
        for (const c of h.shadowRoot.children) if (c.tagName !== 'STYLE' && c.tagName !== 'SCRIPT') st += shText(c) + '\n';
        st = st.replace(/[ \t]+/g, ' ').replace(/\n\s*\n+/g, '\n').trim();
        if (st) out.push({ host: h, text: st, depth });
        walk(h.shadowRoot, depth + 1);
      }
    };
    try { walk(rootEl || document, 0); } catch (_) {}
    return out;
  };
  lite.find = (q, from, F) => {
    if (!RJ) return off();
    const I = pageIndex(F || null);
    const want = norm(q).toLowerCase();
    if (!want) return { ok: false, error: 'find needs some text', next: 'litectl find "words"' };
    const hits = [];
    let bi = 0;
    // Page text where words run together (links in a row with no space between them)
    // is matched with spaces ignored, but only when the plain search finds nothing.
    let at = [];
    for (let k = I.low.indexOf(want); k >= 0; k = I.low.indexOf(want, k + want.length)) if (digitEdge(I.low, k, want)) at.push(k);
    if (!at.length) {
      if (!I.ns) {
        const map = new Int32Array(I.low.length);
        let ns = '';
        const parts = [];
        let m = 0;
        for (let j = 0; j < I.low.length; j++) { const c = I.low[j]; if (c !== ' ') { map[m++] = j; parts.push(c); } }
        ns = parts.join('');
        I.ns = { ns, map };
      }
      const w2 = want.replace(/ /g, '');
      // r9u fix10: digit edges here too (in the text with spaces taken out).
      for (let k = I.ns.ns.indexOf(w2); k >= 0 && w2; k = I.ns.ns.indexOf(w2, k + w2.length)) if (digitEdge(I.ns.ns, k, w2)) at.push(I.ns.map[k]);
    }
    // r9u fix8 (LITE_FIX8): the blocks that hold a match, so a short block's tail below
    // stops at the next matching block instead of repeating it (find "No. 1" on a list
    // gave No. 10 | No. 11 | ... and then No. 11 | No. 12 | ... again).
    const hitBlocks = new Set();
    if (FIX8) {
      let j = 0;
      for (const k of at) { while (j + 1 < I.blocks.length && I.blocks[j + 1].start <= k) j++; hitBlocks.add(j); }
    }
    for (const k of at) {
      {
        while (bi + 1 < I.blocks.length && I.blocks[bi + 1].start <= k) bi++;
        const i = bi, b = I.blocks[i], o = k - b.start;
        let a = Math.max(0, o - 70), z = Math.min(b.text.length, o + want.length + 70);
        if (FIX6 && b.text.length <= 200) { a = 0; z = b.text.length; } // r9u fix6: a short block whole
        // r9u fix10: a long block gives the whole sentence that holds the match and the
        // next one (was 70 characters each side, cut mid-word at both ends).
        else if (FIX10) [a, z] = sentenceSpan(b.text, o, want.length);
        const sec = sectionOf(I, i);
        let tail = o + want.length > b.text.length ? ' ' + clean(I.blocks.slice(i + 1, i + 4).map((x) => x.text).join(' '), 80) : '';
        // r9u fix6: a short block (a heading or an entry's name) is given with the next
        // blocks up to the next heading, about 300 characters, joined by " | ", so the
        // whole entry comes back in one find (no second find for its details).
        if (FIX6 && !tail && b.text.length <= 120 && z >= b.text.length) {
          const more = [];
          let size = 0;
          for (let j = i + 1; j < I.blocks.length && j < i + 6; j++) {
            const x = I.blocks[j];
            // Only blocks in the same item (the short block's parent holds them).
            if (!x.el || !b.el || !b.el.parentElement || !b.el.parentElement.contains(x.el)) break;
            if ((x.h && x.h <= (b.h || 6)) || size + x.text.length > 300) break;
            if (hitBlocks.has(j)) break; // r9u fix8: the next match is its own line
            // prod3 (fault D4): only blocks of a real item (not the whole page's body),
            // and only ones as shown or hidden as the match, so a shown line is not
            // tagged hidden for a hidden block joined to it (or the other way round).
            if (P3 && (b.el.parentElement === document.body || b.el.parentElement === document.documentElement || bshown(x) !== bshown(b))) break;
            more.push(x.text); size += x.text.length;
          }
          if (more.length) tail = ' | ' + more.join(' | ');
        }
        let line = `[${bref(b)}] ${a > 0 ? '…' : ''}${b.text.slice(a, z)}${tail}${z < b.text.length ? '…' : ''}`;
        const tags = [];
        if (sec && sec !== b) tags.push(`in "${clean(sec.text, 40)}"`);
        if (!bshown(b)) tags.push('hidden');
        if (b.frame) tags.push(`frame ${b.frame}`);
        if (tags.length) line += ` (${tags.join('; ')})`;
        hits.push(line);
      }
    }
    // Last resort: the visible text as drawn (CSS may hide a part of a phrase in the
    // page's own text, or add text). Such a match has no ref.
    if (!hits.length && document.body) {
      const vis = norm(document.body.innerText), vl = vis.toLowerCase();
      for (let k = vl.indexOf(want); k >= 0; k = vl.indexOf(want, k + want.length)) {
        if (!digitEdge(vl, k, want)) continue; // r9u fix10
        const a = Math.max(0, k - 70), z = Math.min(vis.length, k + want.length + 70);
        hits.push(`[no ref] ${a > 0 ? '…' : ''}${vis.slice(a, z)}${z < vis.length ? '…' : ''} (as drawn on screen)`);
      }
    }
    {
      let k = 0;
      for (const s of shadowTexts()) {
        for (const l of s.text.split('\n')) {
          if (k < 20 && l.toLowerCase().includes(want) && !hits.some((h) => h.includes(l.slice(0, 80)))) { hits.push(`(in a shadow root of ${s.host.tagName.toLowerCase()}${s.host.id ? '#' + clean(s.host.id, 30) : ''}) ${clean(l, 200)}`); k++; }
        }
      }
    }
    from = Math.max(1, from | 0);
    const lines = [];
    let size = 0, i = from - 1;
    for (; i < hits.length; i++) {
      if (size + hits[i].length > 3000 && lines.length) break;
      lines.push(hits[i]); size += hits[i].length + 1;
    }
    const r = { doc: lite.doc, url: location.href, matches: hits.length,
      progress: `Searched the whole page (${I.blocks.length} text blocks, hidden text included): ${hits.length} match${hits.length === 1 ? '' : 'es'}` +
        (hits.length > lines.length ? `; showing ${from}-${i}` : ''), found: lines };
    const an = awayNote(I);
    if (an) r.unsearched = an;
    if (i < hits.length) r.more = `${hits.length - i} more matches: litectl find "${clean(q, 40)}" --from ${i + 1}`;
    // fix2 (gap A): ids, classes and attributes are not text; say where to look.
    if (!hits.length) r.next = "not in the text? litectl query 'CSS selector' --attrs shows ids, classes, attributes";
    return r;
  };

  // fix2 (gaps A, B): `query SELECTOR [--attrs]` - the elements a CSS selector matches,
  // read from the DOM only. The selector is data for querySelectorAll; nothing on the
  // page is run. One line per match: [ref] tag#id class="..", key attributes (every
  // attribute with `attrs`), current value of form fields and short text; "(hidden)" if
  // not shown. Refs work with click, fill and read. Password values are never given,
  // nor values of hidden fields named like a token or key. lite numbers and cuts the list.
  const QKEYS = new Set(['name', 'type', 'href', 'src', 'role', 'for', 'title', 'alt', 'placeholder', 'action', 'method', 'disabled', 'checked', 'selected']);
  const SECRETISH = /token|csrf|xsrf|auth|session|secret|key|nonce|pass/i;
  const qline = (el, attrs) => {
    const t = el.tagName.toLowerCase();
    let s = `[${refOf(el)}] ${t}`;
    if (el.id) s += `#${clean(el.id, 60)}`;
    const cls = el.getAttribute('class');
    if (cls && cls.trim()) s += ` class="${clean(cls, 100)}"`;
    const field = t === 'input' || t === 'textarea' || t === 'select';
    const pw = t === 'input' && el.type === 'password';
    const hid = t === 'input' && el.type === 'hidden' && SECRETISH.test(el.name || el.id || '');
    let size = 0;
    for (const a of el.attributes) {
      const n = a.name;
      if (n === 'id' || n === 'class' || (field && n === 'value')) continue;
      if (!attrs && !QKEYS.has(n) && !n.startsWith('aria-')) continue;
      const v = clean(a.value, attrs ? 100 : 60);
      if (size > 400) { s += ' …'; break; }
      s += v ? ` ${n}=${v}` : ` ${n}`;
      size += n.length + v.length;
    }
    if (field) {
      if (pw || hid) s += el.value ? ' value=(not shown)' : '';
      else if (el.type === 'checkbox' || el.type === 'radio') s += el.checked ? ' (now: checked)' : ' (now: unchecked)';
      else if (t === 'select') s += ` value="${clean([...el.selectedOptions].map((o) => o.text).join(', '), 80)}"`;
      else s += ` value="${clean(el.value, 60)}"`;
    }
    const tx = field ? '' : clean(el.innerText || el.textContent || '', 100);
    if (tx) s += ` "${tx}"`;
    if (!shown(el)) s += ' (hidden)';
    return s;
  };
  // fix2 (gap A): for `scripts --for`: the ids and selectors (qs: [{k: 'id'|'sel', v}])
  // a script looks up that match nothing on this page, each with the closest ids that
  // exist (or, with none close, the ids of the page's form fields).
  lite.selCheck = (qs) => {
    const ids = [...document.querySelectorAll('[id]')].slice(0, 3000).map((e) => e.id).filter(Boolean);
    const fields = [...document.querySelectorAll('input[id],select[id],textarea[id],button[id]')].slice(0, 6).map((e) => e.id);
    const out = [];
    for (const q of (qs || []).slice(0, 12)) {
      let n = 0;
      try { n = q.k === 'id' ? (document.getElementById(q.v) ? 1 : 0) : document.querySelectorAll(q.v).length; } catch (_) { continue; }
      if (n) continue;
      const idp = q.k === 'id' ? q.v : ((String(q.v).match(/#([\w-]+)/) || [])[1] || '');
      let near = idp ? closest(idp, ids.map((i) => ({ n: i })), 4, 0.25).map((c) => c.n) : [];
      const what = q.k === 'id' ? `getElementById("${clean(q.v, 60)}")` : `querySelector("${clean(q.v, 60)}")`;
      out.push(`${what}: no element on this page ${q.k === 'id' ? 'has this id' : 'matches'}` +
        (near.length ? `; close ids that exist: ${near.join(', ')}` : fields.length ? `; ids of form fields here: ${fields.join(', ')}` : ''));
    }
    return out;
  };
  lite.query = (sel, attrs) => {
    let list;
    // Site test 46: `query ':focus'` gave 0 straight after `press Tab` named the focused
    // control: a tab that is not the window's active one matches nothing for :focus. The
    // focused element is given instead.
    const foc = /^:focus(-visible)?$/.test(String(sel).trim()) && !document.hasFocus() && document.activeElement && document.activeElement !== document.body ? [document.activeElement] : null;
    try { list = foc || document.querySelectorAll(String(sel)); } catch (_) {
      return { ok: false, error: 'not a valid CSS selector; nothing was searched', next: "examples: litectl query 'input#entries' | '.star-rating.Five' | 'a[href*=\"2027\"]' | 'li:nth-child(37)'" };
    }
    // Web test 12: when the page itself has no match, open shadow roots are searched
    // (as `click css:` does), so `fill css:#fname` reaches a field in one.
    let inShadow = false;
    let lightN = list.length, hasRoots = false;
    {
      const found = [];
      const walkS = (root, d) => {
        if (d > 4 || found.length > 500) return;
        for (const e of root.querySelectorAll('*')) if (e.shadowRoot) { hasRoots = true; try { found.push(...e.shadowRoot.querySelectorAll(String(sel))); } catch (x) { /* same selector */ } walkS(e.shadowRoot, d + 1); }
      };
      try { if (document.querySelectorAll('*').length < 20000) walkS(document, 0); } catch (x) { /* none */ }
      if (found.length) { list = [...list, ...found]; inShadow = true; }
    }
    // Lines for the first 500 matches (more are counted only).
    const lines = [];
    for (let i = 0; i < list.length && i < 500; i++) lines.push(qline(list[i], !!attrs));
    const r = { ok: true, doc: lite.doc, url: location.href, count: list.length, lines };
    if (inShadow) r.note = lightN ? `${list.length - lightN} of these are inside the page's open shadow roots (listed last)` : 'no match in the page itself; these are inside its open shadow roots';
    else if (!list.length && hasRoots) r.note = 'this page has open shadow roots: a selector cannot reach across into one (host inner): give the inner part alone (input, not my-element input)';
    // prod3 (fault D6): how many of them are shown (the `count` and `exists` conditions
    // of steps use this; `--all` in the condition counts every match).
    if (P3) { let k = 0; for (let i = 0; i < list.length && i < 20000; i++) if (shown(list[i])) k++; r.count_shown = k; }
    return r;
  };

  // Round 9 (LITE_UPLOAD): put a file lite read from disk (the agent named its path)
  // into a file field, as if chosen in the file dialog. The field may be hidden behind
  // a styled label; a label's ref works too. Nothing is sent.
  lite.upload = (n, doc, name, b64, type) => {
    const bad = check(n, doc, false);
    if (bad) return bad;
    let el = byRef(n);
    if (el && el.tagName === 'LABEL' && el.control) el = el.control;
    if (!el || el.tagName !== 'INPUT' || el.type !== 'file') return { ok: false, error: `[${n}] is not a file field`, next: 'litectl find "file" or litectl snapshot' };
    if (el.disabled) return { ok: false, error: `[${n}] is disabled`, next: 'litectl snapshot' };
    const bin = atob(b64);
    const u8 = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) u8[i] = bin.charCodeAt(i);
    const dt = new DataTransfer();
    dt.items.add(new File([u8], name, { type: type || '' }));
    el.files = dt.files;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    lastMut = performance.now();
    return { ok: true, did: `chose ${name} (${u8.length} bytes) for [${n}]; the form was not sent` };
  };

  // Round 9 (LITE_LOOK): the whole answer in one command. A page up to `limit`
  // characters gives all its text (same-site frames and hidden text included, hidden
  // blocks marked); a longer page gives, for each query, every matching item (list item,
  // table row, paragraph...) whole, up to 600 characters. The reply is built the same
  // way on every call and sent in 3000-character parts from `from`; `given` says how
  // many characters of the page's text the whole answer holds.
  const ITEM = 'li,tr,dd,dt,article,figure,blockquote,p,[role=listitem],[role=row],[role=article]';
  // Fix pass r9 (red team): litectl fetches the answer in 3000-character parts, so the
  // answer built for an unchanged page is kept and reused for the next part instead of
  // being built again. Each line's end and the page characters given up to it are kept
  // too, so `given_upto` can say what the parts sent so far hold.
  let lookMemo = null;
  // Evals 4 (`drag SOURCE TARGET`): press on the source, move to the target, let go. Both
  // kinds of page are served by one sequence: pointer and mouse events for pages that
  // follow the mouse themselves, and the drag events (with one shared DataTransfer) for
  // pages that use the browser's own drag and drop.
  const dragDest = (to) => {
    let el = null;
    if (/^css:/i.test(to)) {
      let list = [];
      try { list = document.querySelectorAll(to.slice(4).trim()); } catch (e) { return { why: 'the target is not a valid CSS selector' }; }
      for (const e of list) if (shown(e)) { el = e; break; }
      if (!el) return { why: 'no shown element matches the target selector' };
    } else if (/^\d+$/.test(to)) {
      el = byRef(+to);
      if (!el || !shown(el)) return { why: `target [${to}] is not a shown element of this page (litectl snapshot)` };
    } else {
      const h = nameHits(to).hits;
      if (h.length === 1) el = byRef(h[0].ref);
      else {
        const want = norm(to).toLowerCase(), m = [];
        const all = document.querySelectorAll('body *');
        for (let i = 0; i < all.length && i < 20000 && m.length < 2; i++) {
          let own = '';
          for (const c of all[i].childNodes) if (c.nodeType === 3) own += c.nodeValue;
          if (own && norm(own).toLowerCase() === want && shown(all[i])) m.push(all[i]);
        }
        if (m.length === 1) el = m[0];
      }
      if (!el) return { why: 'the target name fits no one shown control or element (use its ref or css:SELECTOR)' };
    }
    return { el, what: `${safeRole(el)} "${pq(unhide(nameOf(el) || (el.innerText || '').slice(0, 60)), 40)}"` };
  };
  const dragOver = (src, x, y, dst) => {
    dst.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'instant' });
    const a = src.getBoundingClientRect(), b = dst.getBoundingClientRect();
    x = a.left + a.width / 2; y = a.top + a.height / 2;
    const tx = b.left + b.width / 2, ty = b.top + b.height / 2;
    const o = (px, py, extra) => ({ bubbles: true, cancelable: true, composed: true, clientX: px, clientY: py, screenX: px, screenY: py, button: 0, buttons: 1, view: window, ...extra });
    const P = (t, e, px, py) => e.dispatchEvent(new PointerEvent(t, { ...o(px, py), pointerId: 1, pointerType: 'mouse', isPrimary: true }));
    const M = (t, e, px, py, extra) => e.dispatchEvent(new MouseEvent(t, o(px, py, extra)));
    let dt = null;
    try { dt = new DataTransfer(); } catch (e) { dt = null; }
    const D = (t, e, px, py) => { let ev; try { ev = new DragEvent(t, { ...o(px, py), dataTransfer: dt }); } catch (x) { ev = new MouseEvent(t, o(px, py)); } return e.dispatchEvent(ev); };
    P('pointerdown', src, x, y); M('mousedown', src, x, y);
    const native = !!(src.closest && src.closest('[draggable=true]')) || src.draggable;
    if (native) D('dragstart', src, x, y);
    const at = (px, py) => document.elementFromPoint(px, py) || dst;
    for (let i = 1; i <= 6; i++) {
      const px = x + ((tx - x) * i) / 6, py = y + ((ty - y) * i) / 6;
      const over = i === 6 ? dst : at(px, py);
      P('pointermove', native ? over : src, px, py); M('mousemove', over, px, py);
      document.dispatchEvent(new MouseEvent('mousemove', o(px, py)));
      if (native) { if (i === 1 || i === 6) D('dragenter', over, px, py); D('dragover', over, px, py); }
    }
    if (native) { D('drop', dst, tx, ty); D('dragend', src, tx, ty); }
    P('pointerup', dst, tx, ty); M('mouseup', dst, tx, ty, { buttons: 0 });
    document.dispatchEvent(new MouseEvent('mouseup', o(tx, ty, { buttons: 0 })));
  };

  // Evals 3 (`hover`): lite's pointer is not a real one, so the page's :hover rules never
  // apply. hover sends the pointer events a mouse would, and makes the page's own :hover
  // rules apply to the element and what holds it: each readable rule with :hover is
  // copied once with [data-lite-hover] in its place, and that mark is set on them.
  let hovered = [];
  const unhover = () => { for (const e of hovered) { try { e.removeAttribute('data-lite-hover'); if (e === hovered[0]) { e.dispatchEvent(new MouseEvent('pointerout', { view: window, bubbles: true, composed: true })); e.dispatchEvent(new MouseEvent('mouseout', { view: window, bubbles: true, composed: true })); } e.dispatchEvent(new MouseEvent('mouseleave', { view: window })); } catch (x) { /* gone */ } } hovered = []; };
  // Web test 31: the page's rules are changed in place, so that the mark counts as the
  // pointer (and, in a tab that is not drawn, as focus) wherever the rule stands: inside
  // @layer, @media, a nested rule, or :not(). Copies in a sheet of lite's own missed rules
  // in layers and could not undo :not(:hover). Sheets of another site cannot be read.
  const pseudoSeen = new WeakMap();
  const pseudoRules = () => {
    let n = 0;
    const walk = (rules) => {
      for (const r of rules) {
        if (++n > 30000) return;
        const t = r.selectorText;
        if (t && (t.includes(':hover') || t.includes(':focus')) && !t.includes('data-lite-')) {
          try {
            r.selectorText = t.replace(/:hover/g, ':is(:hover, [data-lite-hover])').replace(/:focus-within/g, ':is(:focus-within, [data-lite-fw])')
              .replace(/:focus-visible/g, ':is(:focus-visible, [data-lite-focus])').replace(/:focus(?![-\w])/g, ':is(:focus, [data-lite-focus])');
          } catch (e) { /* kept as it is */ }
        }
        if (r.cssRules && r.cssRules.length) walk(r.cssRules);
      }
    };
    for (const sh of document.styleSheets) {
      let rules;
      try { rules = sh.cssRules; } catch (e) { continue; }
      if (pseudoSeen.get(sh) === rules.length) continue;
      walk(rules);
      pseudoSeen.set(sh, rules.length);
    }
  };
  const hoverRules = pseudoRules;
  // ...and focus: in a tab that is not drawn :focus matches nothing, so a part that opens
  // while it has focus (a collapse, a menu) stayed shut. The focused element carries
  // the mark there, and what holds it the mark for :focus-within.
  let focusMarked = [];
  const syncFocus = () => {
    try {
      if (document.visibilityState === 'visible' && document.hasFocus()) { if (!focusMarked.length) return; }
      let a = document.activeElement;
      if (a === document.body || a === document.documentElement) a = null;
      if (a && focusMarked[0] === a) return;
      for (const e of focusMarked) { e.removeAttribute('data-lite-focus'); e.removeAttribute('data-lite-fw'); }
      focusMarked = [];
      if (!a || (document.visibilityState === 'visible' && document.hasFocus())) return;
      pseudoRules();
      a.setAttribute('data-lite-focus', '');
      for (let e = a; e && e.nodeType === 1; e = e.parentElement) { e.setAttribute('data-lite-fw', ''); focusMarked.push(e); }
    } catch (e) { /* no document */ }
  };
  addEventListener('focusin', syncFocus, true);
  addEventListener('focusout', () => setTimeout(syncFocus, 0), true);
  const hoverAt = (el, x, y) => {
    unhover();
    hoverRules();
    // Site test 114 (nordhealth.design): `hover` on a button inside a web component never
    // showed its tooltip: the "over" events were not composed, so they stopped at the
    // shadow root, and the "enter" events were sent only up to it. A person's pointer
    // events leave shadow trees: these do now, and the hosts are entered as well.
    const chain = [];
    for (let e = el; e && e.nodeType === 1 && chain.length < 80; e = e.parentElement || (e.getRootNode && e.getRootNode().host) || null) chain.push(e);
    // Site test 50 (ariakit.org): `hover` never showed a tooltip. The library counts the
    // pointer as moving only when a mousemove says how far it moved (movementX/Y), as a
    // person's always does, and it watches the whole page for that. One such move is
    // sent on the way in, and the moves on the control say so too.
    const o = { clientX: x, clientY: y, view: window, cancelable: true, movementX: 2, movementY: 2 };
    {
      const m = { ...o, clientX: Math.max(0, x - 2), clientY: Math.max(0, y - 2), bubbles: true, composed: true };
      const from = (hovered && hovered[0] && hovered[0].isConnected && hovered[0]) || document.documentElement;
      from.dispatchEvent(new MouseEvent('pointermove', m)); from.dispatchEvent(new MouseEvent('mousemove', m));
    }
    el.dispatchEvent(new MouseEvent('pointerover', { ...o, bubbles: true, composed: true }));
    el.dispatchEvent(new MouseEvent('mouseover', { ...o, bubbles: true, composed: true }));
    for (const e of [...chain].reverse()) { e.setAttribute('data-lite-hover', ''); e.dispatchEvent(new MouseEvent('pointerenter', o)); e.dispatchEvent(new MouseEvent('mouseenter', o)); }
    el.dispatchEvent(new MouseEvent('pointermove', { ...o, bubbles: true, composed: true }));
    el.dispatchEvent(new MouseEvent('mousemove', { ...o, bubbles: true, composed: true }));
    hovered = chain;
  };

  // Evals 2 (LITE_PB_HINT): which playbooks fit this page, from what kinds of control it
  // shows. Fixed names only (no page text), so it is one of lite's own lines.
  const pbHint = () => {
    const out = [];
    try {
      const big = (e, w, h) => { const r = e.getBoundingClientRect(); return r.width >= w && r.height >= h; };
      const q = (sel) => [...document.querySelectorAll(sel)].slice(0, 400);
      const vis = (sel) => q(sel).filter((e) => e.getClientRects().length);
      const name = (e) => norm(e.innerText || e.value || e.getAttribute('aria-label') || '').toLowerCase();
      // Web test 27: a bot check in place of the page (a fixed title, or a check's frame and
      // almost no text): said in lite's words, and nothing else is suggested.
      const ttl = (document.title || '').toLowerCase();
      if (/security checkpoint|just a moment|attention required|verifying (you|your browser)|are you a (robot|human)|access denied|pardon our interruption/.test(ttl)
        || (q('iframe[src*="challenges.cloudflare.com"], iframe[src*="recaptcha"], iframe[src*="hcaptcha.com"], #px-captcha').length && (document.body.innerText || '').length < 600)) {
        return 'none: this looks like a bot check standing in for the page. lite cannot pass one and must not try: stop here and report it';
      }
      const btns = vis('button, [role=button], a[href], input[type=submit], input[type=button]');
      const names = btns.map(name);
      if (vis('canvas').some((c) => big(c, 150, 100))) out.push('game (a canvas: shot, then click css:canvas --at X,Y)');
      else {
        const par = new Map();
        for (const b of vis('button')) par.set(b.parentElement, (par.get(b.parentElement) || 0) + 1);
        if ([...par].some(([p, n]) => n >= 9 && p && /grid|flex/.test(getComputedStyle(p).display))) out.push('game');
      }
      const fixed = vis('[role=dialog], [aria-modal=true], [class*=consent i], [id*=consent i], [class*=cookie i], [id*=cookie i]');
      if (fixed.some((e) => /cookie|consent/i.test(e.innerText || '') && e.querySelector('button, a'))) out.push('cookies');
      const groups = new Set(vis('input[type=radio]').map((r) => r.name || r.closest('fieldset, [role=radiogroup]')));
      if (groups.size >= 3 || vis('[role=radiogroup]').length >= 3) out.push('list');
      if (vis('input[role=combobox], input[list], input[aria-autocomplete], input[aria-controls], input[type=search]').length) out.push('suggest');
      if (vis('[role=tab]').length >= 2 || vis('details:not([open])').length >= 1 || vis('[aria-expanded=false]').length >= 2) out.push('tabs');
      if (vis('input:not([type=hidden]), select, textarea').length >= 2 && names.some((n) => /^(next|continue)\b/.test(n))) out.push('form');
      if (document.querySelector('a[rel=next], [aria-label*=pagination i], [class*=pagination i]') || names.some((n) => /^(next page|page \d+|load more|show more)/.test(n)) || vis('select').some((x) => /sort/i.test((x.name || '') + (x.id || '') + (x.getAttribute('aria-label') || '')))) out.push('pages');
      if (vis('iframe').some((f) => big(f, 100, 40))) out.push('frames');
      if (vis('[aria-busy=true], [class*=loading i], [class*=spinner i], [class*=skeleton i]').length) out.push('late');
    } catch (e) { return ''; }
    return out.length ? `${out.slice(0, 4).join(', ')}: litectl playbook NAME` : '';
  };
  lite.pbHint = pbHint;

  lite.look = (qs, from, limit, F) => {
    const I = pageIndex(F || null);
    qs = (qs || []).map((q) => norm(q)).filter(Boolean);
    const key = JSON.stringify([qs, limit]);
    if (!lookMemo || lookMemo.I !== I || lookMemo.key !== key) lookMemo = { I, key, ...lookBuild(I, qs, limit) };
    const M = lookMemo;
    from = Math.max(0, from | 0);
    const end = Math.min(M.out.length, from + 3000);
    let upto = 0;
    for (const [e, g] of M.ends) { if (e > end) break; upto = g; }
    const r = { doc: lite.doc, url: location.href, title: document.title,
      given: `${Math.min(M.given, M.total)} of ${M.total} characters of this page's text (${M.mode})`,
      given_upto: Math.min(upto, M.total), total: M.total,
      text: M.out.slice(from, end), size: M.out.length, next: end < M.out.length ? end : 0 };
    if (M.counts.length) r.matches_for = M.counts.join(', ');
    if (M.stopped) r.stopped = M.stopped;
    if (!from && !F) { const pb = pbHint(); if (pb) r.playbook = pb; }
    if (!from) { const st = styleText(); if (st.length) r.style_text = 'drawn by the page\'s style, not part of its text below: ' + st.map((t) => `"${t}"`).join(', '); }
    const an = awayNote(I);
    if (an) r.unsearched = an;
    return r;
  };
  // r9t: the whole sentences of `t` that hold any of the words `qs`, in page order,
  // joined by " … " (and "…" where text was left out at either end), at most 1,500
  // characters. Text with no sentence ends falls back to 600 characters around the
  // first match, as before.
  const sentencesWith = (t, qs) => {
    const lq = qs.map((q) => q.toLowerCase());
    // r9u fix9: a decimal point ("3 feet (0.9 m)") is not a sentence end: it is swapped
    // for a one-dot leader while splitting and put back in each piece.
    const DOT = '\u2024';
    const tt = FIX9 ? t.replace(/(\d)\.(?=\d)/g, '$1' + DOT) : t;
    const parts = (tt.match(/[^.!?。]+(?:[.!?。]+["'”’)\]]*\s*|$)/g) || [tt]).map((p) => FIX9 ? p.split(DOT).join('.') : p);
    const keep = [];
    parts.forEach((p, i) => { const lp = p.toLowerCase(); if (lq.some((q) => lp.includes(q))) keep.push(i); });
    // r9u fix10: each kept sentence brings the next one (the answer often follows it).
    if (FIX10) { const k2 = new Set(); for (const i of keep) { k2.add(i); if (i + 1 < parts.length) k2.add(i + 1); } keep.length = 0; keep.push(...[...k2].sort((x, y) => x - y)); }
    let out = '';
    if (keep.length && parts.length > 1) {
      let last = -1;
      for (const i of keep) {
        const piece = parts[i].trim();
        if (out.length + piece.length > 1500) break;
        out += (i === last + 1 ? (out ? ' ' : '') : (out ? ' … ' : '…')) + piece;
        last = i;
      }
      if (out && last < parts.length - 1) out += ' …';
    }
    if (!out || out.length > 1500) {
      const o = Math.max(0, t.toLowerCase().indexOf(lq.find((q) => t.toLowerCase().includes(q)) || '') - 280);
      out = (o > 0 ? '…' : '') + t.slice(o, o + 600) + (o + 600 < t.length ? '…' : '');
    }
    return out;
  };
  const lookBuild = (I, qs, limit) => {
    const t0 = performance.now();
    const total = I.blocks.reduce((n, b) => n + b.text.length, 0);
    let out = '', given = 0, mode, stopped = null;
    const ends = [];
    // Fix pass r9: the text length of each box is measured once (it was measured again
    // for every match, so a long list with no headings took time growing with the
    // square of its length), and the heading above each block is worked out in one pass.
    const lenOf = new Map();
    const boxLen = (e) => { let v = lenOf.get(e); if (v === undefined) { v = norm(e.innerText || e.textContent).length; lenOf.set(e, v); } return v; };
    const secAt = new Array(I.blocks.length);
    for (let j = 0, h = null; j < I.blocks.length; j++) { if (I.blocks[j].h) h = I.blocks[j]; secAt[j] = h; }
    const counts = [];
    const findAt = (want) => { const at = []; for (let k = I.low.indexOf(want); k >= 0; k = I.low.indexOf(want, k + want.length)) if (digitEdge(I.low, k, want)) at.push(k); return at; };
    // r9u fix5 (LITE_LOOK_HIDDEN=off keeps the old way): text that is not shown (a
    // donation banner waiting to slide in, closed menus) is left out of the whole-page
    // and start-of-page answers. Each run of it becomes one line with its size and first
    // words; `find` and `--for` still search it. Whether the page fits in `limit` is
    // judged on the shown text only.
    const skipHidden = OPTS.lookhidden !== false;
    const shownTotal = skipHidden ? I.blocks.reduce((n, b) => n + (bshown(b) ? b.text.length : 0), 0) : total;
    let hidRun = 0, hidHead = '', hidAll = 0, hidParts = [], hidMenu = false;
    // prod3 (fault D5): is this hidden block part of a menu (a closed list that a button
    // opens)? Only then does the line say to open the menu first.
    const inMenu = (el) => {
      if (!P3) return true;
      if (!el || !el.closest) return false;
      if (el.closest('[role=menu],[role=menubar],[role=listbox],[role=tree],details,nav,select,[popover]')) return true;
      // A hidden box next to a button that opens it (aria-haspopup / aria-expanded / aria-controls).
      for (let e = el, n = 0; e && e !== document.body && n < 4; e = e.parentElement, n++) {
        const p = e.previousElementSibling;
        if (p && (p.hasAttribute('aria-haspopup') || p.getAttribute('aria-expanded') === 'false' || (e.id && p.getAttribute('aria-controls') === e.id))) return true;
      }
      return false;
    };
    const flushHidden = () => {
      if (!hidRun) return;
      // r9u fix9: a short hidden run (a closed menu's items) is shown whole on the line,
      // so the agent can click an item without opening the menu first to read it.
      if (FIX9 && hidRun <= 240) out += `(hidden text left out, ${hidRun} characters: "${hidParts.map((t) => clean(t, 60)).join(' | ')}"${hidMenu ? '; to click an item, click its menu first' : ''})\n`;
      else out += `(hidden text left out: ${hidRun} characters, starting "${clean(hidHead, 80)}"; litectl find TEXT searches it)\n`;
      hidAll += hidRun; hidRun = 0; hidHead = ''; hidParts = []; hidMenu = false;
    };
    if (shownTotal <= limit || !qs.length) {
      mode = shownTotal <= limit ? 'whole page' : 'start of page';
      // r9u fix10: --for on a page that fits: the matching items come first (up to 5 per
      // word, 300 characters each), then the whole page, so a match deep in a long list
      // is not past the agent's own cut of the reply. Pages under 1,500 characters as before.
      if (FIX10 && qs.length && shownTotal > 1500) {
        for (const q of qs) {
          const at = findAt(q.toLowerCase());
          if (!at.length) continue;
          out += `== matches for "${clean(q, 60)}" first (the whole page follows):\n`;
          let bi = 0, n = 0;
          const seenM = new Set();
          for (const k of at) {
            while (bi + 1 < I.blocks.length && I.blocks[bi + 1].start <= k) bi++;
            const b = I.blocks[bi];
            let item = b.el ? (b.el.closest && b.el.closest(ITEM)) || b.el : b;
            for (let p = b.el ? item.parentElement : null; p && p !== document.body && p !== document.documentElement; p = p.parentElement) {
              if (boxLen(p) > 300) break;
              item = p;
            }
            if (seenM.has(item)) continue;
            seenM.add(item);
            let t = item === b || item === b.el ? b.text : norm(item.innerText || item.textContent);
            if (!t.toLowerCase().includes(q.toLowerCase())) t = b.text;
            if (t.length > 300) { const [a, z] = sentenceSpan(t, Math.max(0, t.toLowerCase().indexOf(q.toLowerCase())), q.length); t = (a > 0 ? '…' : '') + t.slice(a, z) + (z < t.length ? '…' : ''); }
            out += `[${bref(b)}] ${t}\n`;
            if (++n >= 5) { if (at.length > 5) out += `(${at.length - 5} more matches in the page below)\n`; break; }
          }
        }
        if (out) out += '== whole page:\n';
      }
      let lastFrame = null;
      let cutAt = -1;
      for (let bx = 0; bx < I.blocks.length; bx++) {
        const b = I.blocks[bx];
        if (mode !== 'whole page' && given >= limit) { cutAt = bx; break; }
        if (skipHidden && !bshown(b)) { if (!hidRun) hidHead = b.text; hidRun += b.text.length; hidParts.push(b.text); if (inMenu(b.el)) hidMenu = true; continue; }
        flushHidden();
        if (b.frame && b.frame !== lastFrame) out += `(frame ${b.frame})\n`;
        else if (!b.frame && lastFrame) out += '(frame end)\n'; // r9t: back on the page itself
        lastFrame = b.frame;
        const t = mode === 'whole page' ? b.text : b.text.slice(0, limit - given);
        out += (bshown(b) ? '' : '(hidden) ') + t + '\n';
        given += t.length;
        ends.push([out.length, given]);
      }
      if (mode === 'whole page') flushHidden();
      // r9u fix10: a cut page names the headings it left out (a late "Update" or
      // "Correction" section changes what the opening said); read --section reads one.
      if (FIX10 && cutAt >= 0) {
        const hs = [];
        for (let j = cutAt; j < I.blocks.length; j++) if (I.blocks[j].h && bshown(I.blocks[j])) hs.push(`"${clean(I.blocks[j].text, 60)}"`);
        if (hs.length) {
          const list = hs.length > 25 ? [...hs.slice(0, 10), '…', ...hs.slice(-15)] : hs;
          out += `== headings left out below (${hs.length}): ${list.join(' | ')}; litectl read --section NAME reads one, look --for WORDS finds words\n`;
        }
      }
      if (hidAll) mode += `; ${hidAll} characters of hidden text left out`;
      for (const q of qs) counts.push(`"${clean(q, 40)}": ${findAt(q.toLowerCase()).length}`);
    } else {
      mode = 'matches only (long page)';
      const seen = new Set();
      let zero = false;
      // r9u fix9: with several --for words, the block that holds the most of them (at
      // least 2, and more than any other block) comes first, so the sentence the words
      // describe together is read before a lead that shares only one word with it. It is
      // then not repeated in the per-word lists.
      if (FIX9 && qs.length >= 2) {
        const lq = [...new Set(qs.map((q) => q.toLowerCase()))];
        let best = -1, bestN = 1, ties = 0;
        for (let j = 0; j < I.blocks.length && j < 20000; j++) {
          const lt = I.blocks[j].text.toLowerCase();
          let n = 0;
          for (const q of lq) if (lt.includes(q)) n++;
          if (n > bestN) { best = j; bestN = n; ties = 0; } else if (n === bestN && best >= 0) ties++;
        }
        if (best >= 0 && !ties) {
          const b = I.blocks[best];
          let item = b.el ? (b.el.closest && b.el.closest(ITEM)) || b.el : b;
          for (let p = b.el ? item.parentElement : null; p && p !== document.body && p !== document.documentElement; p = p.parentElement) {
            if (boxLen(p) > 600) break;
            item = p;
          }
          seen.add(item);
          let t = item === b || item === b.el ? b.text : norm(item.innerText || item.textContent);
          if (t.length > 600) t = sentencesWith(t, qs);
          const sec = secAt[best];
          out += `== holds the most --for words (${bestN} of ${lq.length})\n[${bref(b)}] ${t}${sec && sec !== b ? ` (in "${clean(sec.text, 40)}")` : ''}${bshown(b) ? '' : ' (hidden)'}\n`;
          given += t.length;
          ends.push([out.length, given]);
        }
      }
      for (const q of qs) {
        let at = findAt(q.toLowerCase());
        let alone = '';
        // r9u fix9: words with a number that match nothing ("No. 47" where the list says
        // "47. Name") fall back to the number alone as a whole number (not 147 or 1947),
        // first 5 places; the count line says so.
        const num = FIX9 && !at.length ? (q.match(/\d+/g) || []).sort((a, b) => b.length - a.length)[0] : null;
        if (num && num !== q.trim()) {
          const re = new RegExp(`(^|\\D)${num}(?!\\d)`, 'g');
          const hits = [];
          for (let m = re.exec(I.low); m && hits.length < 5; m = re.exec(I.low)) hits.push(m.index + m[1].length);
          if (hits.length) { at = hits; alone = ` (no exact match; the number ${num} alone: ${hits.length}${hits.length >= 5 ? '+' : ''})`; }
        }
        if (!at.length) zero = true;
        counts.push(`"${clean(q, 40)}": ${alone ? 0 : at.length}${alone}`);
        out += `== matches for "${clean(q, 60)}": ${alone ? 0 : at.length}${alone}\n`;
        let bi = 0, shownN = 0;
        for (const k of at) {
          // Fix pass r9: a page-side time limit well under lite's 60 s reply limit, so
          // the search never runs on after the reply has gone.
          if (performance.now() - t0 > 8000) { stopped = `stopped after 8 s of searching; the matches after this point were not given`; break; }
          while (bi + 1 < I.blocks.length && I.blocks[bi + 1].start <= k) bi++;
          const b = I.blocks[bi];
          shownN++;
          // The item: the nearest list item, row or paragraph, widened to the largest
          // box around it that still holds at most 600 characters (a card with its heading).
          // A block from a frame (no element here) is its own item.
          let item = b.el ? (b.el.closest && b.el.closest(ITEM)) || b.el : b;
          for (let p = b.el ? item.parentElement : null; p && p !== document.body && p !== document.documentElement; p = p.parentElement) {
            if (boxLen(p) > 600) break;
            item = p;
          }
          if (seen.has(item)) { shownN--; continue; }
          seen.add(item);
          let t = item === b || item === b.el ? b.text : norm(item.innerText || item.textContent);
          if (!t.toLowerCase().includes(q.toLowerCase())) t = b.text;
          // r9t: a long item gives every whole sentence that holds one of the words
          // (not a 600-character window, which cut sentences and later matches off).
          if (t.length > 600) t = sentencesWith(t, qs);
          const sec = secAt[bi];
          out += `[${bref(b)}] ${t}${sec && sec !== b ? ` (in "${clean(sec.text, 40)}")` : ''}${bshown(b) ? '' : ' (hidden)'}${b.frame ? ` (frame ${b.frame})` : ''}\n`;
          given += t.length;
          ends.push([out.length, given]);
        }
        if (at.length && !shownN) out += '(every match is in an item shown above)\n';
        if (stopped) break;
      }
      // r9u fix9: a word with no match: show how the page ends (last item, a total or a
      // status line), so the agent need not read the whole page to see the list's end.
      if (FIX9 && zero) {
        let tail = '';
        for (let j = I.blocks.length - 1; j >= 0 && tail.length < 300; j--) if (bshown(I.blocks[j])) tail = I.blocks[j].text + (tail ? ' | ' + tail : '');
        if (tail) { const tt = tail.length > 300 ? '…' + tail.slice(-300) : tail; out += `== end of page: ${tt}\n`; given += tt.length; }
      }
    }
    return { out, given, total, mode, counts, ends, stopped };
  };

  // outline: headings with the size of their sections.
  lite.outline = (from, F) => {
    if (!RJ) return off();
    const I = pageIndex(F || null);
    const all = [];
    const tw = words(I.blocks.map((b) => b.text).join(' '));
    for (let i = 0; i < I.blocks.length; i++) {
      const b = I.blocks[i];
      if (!b.h) continue;
      const e = sectionEnd(I, i);
      let w = 0;
      for (let j = i; j < e; j++) w += words(I.blocks[j].text);
      all.push(`[${bref(b)}] ${'#'.repeat(b.h)} ${clean(b.text, 80)} (${w} words, ${pct(w, tw)}%)`);
    }
    from = Math.max(1, from | 0);
    const lines = [];
    let size = 0, i = from - 1;
    for (; i < all.length; i++) {
      if (size + all[i].length > 3000 && lines.length) break;
      lines.push(all[i]); size += all[i].length + 1;
    }
    const r = { doc: lite.doc, url: location.href, title: clean(document.title, 80),
      progress: `Outline of the whole page: ${all.length} headings, ${tw} words`, rows: lines };
    if (!all.length) r.note = 'no headings on this page: litectl read --article or litectl find TEXT';
    if (i < all.length) r.more = `${all.length - i} more headings: litectl outline --from ${i + 1}`;
    const an = awayNote(I);
    if (an) r.unsearched = an;
    return r;
  };

  // Text of a list of blocks, cut at 3,300 characters from `from`, with the share of
  // the whole page's text read so far (this part's end, counted in page characters).
  const cutRead = (I, list, from, cmd) => {
    // Web test 30: text that is not shown (a closed tab's panel, a part the page has
    // hidden) is one line here too, as in `read`; it was given as if it were shown.
    const parts = [];
    let hid = 0, hidHead = '';
    const flush = () => { if (hid) parts.push(`(hidden text left out: ${hid} characters, starting "${clean(hidHead, 80)}"; litectl find TEXT searches it)`); hid = 0; hidHead = ''; };
    for (const b of list) {
      if (!b.h && !bshown(b)) { if (!hid) hidHead = b.text; hid += b.text.length; continue; }
      flush(); parts.push(b.text);
    }
    flush();
    const text = parts.join('\n');
    from = Math.max(0, from | 0);
    const part = text.slice(from, from + 3300);
    const r = { doc: lite.doc, url: location.href, text: part };
    const end = Math.min(text.length, from + 3300);
    r.progress = `You have read ${pct(end, I.total)}% of this page` + (end < text.length ? ` (${pct(end, text.length)}% of this part)` : ' (all of this part)');
    if (end < text.length) r.more = `${text.length - end} more characters: litectl ${cmd} --from ${end}`;
    return r;
  };

  // read --section REF: the text of the section under heading REF.
  // r9t: `name` (instead of a ref) picks the heading with that text (exact, then
  // starting with it, then holding it; letter case ignored). A ref that is not a
  // heading reads the section it is in, and says so.
  lite.section = (n, from, doc, F, name) => {
    if (!RJ) return off();
    const I = pageIndex(F || null);
    let i = -1, note = null;
    if (name) {
      const w = norm(name).toLowerCase();
      const hs = [];
      I.blocks.forEach((b, j) => { if (b.h) hs.push([b.text.toLowerCase(), j]); });
      const pick = hs.find(([t]) => t === w) || hs.find(([t]) => t.startsWith(w)) || hs.find(([t]) => t.includes(w));
      if (!pick) return { ok: false, error: 'no heading on this page has that name', next: 'litectl outline (headings with refs) or litectl find "words"' };
      i = pick[1];
    } else {
      const bad = check(n, doc, false);
      if (bad) return bad;
      const el = byRef(n);
      // r9u fix6: the element's own block first, then a block inside it, and only then a
      // block around it. Before, a wrapper that holds site text and the headings (its
      // own text comes before the h1) was found first, so a heading's ref read as "not
      // under any heading".
      i = I.blocks.findIndex((b) => b.el === el);
      if (i < 0) i = I.blocks.findIndex((b) => b.el && el.contains(b.el));
      if (i < 0) i = I.blocks.findIndex((b) => b.el && b.el.contains(el));
      if (i < 0) return { ok: false, error: `[${n}] holds no text`, next: `litectl outline, then litectl read --section REF or NAME (a heading)` };
      if (!I.blocks[i].h) {
        const sec = sectionOf(I, i);
        if (!sec) return { ok: false, error: `[${n}] is not under any heading`, next: `litectl read ${n} (its own text) or litectl read --all` };
        i = I.blocks.indexOf(sec);
        note = `[${n}] is not a heading; this is the section it is in`;
      }
    }
    const hr = bref(I.blocks[i]);
    const r = cutRead(I, I.blocks.slice(i, sectionEnd(I, i)), from, `read --section ${hr}`);
    r.part = `section [${hr}]`;
    if (note) r.note = note;
    return r;
  };

  // read --article: the main text in one go, without menus, sidebars and adverts.
  const NOT_ARTICLE = 'nav, aside, footer, form, button, select, [role=navigation], [role=complementary], [role=contentinfo], ' +
    '[role=search], [role=banner], [role=menu], [role=dialog], [aria-hidden=true], [hidden], .navbox, .infobox, .sidebar, .advert, .ad, .ads, ' +
    '[class*="advert"], [id^="ad-"], [class^="ad-"], [class*=" ad-"], [class*="sponsor"], [class*="cookie"], [class*="promo"], ' +
    '[class*="related"], [class*="share"], [class*="newsletter"], .mw-editsection, .reference, sup.reference, ' +
    // r9u fix5: site notices and donation or fundraising banners (Wikipedia puts its
    // banner inside <main>).
    '#siteNotice, #centralNotice, [class*="donat"], [id*="donat"], [class*="fundrais"], [id*="fundrais"]';
  const articleRoot = () => {
    const cands = [...document.querySelectorAll('article, main, [role=main], [itemprop=articleBody]')];
    let best = null, bestLen = 0;
    const score = (e) => [...e.querySelectorAll('p')].reduce((s, p) => s + (p.textContent || '').length, 0);
    for (const c of cands) { const l = score(c); if (l > bestLen) { best = c; bestLen = l; } }
    if (best && bestLen > 500) return best;
    // No marked article: the parent of the most paragraph text.
    const by = new Map();
    for (const p of document.querySelectorAll('p')) {
      const len = (p.textContent || '').length, par = p.parentElement;
      if (par) by.set(par, (by.get(par) || 0) + len);
      const gp = par && par.parentElement;
      if (gp) by.set(gp, (by.get(gp) || 0) + len / 2);
    }
    for (const [e, l] of by) if (l > bestLen) { best = e; bestLen = l; }
    return best || document.body;
  };
  lite.article = (from, F) => {
    if (!RJ) return off();
    const I = pageIndex(F || null), root = articleRoot();
    const full = I.blocks.filter((b) => {
      if (!root.contains(b.el) || b.frame) return false;
      if (b.el.closest(NOT_ARTICLE)) return false;
      if (b.h) return true;
      // Mostly links (menus, tag lists): leave out.
      const links = [...b.el.querySelectorAll('a')].reduce((s, a) => s + norm(a.textContent).length, 0);
      if (links > 0.5 * b.text.length) return false;
      return words(b.text) >= 3;
    });
    // r9u fix5: text that is not shown (a banner not yet slid in) is not the article,
    // unless most of the article is not shown (sections folded shut on a narrow page).
    let list = full;
    if (OPTS.lookhidden !== false) {
      const vis = full.filter((b) => shown(b.el));
      const len = (l) => l.reduce((n, b) => n + b.text.length, 0);
      if (len(vis) >= 0.5 * len(full)) list = vis;
    }
    if (FIX8) {
      // r9u fix8: leave out citation lists, hatnotes, contents boxes and the end sections
      // that are only references or links (References, Notes, See also, External links,
      // Further reading, Bibliography, Sources, Citations), each to the next heading of
      // the same or a higher level. Body sections, however late, are kept.
      const EXTRA = '.references, .reflist, .mw-references-wrap, .hatnote, .toc, #toc, .catlinks, .mw-jump-link, .noprint, .metadata, .ambox, .sistersitebox, .navbox, ol.references, [role=note]';
      const ENDS = /^(references|notes|notes and references|footnotes|see also|external links|further reading|bibliography|sources|citations|works cited)\b/i;
      const kept = [];
      let skip = 0;
      for (const b of list) {
        if (b.h) {
          if (skip && b.h <= skip) skip = 0;
          if (!skip && ENDS.test(norm(b.text).replace(/\[edit\]$/i, '').trim())) { skip = b.h; continue; }
        }
        if (skip) continue;
        if (b.el.closest(EXTRA)) continue;
        // A heading's own edit link ("History[edit]") is not text of the article.
        kept.push(b.h && /\[edit\]\s*$/i.test(b.text) ? { ...b, text: b.text.replace(/\s*\[edit\]\s*$/i, '') } : b);
      }
      list = kept;
    }
    const r = cutRead(I, list, from, 'read --article');
    // Round 6 (#148, LITE_ARTICLE_WARN): say at the top when much prose or a set of
    // comments was left out, and which command reads it.
    if (OPTS.article_warn) {
      const kept = new Set(list), CHROME = 'nav, header, footer, aside, menu, [role=navigation], [role=banner], [role=contentinfo], [role=menu], [role=search]';
      const COMMENT = /(^|[\s_-])(comments?|commtext|replies|reply-list|discussion)([\s_-]|$)/i;
      let lw = 0, lc = 0, big = 0, comm = 0;
      const inW = list.reduce((n, b) => n + words(b.text), 0);
      for (const b of I.blocks) {
        if (kept.has(b) || b.frame || b.h || b.el.closest(CHROME)) continue;
        const w = words(b.text);
        if (w < 8) continue;
        const links = [...b.el.querySelectorAll('a')].reduce((x, a) => x + norm(a.textContent).length, 0);
        if (links > 0.5 * b.text.length) continue;
        lw += w; lc++;
        if (w >= 150) big++;
        for (let e = b.el; e && e !== document.body; e = e.parentElement) {
          if (COMMENT.test((e.id || '') + ' ' + (typeof e.className === 'string' ? e.className : ''))) { comm++; break; }
        }
      }
      const what = [];
      if (comm >= 3) what.push(`${comm} comment blocks`);
      if (big) what.push(`${big} long paragraph${big > 1 ? 's' : ''}`);
      if (comm >= 3 || big || lw > Math.max(300, 0.5 * inW)) {
        r.left_out = `${lw} words of page text in ${lc} block${lc === 1 ? "" : "s"} are not in this reply` + (what.length ? ` (${what.join(', ')})` : '') +
          ': litectl read --all reads everything, litectl find TEXT searches it';
      }
    }
    if (list.reduce((n, b) => n + b.text.length, 0) < 300) r.note = 'no main article found on this page: litectl outline, litectl read --all or litectl find TEXT';
    r.part = `article (${root.tagName.toLowerCase()}${root.id ? '#' + root.id : ''})`;
    r.title = clean(document.title, 80);
    return r;
  };

  // Short description of an element that is not ours, e.g. the thing covering a button.
  const describe = (el) => {
    let s = el.tagName.toLowerCase();
    if (el.id) s += '#' + el.id;
    else if (el.classList.length) s += '.' + el.classList[0];
    const tx = clean(el.innerText, 50);
    if (tx) s += ` "${tx}"`;
    if (interactive(el)) s = `[${refOf(el)}] ` + s;
    return s;
  };

  // Refuse stale, missing, hidden or disabled targets. Returns a refusal or null.
  function check(n, doc, act) {
    if (doc && doc !== lite.doc) return { ok: false, error: 'the page has changed since your last snapshot; old refs are void', next: 'litectl snapshot' };
    const el = byRef(n);
    // prod3 (fault C2): a bare number is a ref; if a control is named that number, say
    // how to reach it by name instead.
    if (!el) {
      if (P3 && act === true && /^\d+$/.test(String(n)) && nameHits3(String(n)).hits.length)
        return { ok: false, error: `no [${n}] on this page; nothing was done (a bare number is a ref)`, next: `litectl click name:${n} (the control named ${n}), or litectl snapshot` };
      return { ok: false, error: `no [${n}] on this page`, next: 'litectl snapshot' };
    }
    if (!el.isConnected) return { ok: false, error: `[${n}] is stale: the page removed or re-drew it`, next: 'litectl snapshot' };
    if (!act) return null;
    if (P4 && act === true && listed.has(n) && listed.get(n) !== listKey(el)) {
      return { ok: false, error: `[${n}] is stale: it was "${pq(listed.get(n), 40)}" when listed and is now "${pq(listKey(el), 40)}"; nothing was done`,
        next: `litectl snapshot (or litectl click 'name:...' by its new name)` };
    }
    // prod4 (fault E): what was typed (`3`, `[3]`) is also the exact name of another
    // shown control: refuse and give both ways.
    if (P4 && act === true && lite.typedRef != null) {
      const typed = String(lite.typedRef);
      const want = [...new Set([typed, String(n)])];
      // Cheap first pass on the raw text, then the shown test, so a ref click stays fast.
      const W = want.map((w) => w.toLowerCase());
      const same = (x) => W.includes(clean(unhide(x || ''), 200).toLowerCase());
      const other = [...document.querySelectorAll('a,button,input,summary,[role],[onclick],[tabindex]')]
        .filter((e) => e !== el && interactive(e) && (same(e.textContent) || same(e.getAttribute('aria-label')) || same(e.value)) && shown(e))
        .slice(0, 3).map((e) => ({ ref: refOf(e), line: lineOf(e), el: e }));
      if (other.length) {
        const nm = clean(unhide(nameOf(other[0].el)), 40);
        return { ok: false, error: `"${clean(typed, 20)}" is both ref [${n}] (${clean(lineOf(el).replace(/^\[\d+\] /, ''), 60)}) and the name of ${other[0].line}; nothing was done`,
          next: `litectl click ref:${n} (the ref) or litectl click name:NAME (the control named so, see below)`, candidates: [lineOf(el), ...other.slice(0, 3).map((x) => x.line)] };
      }
    }
    // Site test 57 (primereact.dev): a slider whose real control is a range input hidden
    // the accessible way (1 px, clipped, still focusable) could not be given keys:
    // "[N] is hidden". Keys go to whatever has the focus, seen or not, so a key press on
    // such a field is allowed.
    const srOnly = () => {
      if (!lite.pressing || !/^(INPUT|SELECT|TEXTAREA)$/.test(el.tagName) || el.disabled || el.type === 'hidden') return false;
      if (lite.pressing === 2 && el.type !== 'range') return false; // a value only for a clipped slider
      const cs = getComputedStyle(el);
      if (cs.display === 'none' || cs.visibility === 'hidden' || !drawnChain(el)) return false;
      for (let x = el.parentElement, k = 0; x && k < 3; x = x.parentElement, k++) if (shown(x)) return true;
      return false;
    };
    if (!shown(el) && !srOnly()) {
      // r9u fix6: name the control(s) that open the closed part around it, by ref, so
      // the agent does not go round snapshot -> hidden -> snapshot.
      const chain = FIX6 ? openChain(el) : [];
      if (chain.length) return { ok: false, error: `[${n}] is hidden: it sits in a closed menu or part`,
        next: 'open it first: ' + chain.map((o) => `litectl click ${refOf(o)}`).join(', then ') + `, then litectl click ${n}` };
      return { ok: false, error: `[${n}] is hidden`, next: 'litectl snapshot (it may sit in a closed menu or tab)' };
    }
    // Site test 97 (lightningdesignsystem.com): `hover` on a button marked aria-disabled
    // (its tooltip says why) was refused as disabled. A person can put the pointer on
    // it; only a click, a fill or a key is refused there.
    if (el.disabled || (el.getAttribute('aria-disabled') === 'true' && !lite.hover)) return { ok: false, error: `[${n}] is disabled`, next: 'litectl snapshot' };
    return null;
  }

  // Round 5: settings from lite (window.__liteOpts is set in this same world).
  const OPTS = window.__liteOpts || {};
  // Scroll the element into view and find a point on it that is not covered by
  // something else. Returns {x, y} or a refusal naming what covers it.
  const target = (el, n) => {
    el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' });
    // A hidden styled checkbox is clicked through its label, like a person would.
    let box = el;
    if (el.getBoundingClientRect().width < 1 && el.labels && el.labels.length) box = el.labels[0];
    const r = box.getBoundingClientRect();
    const root = el.getRootNode();
    const at = (x, y) => (root.elementFromPoint ? root : document).elementFromPoint(x, y);
    let hit = null;
    for (const [fx, fy] of [[0.5, 0.5], [0.25, 0.5], [0.75, 0.5], [0.5, 0.25], [0.5, 0.75]]) {
      const x = r.left + r.width * fx, y = r.top + r.height * fy;
      const h = at(x, y);
      if (h && (box.contains(h) || el.contains(h) || (h.control && h.control === el) ||
                (el.labels && [...el.labels].some((l) => l.contains(h))))) return { x, y };
      hit = hit || h;
    }
    // Site test 40 (jqueryui.com): a radio hidden the accessible way (1 px, clipped) lay
    // under its fieldset and `click Paris` was refused as covered. Its shown label is
    // the control a person presses.
    if (box === el && el.tagName === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio') && el.labels) {
      const lb = [...el.labels].find(shown);
      if (lb) { const q = target(lb, n); if (q.ok !== false) return q; }
    }
    // Site test 91 (fomantic-ui.com): a checkbox, radio or switch whose input lies under
    // a label beside it that is not tied to it by `for` (the page's script takes the
    // click on either) was refused as covered by that label. A label with no `for`, in
    // the input's own parent, the only label there and holding no control of its own,
    // is that input's label: it is the thing a person presses.
    if (box === el && hit && el.tagName === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio') && el.parentElement) {
      const lb = hit.closest ? hit.closest('label') : null;
      if (lb && lb.parentElement === el.parentElement && !lb.htmlFor && !lb.control &&
          el.parentElement.querySelectorAll('label').length === 1 && el.parentElement.querySelectorAll('input, select, textarea, button').length === 1) {
        const lr = lb.getBoundingClientRect();
        const x = lr.left + Math.min(lr.width / 2, 12), y = lr.top + lr.height / 2;
        const h = at(x, y);
        if (h && lb.contains(h)) return { x, y };
      }
    }
    // Evals 3: a link whose words run over two lines has a box whose middle (and the
    // other four points) can lie on the paragraph around it, not on the link; it was
    // refused as covered by its own paragraph. Try the middle of each line's own box.
    if (box.getClientRects) {
      for (const q of [...box.getClientRects()].slice(0, 6)) {
        if (q.width < 2 || q.height < 2) continue;
        const x = q.left + q.width / 2, y = q.top + q.height / 2;
        const h = at(x, y);
        if (h && (box.contains(h) || el.contains(h))) return { x, y };
      }
    }
    // Web test 32: a button cut off by the edge of a row that cannot scroll, with a strip
    // still in view, was refused as off screen. A person clicks the strip.
    {
      const vw = document.documentElement.clientWidth, vh = document.documentElement.clientHeight;
      const l = Math.max(r.left, 0), t = Math.max(r.top, 0), rt = Math.min(r.right, vw), b = Math.min(r.bottom, vh);
      if (rt - l >= 4 && b - t >= 4 && (rt - l < r.width || b - t < r.height)) {
        for (const fx of [0.5, 0.25, 0.75]) {
          const x = l + (rt - l) * fx, y = t + (b - t) / 2;
          const h = at(x, y);
          if (h && (box.contains(h) || el.contains(h))) return { x, y };
          hit = hit || h;
        }
      }
    }
    // Site test 47 (vuetifyjs.com): a select's own input (it takes no pointer events) was
    // refused as covered by the field drawn around it. What lies over the point is the
    // control's own wrapper (it holds the control, at most three levels up): a person's
    // click there lands on the wrapper and reaches the same handlers. Allowed.
    if (hit && hit !== document.body && hit !== document.documentElement && hit.contains(el)) {
      let up = 0;
      for (let a = el.parentElement; a && a !== hit; a = a.parentElement) up++;
      if (up < 3) return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
    }
    // Site test 105 (varlet.pages.dev): an option's words were refused as covered by the
    // option's own empty layer (a box with no text laid over the whole option, for its
    // press effect). A click there rises to the same option. Allowed when the cover is
    // empty, shares a holder with the target (at most two levels up) and fills it.
    if (hit && hit !== document.body && hit !== document.documentElement && !hit.firstElementChild && !(hit.textContent || '').trim()) {
      const hp = hit.parentElement;
      if (hp && hp.contains(el)) {
        let up = 0;
        for (let a = el.parentElement; a && a !== hp; a = a.parentElement) up++;
        const a1 = hit.getBoundingClientRect(), a2 = hp.getBoundingClientRect();
        if (up < 2 && Math.abs(a1.width - a2.width) <= 4 && Math.abs(a1.height - a2.height) <= 4) return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
      }
    }
    if (!hit) return { ok: false, error: `[${n}] is off screen and could not be scrolled into view`, next: 'litectl snapshot' };
    // The cover's text is page text: it goes in covered_by (shown below the marker).
    return { ok: false, error: `[${n}] is covered by another element (see covered_by)`, covered_by: describe(hit),
      next: 'close or answer that first (its ref, or litectl press Escape), then litectl snapshot (litectl playbook covered)' };
  };

  // Mouse-like event sequence at (x, y). These are untrusted DOM events (isTrusted is
  // false); trusted input is round 5. A synthetic click still runs the browser's own
  // action: links open, checkboxes toggle, submit buttons submit.
  const clickAt = (el, x, y) => {
    // Loop 2 (LITE_DEEP_CLICK): a person's click lands on the innermost element at that
    // point and rises to its containers. lite sent it to the named element itself, so a
    // click on a plain container (an answer's <li>) never reached the tile inside it
    // that holds the page's handler: "clicked", and nothing happened. For a plain
    // element the events now go to the innermost element at the point, inside it.
    if (!interactive(el)) {
      const root = el.getRootNode();
      const deep = (root.elementFromPoint ? root : document).elementFromPoint(x, y);
      if (deep && deep !== el && el.contains(deep)) el = deep;
    } else {
      // Web test 15: a control with another control inside it at that point (a link
      // inside a button): a person's click lands on the inner one, which opens the link.
      const root = el.getRootNode();
      const deep = (root.elementFromPoint ? root : document).elementFromPoint(x, y);
      let went = false;
      for (let a = deep; a && a !== el && el.contains(a); a = a.parentElement) {
        if (interactive(a)) { el = deep; went = true; break; }
      }
      // Site test 105 (varlet.pages.dev): a side-menu link (<a href> around a block)
      // cancels its own click and the page's handler is on the block inside it. The
      // events went to the link itself, the handler never ran: "clicked", no change. A
      // person's click lands on the innermost element at the point and rises through
      // the link, so the link's own action still runs. For a link, the same here.
      // (and for any other control: Varlet's select opens from a handler on a part inside it)
      if (!went && deep && deep !== el && el.contains(deep) && deep.nodeType === 1) el = deep;
    }
    // Site test 101 (mdui.org): a click on a web component went to its outer tag, and a
    // component that listens inside its shadow tree (a collapse item's header, a select's
    // field) did not react. A person's click lands on the innermost element at the
    // point, inside the shadow trees too, and rises from there (the events are composed).
    try {
      for (let k = 0; el.shadowRoot && k < 5; k++) {
        const d = el.shadowRoot.elementFromPoint(x, y);
        if (!d || d === el || d.getRootNode() !== el.shadowRoot) break;
        el = d;
      }
    } catch (_) {}
    const o = { bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, button: 0, view: window };
    const p = { ...o, pointerId: 1, pointerType: 'mouse', isPrimary: true };
    el.dispatchEvent(new PointerEvent('pointerover', p));
    el.dispatchEvent(new MouseEvent('mouseover', o));
    // Web test 3: a real pointer enters a thing before it clicks it; a page that arms its
    // link on mouseenter ignored lite's click. Enter events go to the element and what
    // holds it (they do not rise by themselves), then one move.
    {
      const chain = [];
      for (let e = el; e && e.nodeType === 1 && chain.length < 40; e = e.parentElement) chain.push(e);
      for (const e of chain.reverse()) { e.dispatchEvent(new PointerEvent('pointerenter', { ...p, bubbles: false })); e.dispatchEvent(new MouseEvent('mouseenter', { ...o, bubbles: false })); }
      // The page may put a new element in its place as the pointer comes in: the press
      // then lands on what is at the point now, as a person's would.
      if (!el.isConnected) {
        const now = document.elementFromPoint(x, y);
        if (now) el = now;
      }
      el.dispatchEvent(new PointerEvent('pointermove', p));
      el.dispatchEvent(new MouseEvent('mousemove', o));
    }
    el.dispatchEvent(new PointerEvent('pointerdown', { ...p, buttons: 1 }));
    const down = el.dispatchEvent(new MouseEvent('mousedown', { ...o, buttons: 1 }));
    if (down && el.focus) el.focus({ preventScroll: true });
    // Web test 12 (`click TARGET --hold S`): the button stays down for S seconds; the
    // release and the click come then (the reply does not wait for them).
    if (lite.hold > 0) {
      const held = el, ms = Math.min(lite.hold, 10) * 1000;
      setTimeout(() => {
        held.dispatchEvent(new PointerEvent('pointerup', p));
        held.dispatchEvent(new MouseEvent('mouseup', o));
        held.dispatchEvent(new MouseEvent('click', { ...o, detail: 1 }));
      }, ms);
      return true;
    }
    el.dispatchEvent(new PointerEvent('pointerup', p));
    el.dispatchEvent(new MouseEvent('mouseup', o));
    return el.dispatchEvent(new MouseEvent('click', { ...o, detail: 1 }));
  };

  const isText = (el) => (el.tagName === 'INPUT' && !['checkbox', 'radio', 'submit', 'button', 'reset', 'image', 'range', 'color', 'file'].includes(el.type)) ||
    el.tagName === 'TEXTAREA' || el.isContentEditable;

  // Replace the text in a text field. execCommand gives the page real-looking
  // beforeinput/input events; if it did not take (number/date fields), set the value
  // directly and send input + change ourselves.
  const typeInto = (el, text) => {
    el.focus({ preventScroll: true });
    if (el.isContentEditable) {
      const rg = document.createRange();
      rg.selectNodeContents(el);
      const s = getSelection(); s.removeAllRanges(); s.addRange(rg);
    } else if (el.select) el.select();
    // Site test 45: a type-ahead field that builds its filter from the keys it sees got
    // only the last key (`fill State al` offered Louisiana). Such a field (a combobox, or
    // one that says it completes) is typed into one key at a time, as a person types.
    const ahead = !el.isContentEditable && text !== '' && text.length <= 40 &&
      (el.getAttribute('role') === 'combobox' || el.hasAttribute('aria-autocomplete') || el.hasAttribute('list'));
    if (ahead) {
      document.execCommand('delete');
      for (const ch of text) {
        const kc = ch.toUpperCase().charCodeAt(0);
        const ko = { key: ch, keyCode: kc, which: kc, bubbles: true, cancelable: true, composed: true };
        el.dispatchEvent(new KeyboardEvent('keydown', ko));
        document.execCommand('insertText', false, ch);
        el.dispatchEvent(new KeyboardEvent('keyup', ko));
      }
      if (el.value === text) { el.dispatchEvent(new Event('change', { bubbles: true })); return; }
      if (el.select) el.select();
    }
    if (text === '') document.execCommand('delete');
    else document.execCommand('insertText', false, text);
    const now = el.isContentEditable ? el.innerText.replace(/\n$/, '') : el.value;
    if (now !== text && !el.isContentEditable) {
      const proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
      Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, text);
      el.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertText', data: text }));
    }
    // Web test 8: a date-picker script that re-reads its field on key-up never saw the text
    // lite put in, and emptied the field when the form was sent. A key-down and key-up
    // for the last character go with the text (the page cannot tell them from a typed one
    // except that they are untrusted).
    if (text !== '' && !el.isContentEditable) {
      const ch = text[text.length - 1], kc = ch.toUpperCase().charCodeAt(0);
      const ko = { key: ch, keyCode: kc, which: kc, bubbles: true, cancelable: true, composed: true };
      el.dispatchEvent(new KeyboardEvent('keydown', ko));
      el.dispatchEvent(new KeyboardEvent('keyup', ko));
    }
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };

  // Keys: name -> [key, code, keyCode]. Single characters are worked out below.
  const KEYS = {
    Enter: ['Enter', 'Enter', 13], Tab: ['Tab', 'Tab', 9], Escape: ['Escape', 'Escape', 27],
    Backspace: ['Backspace', 'Backspace', 8], Delete: ['Delete', 'Delete', 46], Space: [' ', 'Space', 32],
    ArrowUp: ['ArrowUp', 'ArrowUp', 38], ArrowDown: ['ArrowDown', 'ArrowDown', 40],
    ArrowLeft: ['ArrowLeft', 'ArrowLeft', 37], ArrowRight: ['ArrowRight', 'ArrowRight', 39],
    PageUp: ['PageUp', 'PageUp', 33], PageDown: ['PageDown', 'PageDown', 34], Home: ['Home', 'Home', 36], End: ['End', 'End', 35],
    Insert: ['Insert', 'Insert', 45], ContextMenu: ['ContextMenu', 'ContextMenu', 93],
  };
  for (let i = 1; i <= 12; i++) KEYS['F' + i] = ['F' + i, 'F' + i, 111 + i];
  const focusables = () => [...document.querySelectorAll('a[href],button,input,select,textarea,summary,[tabindex],[contenteditable=""],[contenteditable=true]')]
    .filter((e) => !e.disabled && e.type !== 'hidden' && +(e.getAttribute('tabindex') || 0) >= 0 && (shown(e) || kbdField(e, false)));

  // Press one key (with optional Control+/Shift+/Alt+/Meta+ prefixes) on the focused
  // element. Synthetic key events do nothing by themselves, so the browser's usual
  // result is done here when the page does not cancel the keydown: Enter submits a
  // form or clicks a button/link, Tab moves focus, characters are typed, and so on.
  const press = (el, spec) => {
    const parts = spec.split('+');
    let k = parts.pop();
    if (k === '' && spec.endsWith('+')) k = '+';
    const mods = new Set(parts.map((m) => m.toLowerCase()));
    let [key, code, kc] = KEYS[k] || (k.length === 1 ? [k, /[a-z]/i.test(k) ? 'Key' + k.toUpperCase() : /\d/.test(k) ? 'Digit' + k : '', k.toUpperCase().charCodeAt(0)] : [null]);
    if (!key) return { ok: false, error: `unknown key ${k}`, next: 'keys: Enter Tab Escape Backspace Delete Space Arrow* PageUp PageDown Home End Insert F1-F12, one character, Control+a (a right-click: litectl click TARGET --right)' };
    const o = { key, code, keyCode: kc, which: kc, bubbles: true, cancelable: true, composed: true,
      ctrlKey: mods.has('control') || mods.has('ctrl'), shiftKey: mods.has('shift'), altKey: mods.has('alt'), metaKey: mods.has('meta') };
    const plain = !o.ctrlKey && !o.altKey && !o.metaKey;
    const go = el.dispatchEvent(new KeyboardEvent('keydown', o));
    // Web test 6: WebKit clicks a button itself on an Enter keypress, even one lite made,
    // so lite's own click below made it two. A click seen during the keypress counts.
    let keyClicked = false;
    const sawClick = () => { keyClicked = true; };
    el.addEventListener('click', sawClick, true);
    if (go && plain && (key.length === 1 || key === 'Enter')) el.dispatchEvent(new KeyboardEvent('keypress', { ...o, charCode: key === 'Enter' ? 13 : key.charCodeAt(0) }));
    el.removeEventListener('click', sawClick, true);
    let did = 'key events only';
    if (go) {
      const t = el.tagName;
      if (key === 'Enter' && plain) {
        if (t === 'INPUT' && el.form && isText(el)) { el.form.requestSubmit(); did = 'submitted the form'; }
        else if (t === 'TEXTAREA' || el.isContentEditable) { document.execCommand('insertLineBreak'); did = 'new line'; }
        else if (t === 'A' || t === 'BUTTON' || t === 'SUMMARY' || ['button', 'link'].includes(el.getAttribute('role'))) { if (!keyClicked) el.click(); did = 'clicked'; }
      } else if (key === 'Tab') {
        const f = focusables(); const i = f.indexOf(el);
        const nx = f[(i + (o.shiftKey ? -1 : 1) + f.length) % f.length];
        if (nx) { nx.focus(); did = 'focus moved'; }
      } else if (key === ' ' && plain && !isText(el) && (t === 'BUTTON' || (t === 'INPUT' && ['checkbox', 'radio'].includes(el.type)) || el.getAttribute('role') === 'button')) {
        el.click(); did = 'clicked';
      } else if (t === 'INPUT' && el.type === 'range' && plain && ['ArrowRight', 'ArrowUp', 'ArrowLeft', 'ArrowDown', 'Home', 'End', 'PageUp', 'PageDown'].includes(key)) {
        // ...and arrow keys on a range input did nothing ("key events only"): made keys do
        // not move it. The value is stepped as the browser would, with input and change.
        const min = parseFloat(el.min || el.getAttribute('aria-valuemin') || '0'), max = parseFloat(el.max || el.getAttribute('aria-valuemax') || '100'), st = parseFloat(el.step) || 1, v0 = parseFloat(el.value);
        const big = Math.max(st, (max - min) / 10);
        const v = key === 'Home' ? min : key === 'End' ? max : v0 + ({ ArrowRight: st, ArrowUp: st, ArrowLeft: -st, ArrowDown: -st, PageUp: big, PageDown: -big })[key];
        const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
        set.call(el, String(Math.min(max, Math.max(min, v))));
        if (parseFloat(el.value) !== v0) {
          el.dispatchEvent(new Event('input', { bubbles: true, composed: true })); el.dispatchEvent(new Event('change', { bubbles: true }));
          did = `moved the slider to ${el.value}`;
        } else did = `the slider stays at ${el.value} (its ${v0 <= min ? 'lowest' : 'highest'} value)`;
      } else if (t === 'SELECT' && !el.multiple && plain && ['ArrowDown', 'ArrowUp', 'ArrowRight', 'ArrowLeft', 'Home', 'End'].includes(key)) {
        // Site test 88 (react-bootstrap): arrow keys on a focused select scrolled the page
        // and the option stayed. In a browser they step to the next enabled option, with
        // input and change.
        const os = [...el.options], i0 = el.selectedIndex;
        const dir = key === 'ArrowDown' || key === 'ArrowRight' || key === 'Home' ? 1 : -1;
        let i = key === 'Home' ? 0 : key === 'End' ? os.length - 1 : i0 + dir;
        const ok = (k) => k >= 0 && k < os.length && !os[k].disabled && !(os[k].parentElement && os[k].parentElement.tagName === 'OPTGROUP' && os[k].parentElement.disabled);
        while (i >= 0 && i < os.length && !ok(i)) i += (key === 'End' ? -1 : dir);
        if (ok(i) && i !== i0) {
          el.selectedIndex = i;
          el.dispatchEvent(new Event('input', { bubbles: true, composed: true })); el.dispatchEvent(new Event('change', { bubbles: true }));
          did = `chose option "${pq(norm(os[i].textContent), 40)}"`;
        } else did = `the select stays at "${pq(norm((os[i0] || {}).textContent || ''), 40)}" (no further option that way)`;
      } else if ((key === 'Backspace' || key === 'Delete') && isText(el)) {
        document.execCommand(key === 'Backspace' ? 'delete' : 'forwardDelete'); did = 'deleted';
      } else if (key.length === 1 && plain && isText(el)) {
        document.execCommand('insertText', false, key); did = 'typed';
      } else if (o.ctrlKey && key.toLowerCase() === 'a' && isText(el)) {
        if (el.select) el.select(); else document.execCommand('selectAll'); did = 'selected all';
      } else if (!isText(el) && ['PageDown', 'PageUp', 'Home', 'End', 'ArrowDown', 'ArrowUp', ' '].includes(key)) {
        const h = innerHeight * 0.85;
        const dy = { PageDown: h, ' ': h, PageUp: -h, ArrowDown: 40, ArrowUp: -40, Home: -1e9, End: 1e9 }[key];
        // Hostile-page test: in a tab that is not shown (an agent's session tab) WebKit
        // moves the page but sends no `scroll` event (those go out with a drawn frame),
        // so a list that loads more on scroll never grew and --scroll called the page
        // "at its end". lite sends the event itself when none has come: at once in a
        // hidden tab, after 100 ms elsewhere (a screen that is off draws no frames either).
        const y0 = scrollY; let seen = false;
        const mark = (e) => { if (e.target === document || e.target === window) seen = true; };
        addEventListener('scroll', mark, { capture: true });
        scrollBy({ top: dy, behavior: 'instant' }); did = 'scrolled';
        // Site test 80 (ionicframework.com): with the focus in an example's frame, PageUp
        // went to the frame, which does not scroll, and the reply still said "scrolled".
        // A person's key scrolls the page around the frame then; so does this one (a
        // frame of the same site), and a key that moved nothing says so.
        if (scrollY === y0) {
          let moved = false;
          try {
            for (let w = window, k = 0; !moved && w.parent && w.parent !== w && k < 5; k++) {
              w = w.parent;
              const p0 = w.scrollY;
              w.scrollBy({ top: dy < 0 ? Math.max(dy, -w.innerHeight * 0.85) : Math.min(dy, w.innerHeight * 0.85), behavior: 'instant' });
              if (w.scrollY !== p0) { moved = true; try { w.document.dispatchEvent(new Event('scroll', { bubbles: true })); } catch (_) {} }
            }
          } catch (_) { /* a frame of another site */ }
          did = moved ? 'scrolled the page around this frame' : 'no scroll (nothing here scrolls further that way)';
        }
        const tell = () => { removeEventListener('scroll', mark, { capture: true }); if (!seen && scrollY !== y0) document.dispatchEvent(new Event('scroll', { bubbles: true })); };
        if (document.visibilityState !== 'visible') tell(); else setTimeout(tell, 100);
      }
    }
    el.dispatchEvent(new KeyboardEvent('keyup', o));
    const at = interactive(el) ? ` at [${refOf(el)}]` : '';
    return { ok: true, did: `${spec}${at}: ${go ? did : 'the page took the key itself (it stopped the usual result of the key; see what changed below)'}` };
  };

  // Web test 7: words a page draws from its style sheet (::before / ::after content: "4 out
  // of 5" beside a rating) are in no text lite reads. Up to 30 such lines of shown
  // elements, words only (icon glyphs left out); pages over 3,000 elements are skipped.
  const styleText = () => {
    const outl = [];
    try {
      const all = document.body ? document.body.getElementsByTagName('*') : [];
      if (all.length > 3000) return outl;
      for (let i = 0; i < all.length && outl.length < 30; i++) {
        const e = all[i];
        for (const ps of ['::before', '::after']) {
          const c = getComputedStyle(e, ps).content;
          if (!c || c === 'none' || c === 'normal' || c[0] !== '"') continue;
          const t = clean(c.replace(/^"|"$/g, '').replace(/\\"/g, '"'), 120);
          // Words, or marks that carry meaning by their number (★★★, ***); single icon
          // glyphs and private-use characters (icon fonts) are left out.
          const marks = /^[★☆✩✪✭✮✯✰⭐*●○•✓✔✗✘]{1,12}$/u.test(t.replace(/\s/g, ''));
          if (!(marks || (t.length >= 3 && /[A-Za-z0-9]{2}/.test(t))) || !shown(e)) continue;
          if (!outl.includes(t)) outl.push(t);
        }
      }
    } catch (e) { /* none */ }
    return outl;
  };

  // What the page looks like now, for the "what changed" reply: snapshot lines by ref,
  // the visible text lines, the focused element, url and title.
  const state = () => {
    const lines = new Map();
    for (const x of collect()) if (x.ref) lines.set(x.ref, x.line);
    // Site test 108 (tremor.so): a tooltip holds a second copy of its words for screen
    // readers (a 1 px box), which the page's text gives right after the first with
    // nothing between: "Which KPIs...projectWhich KPIs...project". A line that is the
    // same words twice over (12 characters or more, with a space) is given once.
    const once = (t) => { const h = t.length / 2; return t.length >= 24 && t.length % 2 === 0 && t.slice(0, h) === t.slice(h) && t.slice(0, h).includes(' ') ? t.slice(0, h) : t; };
    const order = ((document.body && document.body.innerText) || '').split('\n').map((s) => clean(once(s.trim()), 120)).filter(Boolean);
    for (const t of styleText()) order.push(t);
    const text = new Set(order);
    // Web test 6: how often each line shows (a log that adds "click" a second time).
    const tcount = new Map();
    for (const l of order) tcount.set(l, (tcount.get(l) || 0) + 1);
    text.counts = tcount;
    // Site test 77 (oruga-ui.com): such lines are counted as well: a tooltip in a shadow
    // tree whose one word ("Tooltip") is also the page's heading was not seen as new.
    // Evals 2: text inside this page's own frames and open shadow roots counts too (a
    // click on a button in a frame replied "no visible change" while its answer showed
    // there). Bounded: 20 frames, 300 shadow hosts, 400 lines.
    {
      try {
        let n = 0;
        const add = (t) => { for (const l of String(t || '').split('\n')) { const c = clean(l, 120); if (c && n < 400) { text.add(c); tcount.set(c, (tcount.get(c) || 0) + 1); n++; } } };
        const walk = (doc, depth) => {
          if (!doc || depth > 2) return;
          let h = 0;
          for (const e of doc.querySelectorAll('*')) {
            if (e.shadowRoot && h++ < 300) { for (const c of e.shadowRoot.children) add(shText(c)); walk(e.shadowRoot, depth + 1); }
          }
          let f = 0;
          for (const fr of doc.querySelectorAll('iframe,frame')) {
            if (f++ >= 20) break;
            let d = null;
            try { d = fr.contentDocument; } catch (e) { d = null; }
            if (d && d.body) { add(d.body.innerText); walk(d, depth + 1); }
          }
        };
        walk(document, 0);
      } catch (e) { /* the page's own text still counts */ }
    }
    // r9u fix6: the addresses of this document's own frames (a button may load another
    // card into a frame: the page's text does not change, the frame's does).
    const frames = FIX6 ? [...document.querySelectorAll('iframe,frame')].map((f) => f.src || '') : [];
    const a = document.activeElement;
    const focus = a && a !== document.body && interactive(a) ? lineOf(a) : '';
    const se = document.scrollingElement || document.documentElement;
    return { lines, text, order: FIX6 ? order : null, frames, focus, url: location.href, title: document.title, sy: se ? se.scrollTop : scrollY, sh: se ? se.scrollHeight - innerHeight : 0, boxes: boxTops() };
  };
  let before = null;

  // ---- wait for text (work item 7) ---------------------------------------------------
  // Visible text = text a person could see: in a rendered element that is not
  // transparent (opacity or colour), not clipped to a dot and not pushed off the page.
  // innerText alone would count transparent text. Open shadow roots are included.
  const norm = (s) => String(s || '').replace(/\s+/g, ' ').trim();
  const slotBox = new WeakMap();
  const visLines = () => {
    if (!document.body) return [];
    const vis = new Map();
    const ok = (el) => {
      let v = vis.get(el);
      if (v !== undefined) return v;
      v = true;
      // Loop 1: in a tab that is not shown, a fade-in never runs (no animation frames),
      // so text waiting at opacity 0 is text a person would see: it counts for `wait`
      // there (`wait "You got"` ran out on a quiz result that `read` already gave).
      const cb0 = el.checkVisibility && !el.checkVisibility({ opacityProperty: document.visibilityState === 'visible', visibilityProperty: true }) ? contentsBox(el) : undefined;
      if (cb0 !== undefined) v = !!cb0;
      else if (el.checkVisibility && !el.checkVisibility({ opacityProperty: document.visibilityState === 'visible', visibilityProperty: true })) v = false;
      else {
        const cs = getComputedStyle(el);
        if (/rgba\([^)]*,\s*0\)$/.test(cs.color) || cs.color === 'transparent' || parseFloat(cs.fontSize) < 1) v = false;
        else {
          const r = el.getBoundingClientRect();
          if (r.width <= 1 || r.height <= 1 || r.right + scrollX <= 0 || r.bottom + scrollY <= 0) v = false;
        }
      }
      vis.set(el, v);
      return v;
    };
    // Round 3: text is joined per block, as a person reads it: text nodes inside the
    // same block (inline tags such as <b> or <a>) are joined with nothing between them,
    // so "Order <b>pla</b>ced" reads "Order placed"; a new block, a <br> or an
    // inline-block starts a new piece. `lines` keeps one entry per block.
    const lines = [];
    let cur = '', curBlock = null;
    const blocks = new Map();
    const blockOf = (el) => {
      if (blocks.has(el)) return blocks.get(el);
      const b = findBlock(el);
      blocks.set(el, b);
      return b;
    };
    const findBlock = (el) => {
      for (let e = el; e && e !== document.documentElement; e = e.parentElement || (e.getRootNode && e.getRootNode().host)) {
        const d = getComputedStyle(e).display;
        if (d !== 'inline' && d !== 'contents') return e;
      }
      return document.body;
    };
    const cut = () => { if (/\S/.test(cur)) lines.push(norm(cur)); cur = ''; };
    const walk = (root) => {
      const it = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
      for (let n = it.nextNode(); n; n = it.nextNode()) {
        if (n.nodeType === 3) {
          if (!/\S/.test(n.data) && !cur) continue;
          if (!n.parentElement || !ok(n.parentElement)) continue;
          // Site test 101 (mdui.org): bare text given to a web component is drawn in its
          // slot, which is the box there (a closed panel: height 0). It was judged by the
          // component's own box, so opening the panel was "no visible change".
          if (n.parentElement.shadowRoot && n.assignedSlot) {
            const sl = n.assignedSlot;
            let bx = slotBox.get(sl);
            if (bx === undefined) { try { bx = getComputedStyle(sl).display !== 'contents'; } catch (_) { bx = false; } slotBox.set(sl, bx); }
            if (bx && !ok(sl)) continue;
          }
          const b = blockOf(n.parentElement);
          if (b !== curBlock) { cut(); curBlock = b; }
          cur += n.data;
        } else {
          if (n.tagName === 'BR') cut();
          if (n.shadowRoot) { cut(); curBlock = null; walk(n.shadowRoot); cut(); curBlock = null; }
        }
      }
    };
    walk(document.body);
    cut();
    return lines;
  };
  const visText = () => norm(visLines().join(' '));
  const count = (hay, t) => {
    if (!t) return 0;
    let n = 0;
    for (let i = hay.indexOf(t); i >= 0; i = hay.indexOf(t, i + t.length)) n++;
    return n;
  };
  // Visible text before the last action and when its reply was made, for a later
  // stand-alone wait (text already there before the action does not count).
  let actText = null, replyText = null;
  const UNLOADED_LATE = "the page's load event has not fired yet (a file or frame is still on its way): controls that the page starts on load may not answer yet. litectl net shows what is waiting; litectl wait load waits for it";

  // Resolve when `t` is visible more often than `base` times (or gone, when `gone`).
  // The count to beat drops whenever the text disappears, so Done -> Loading -> Done
  // matches. Checks run on DOM changes, at the next animation frame or after 100 ms
  // (frames may stop in a hidden window), on transition/animation ends, and every
  // 500 ms as a backstop for style-only changes. `start` = visible lines at the start,
  // to show what did appear if it times out.
  // r9t: letter case is ignored unless `exact` (litectl --case); `t` comes folded
  // already. Running watches are kept so lite can stop them (cancelWaits).
  const watches = new Set();
  const fold = (x, exact) => (exact ? x : x.toLowerCase());
  const watch = (t, gone, base, ms, startText, exact) => new Promise((resolve) => {
    const t0 = performance.now();
    let low = base, done = false, pend = false, rafId = 0, toId = 0;
    const lines0 = new Set(String(startText || '').split('\n').map((x) => clean(x, 80)));
    // Cloud race 3: the controls shown when the wait began, so a wait that runs out can
    // name the ones that came since (a button the text was waiting behind).
    let refs0 = null;
    try { refs0 = new Set(collect().filter((x) => x.ref).map((x) => x.ref)); } catch (_) {}
    // Web test 9: frames here at the start, so a frame that came meanwhile can be named.
    let frames0 = null;
    try { frames0 = new Set(document.querySelectorAll('iframe, frame')); } catch (_) {}
    const finish = (ok) => {
      if (done) return;
      done = true;
      watches.delete(finish);
      mo.disconnect();
      cancelAnimationFrame(rafId); clearTimeout(toId); clearInterval(back); clearTimeout(dead);
      removeEventListener('transitionend', kick, true);
      removeEventListener('animationend', kick, true);
      const r = { ok, ms: Math.round(performance.now() - t0) };
      if (!ok) {
        r.timeout = true;
        // Site test 61: the text was on the page before the action (a tooltip still open).
        if (!gone && base > 0) r.already = base;
        // Same visibility test as the match itself: off-screen, transparent and
        // zero-size text is neither matched nor shown.
        const now = visLines().map((x) => clean(x, 80)).filter(Boolean);
        r.seen = now.filter((x) => !lines0.has(x)).slice(0, 2);
        try { if (refs0) r.new_controls = collect().filter((x) => x.ref && !refs0.has(x.ref)).slice(0, 5).map((x) => x.line); } catch (_) {}
        try {
          if (frames0) {
            const nf = [...document.querySelectorAll('iframe, frame')].filter((f) => !frames0.has(f) && shown(f));
            if (nf.length) (r.new_controls = r.new_controls || []).push(`${nf.length} new frame${nf.length === 1 ? '' : 's'} came meanwhile (its text is not counted by this wait: litectl read, or litectl find TEXT)`);
          }
        } catch (_) {}
      }
      resolve(r);
    };
    const check = () => {
      if (done) return;
      const c = count(fold(visText(), exact), t);
      if (gone ? c === 0 : c > low) return finish(true);
      if (c < low) low = c;
    };
    const run = () => { if (!pend) return; pend = false; cancelAnimationFrame(rafId); clearTimeout(toId); check(); };
    const kick = () => {
      if (pend || done) return;
      pend = true;
      rafId = requestAnimationFrame(run);
      toId = setTimeout(run, 100);
    };
    const mo = new MutationObserver(kick);
    mo.observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
    addEventListener('transitionend', kick, true);
    addEventListener('animationend', kick, true);
    const back = setInterval(kick, 500);
    const dead = setTimeout(() => { check(); if (!done) finish(false); }, ms);
    watches.add(finish);
    check();
  });
  lite.cancelWaits = () => { for (const f of [...watches]) f(false); return { ok: true }; };
  // r9t frames: lite calls this in every frame when an action starts elsewhere, so a
  // later wait here counts only text that appears after it (as for the frame's own actions).
  lite.mark = () => { actText = visText(); replyText = null; touched.clear(); noteTouched = !!TRK; return { ok: true }; };

  // Stand-alone wait. mode: 'after' (default: ignore text that was there before the
  // last action), 'now' (any visible copy counts), 'new' (a new page: any copy counts).
  lite.wait = (text, gone, mode, ms, exact) => {
    const t = fold(norm(text), exact);
    const vt = fold(visText(), exact);
    let base = 0;
    if (!gone && mode === 'after' && actText !== null) {
      base = Math.min(count(fold(actText, exact), t), replyText === null ? Infinity : count(fold(replyText, exact), t), count(vt, t));
      // Written again since the action (Done -> Loading -> Done): it counts as new.
      for (const e of touched) if (e.isConnected && e !== document.body && e.textContent.length < 2000 && count(fold(norm(e.textContent), exact), t)) { base = 0; break; }
    }
    const start = visLines().join('\n');
    return watch(t, gone, base, ms, start, exact);
  };
  // Started by act() when the action carries --wait; lite then awaits lite.waited().
  let pendingWait = null;
  lite.waited = () => pendingWait || Promise.resolve(null);

  // Shown controls whose name or visible text is exactly `arg` (letter case ignored),
  // and, when there is not exactly one, those that hold it (`near`).
  const nameHits = (arg) => nameHits3(arg);
  // prod3: the click-by-name rules (fault C in runs/r9u/prod3).
  //  1. Exact name (case, spacing and invisible characters ignored) wins, but only when no
  //     other shown control has the same name once symbols are ignored too ("Delete" and
  //     "+ Delete", "log out" and "LOG-OUT", "Next ›" and "Next »": refused, both listed).
  //  2. No exact name: the one control whose name is the same once symbols are ignored.
  //  3. Then the one control whose name starts with the asked words ("Book" = "Book a
  //     tour"), unless the rest of its name holds a risk word ("Delete all", "Cancel
  //     subscription", "Submit order", "Delete everything"): refused, with candidates.
  //  2 and 3 are not exact: the reply's did: line says so and names what was clicked.
  const nameHits3 = (arg) => {
    const want = deacc(clean(unhide(arg), 200).toLowerCase());
    const all = collect().filter((x) => x.ref);
    const names = (e) => [deacc(clean(unhide(nameOf(e) || ''), 200).toLowerCase()), deacc(clean(unhide(e.innerText || ''), 200).toLowerCase())];
    const ww = nameWords(want).join(' ');
    const wn = (x) => { const e = byRef(x.ref); return e ? names(e).map((t) => nameWords(t).join(' ')) : []; };
    // Web test 15: a control inside another of the same name (a link inside a button) is
    // one control to a person: the inner one stands for both.
    const inner = (list) => {
      const els = list.map((x) => byRef(x.ref));
      return list.filter((x, i) => !els.some((o, j) => j !== i && o && els[i] && o !== els[i] && els[i].contains(o)));
    };
    const exact = inner(all.filter((x) => { const e = byRef(x.ref); return e && names(e).includes(want); }));
    const same = inner(ww ? all.filter((x) => wn(x).includes(ww)) : []);
    let hits = [], loose = false, risky = null, how = '';
    // prod4 (fault F): accents are folded, so "Resume" and "Résumé" both match either
    // spelling; when exactly one control has the name exactly as typed (accents kept),
    // that one is meant.
    const rawWant = clean(unhide(arg), 200).toLowerCase();
    const rawExact = P4 && exact.length > 1 ? exact.filter((x) => { const e = byRef(x.ref); return e && [clean(unhide(nameOf(e) || ''), 200).toLowerCase(), clean(unhide(e.innerText || ''), 200).toLowerCase()].includes(rawWant); }) : [];
    if (rawExact.length === 1) {
      hits = rawExact;
    } else if (exact.length === 1 && (same.every((x) => x === exact[0] || x.ref === exact[0].ref) || /[^\p{L}\p{N}\s]/u.test(rawWant))) {
      // Web test 14: ...or the name was typed with its symbols (CLICK ME!! beside CLICK ME!!!):
      // the one control spelled exactly so is meant.
      hits = exact;
    } else if (exact.length > 1) {
      hits = exact;
    } else if (exact.length === 1 || same.length) {
      // Same once symbols and case are ignored: one is a loose hit; two or more (with or
      // without an exact one among them) are ambiguous.
      hits = exact.length === 1 ? [...new Set([exact[0], ...same])] : same;
      loose = true; how = 'symbols and case ignored';
    } else if (ww && OPTS.nameloose) {
      const pre = all.filter((x) => wn(x).some((t) => t.startsWith(ww + ' ')));
      if (pre.length === 1) {
        const rest = wn(pre[0]).find((t) => t.startsWith(ww + ' ')).slice(ww.length + 1).split(' ');
        const bad = rest.filter((w) => RISK.has(w));
        if (bad.length) risky = { line: pre[0].line, word: bad[0] };
        else { hits = pre; loose = true; how = 'its name starts with those words'; }
      } else if (pre.length > 1) {
        hits = pre; loose = true; how = 'their names start with those words';
      }
    }
    if (!hits.length && !risky && FIX6) { hits = pointerHits(want); if (hits.length) { loose = true; how = 'symbols and case ignored'; } }
    // Web test 25: with a modal dialog open, a name that one control in the dialog and
    // others behind it share means the one in the dialog (the others cannot be pressed).
    if (hits.length > 1) {
      try {
        const ms = [...document.querySelectorAll('[aria-modal="true"], dialog[open]')].filter((d) => shown(d) && (d.tagName !== 'DIALOG' || d.matches(':modal')));
        const top = ms[ms.length - 1];
        if (top) { const inside = hits.filter((x) => { const e = byRef(x.ref); return e && top.contains(e); }); if (inside.length && inside.length < hits.length) hits = inside; }
      } catch (e) { /* no modal */ }
      // ...and one the page has shut off (inert, or aria-hidden while a dialog is up) is
      // not meant when another is not.
      if (hits.length > 1) {
        const live = hits.filter((x) => { const e = byRef(x.ref); return e && !e.closest('[inert], [aria-hidden="true"]'); });
        if (live.length && live.length < hits.length) hits = live;
      }
    }
    let near = risky ? [risky] : hits.length > 1 ? hits : hits.length ? [] : all.filter((x) => { const e = byRef(x.ref); return e && names(e).some((t) => t.includes(want)); });
    let holds = !hits.length && near.length > 0;
    if (!hits.length && !near.length) near = closest(want, all.filter((x) => byRef(x.ref)).map((x) => ({ x, n: names(byRef(x.ref))[0] }))).map((c) => c.x);
    const hidden = hits.length || risky ? [] : hiddenNear(want);
    if (hidden.exact) holds = true;
    // prod4 (fault G): the one hit shows one thing and is named another. Refused when
    // either holds a danger word (delete, cancel, pay...) or another control also holds
    // the typed words ("Keep" v "Keep it"); the reply lists them.
    let clash = null;
    if (P4 && hits.length === 1) {
      const e = byRef(hits[0].ref);
      const nm = e ? nameOf(e) : '';
      const sh = e ? shownOther(e, nm) : '';
      if (sh) {
        const dw = [...nameWords(deacc(nm)), ...nameWords(deacc(sh))].find((w) => DANGER.has(w) || RISK.has(w));
        const tw = nameWords(want).join(' ');
        // Site test 87 (eui.elastic.co): an accordion's title was refused as "not clear"
        // because its own arrow button holds the same words: it is named by the title
        // (aria-labelledby) and opens the same thing (aria-controls). That is the same
        // control twice, not another one.
        const twin = (x) => {
          try {
            const o = byRef(x.ref);
            if (!o || !e) return false;
            const lb = o.getAttribute('aria-labelledby'), c1 = o.getAttribute('aria-controls'), c0 = e.getAttribute('aria-controls');
            // (QA: the same aria-controls alone is not enough: "Sort" and "Sort descending"
            // can share one. The two must also have the same name.)
            return !!((lb && e.id && lb.split(/\s+/).includes(e.id)) || (c1 && c0 && c1 === c0 && nameOf(o) === nm));
          } catch (_) { return false; }
        };
        const others = all.filter((x) => x.ref !== hits[0].ref && tw && wn(x).some((t) => (' ' + t + ' ').includes(' ' + tw + ' ')) && !twin(x));
        // prod5 (fault 7b): what the page shows is what a person would click. When the
        // asked name is exactly the visible text (not a loose match) and no other control
        // holds the words, it is clicked; did: names both labels (`(shows "...")`). A
        // danger word on the hidden name alone no longer refuses it. Asking by the hidden
        // name while the visible text says something else with a danger word: refused.
        const shownExact = P5S && !loose && deacc(clean(unhide(sh), 200).toLowerCase()) === want;
        if (shownExact && !others.length) {
          // clicked; nothing to refuse
        } else if (dw || others.length) {
          clash = { line: hits[0].line, why: dw ? `it is named "${pq(nm, 40)}" but shows "${pq(sh, 40)}" ("${pq(dw, 20)}")` : `it is named "${pq(nm, 40)}" but shows "${pq(sh, 40)}", and another control holds the asked words`, others: others.slice(0, 3).map((x) => x.line) };
        }
      }
    }
    return { hits, near, hidden, loose, holds, risky, how, clash };
  };
  // fix2 (gap C): how alike two names are, 0..1: the better of letter-pair overlap
  // (typos, run-together words) and the share of the asked words found in the name.
  const nameWords = (s) => s.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim().split(' ').filter(Boolean);
  const alike = (a, b) => {
    const pa = (s) => { const m = new Map(), t = nameWords(s).join(' '); for (let i = 0; i + 1 < t.length; i++) { const p = t.slice(i, i + 2); m.set(p, (m.get(p) || 0) + 1); } return m; };
    const A = pa(a), B = pa(b);
    let both = 0, na = 0, nb = 0;
    for (const [p, c] of A) { na += c; both += Math.min(c, B.get(p) || 0); }
    for (const c of B.values()) nb += c;
    const dice = na + nb ? (2 * both) / (na + nb) : 0;
    const wa = nameWords(a), wb = new Set(nameWords(b));
    const share = wa.length ? wa.filter((w) => wb.has(w)).length / wa.length : 0;
    return Math.max(dice, 0.95 * share);
  };
  // The (up to) 3 entries of `list` ({n: name}) most like `want`, best first, if alike enough.
  const closest = (want, list, k = 3, min = 0.4) => list.map((c) => Object.assign(c, { s: c.n ? alike(want, c.n) : 0 }))
    .filter((c) => c.s >= min).sort((p, q) => q.s - p.s).slice(0, k);
  // Hidden controls whose name is close to `want`, each with the shown control(s) that
  // open the closed parts around it (a <details> summary, a button that names the hidden
  // part by id in aria-controls, data-* or href, or a menu button beside it).
  const hiddenNear = (want) => {
    const cands = [];
    const it = document.body ? document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT) : null;
    for (let el = it && it.nextNode(), seen = 0; el && seen < 3000; el = it.nextNode(), seen++) {
      if (interactive(el) && !isFrameEl(el) && !shown(el)) cands.push({ el, n: clean(nameOf(el) || el.textContent, 60) });
    }
    const best = closest(want, cands);
    // r9u fix6: a hidden control with the asked name itself (symbols and case ignored):
    // litectl's 5 s wait would not open its menu, so it replies at once.
    const ww = nameWords(want).join(' ');
    const exact = FIX6 && !!ww && best.some((c) => nameWords(c.n).join(' ') === ww);
    const lines = best.map((c) => {
      const chain = openChain(c.el);
      let line = `hidden: ${safeRole(c.el)} "${c.n}"`;
      if (chain.length) {
        const first = chain[0];
        line += ` (open first: ${shown(first) ? `[${refOf(first)}] ` : ''}"${clean(nameOf(first), 40)}"` +
          chain.slice(1).map((o) => `, then "${clean(nameOf(o), 40)}"`).join('') + ')';
      }
      return line;
    });
    lines.exact = exact;
    return lines;
  };
  // The controls that open the closed parts around `el`, outermost first (a <details>
  // summary, a control naming the closed part's id in aria-controls, data-* or href, or a
  // menu button / aria-haspopup opener beside it). r9u fix6: shared by hiddenNear and
  // check (a hidden ref's reply names them); the [hidden] attribute counts as closed.
  function openChain(el) {
    const chain = [];
    for (let h = el.parentElement; h && h !== document.body; h = h.parentElement) {
      const cs = getComputedStyle(h);
      const closed = (h.tagName === 'DETAILS' && !h.open) || cs.display === 'none' || cs.visibility === 'hidden';
      if (!closed) continue;
      let op = h.tagName === 'DETAILS' ? h.querySelector(':scope > summary') : null;
      if (!op && h.id) {
        const id = h.id;
        op = [...document.querySelectorAll('[aria-controls],[data-menu],[data-target],[data-bs-target],[data-toggle],[data-sub],a[href^="#"]')].find((o) =>
          o !== h && [...o.attributes].some((a) => (a.name === 'aria-controls' || a.name.startsWith('data-') || a.name === 'href') && a.value.replace(/^#/, '').split(/\s+/).includes(id)));
      }
      if (!op && h.parentElement) op = [...h.parentElement.children].find((o) => o !== h && (o.matches('button,[aria-expanded],[aria-haspopup],summary,[role=button]')));
      if (op) chain.unshift(op);
    }
    return chain;
  }
  // r9u fix6: no control has the name. Shown elements a script plainly handles (pointer
  // cursor, or an <a>/<li>/<span> with a data-* attribute) whose own text is the name
  // (symbols and case ignored), innermost only. Exactly one is a hit; several or none: [].
  const pointerHits = (want) => {
    const ww = nameWords(want).join(' ');
    if (!ww || !document.body) return [];
    const found = [];
    const it = document.createTreeWalker(document.body, NodeFilter.SHOW_ELEMENT);
    for (let el = it.nextNode(), seen = 0; el && seen < 6000; el = it.nextNode(), seen++) {
      if (IX_SKIP.has(el.tagName) || isFrameEl(el)) continue;
      const tc = el.textContent; // cheap first cut; innerText needs layout
      if (!tc || tc.length > 400) continue;
      const tx = el.innerText;
      if (!tx || tx.length > 200 || nameWords(tx).join(' ') !== ww || !shown(el)) continue;
      const hinted = [...el.attributes].some((a) => a.name.startsWith('data-')) || getComputedStyle(el).cursor === 'pointer';
      if (hinted) found.push(el);
    }
    const inner = found.filter((e) => !found.some((o) => o !== e && e.contains(o)));
    return inner.length === 1 ? [{ ref: refOf(inner[0]), line: lineOf(inner[0]) }] : [];
  };
  // r9t frames: the same, for lite to ask each frame when the top page has no match.
  // prod4 (fault D and the form qualifier): for each ref, the radio group it is in (the
  // legend of its fieldset, or the name of its role=radiogroup), and the heading or
  // legend of the form or fieldset it sits in. Page text: used only to choose a field.
  lite.fieldInfo = (refs) => {
    const out = {};
    const txt = (e) => (e ? clean(unhide(e.innerText || e.textContent || ''), 60) : '');
    let hs = null; // headings in page order, read once (prod6)
    for (const r of refs || []) {
      const el = byRef(+r);
      if (!el) continue;
      let group = '', ctx = '';
      const rg = el.closest('[role=radiogroup],[role=group],fieldset');
      if (rg) group = rg.tagName === 'FIELDSET' ? txt(rg.querySelector('legend')) : clean(nameOf(rg) || rg.getAttribute('aria-label') || '', 60);
      for (let a = el.parentElement; a && a !== document.body && !ctx; a = a.parentElement) {
        if (a.tagName === 'FORM' || a.tagName === 'FIELDSET' || a.tagName === 'SECTION' || a.getAttribute('role') === 'group' || a.getAttribute('role') === 'form') {
          const lg = a.tagName === 'FIELDSET' ? a.querySelector('legend') : null;
          const h = a.querySelector('h1,h2,h3,h4,h5,h6,[role=heading]');
          ctx = txt(lg) || a.getAttribute('aria-label') || txt(h) || '';
        }
      }
      // prod6 (tester 4: "fill \"Shipping Email\" x" refused): a field in no form,
      // fieldset or section takes the nearest heading before it as its qualifier.
      if (!ctx && (window.__liteOpts || {}).prod6 !== false) {
        if (!hs) hs = [...document.querySelectorAll('h1,h2,h3,h4,h5,h6,[role=heading]')];
        let last = null;
        for (const h of hs) {
          if (h.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING) last = h; else break;
        }
        ctx = txt(last);
      }
      // prod9 (tester 6 item 6): the field's value now, so litectl can check a fill
      // still holds before the next step acts (never for passwords: only whether set).
      const isPw = (el.type || '').toLowerCase() === 'password';
      const val = el.isContentEditable ? (el.innerText || '') : (el.type === 'checkbox' || el.type === 'radio') ? (el.checked ? 'on' : 'off') : String(el.value ?? '');
      out[r] = { group, ctx: clean(ctx, 60), value: isPw ? null : val.slice(0, 2000), set: val.length > 0 };
    }
    return { ok: true, info: out };
  };
  lite.names = (arg) => { const { hits, near, hidden, loose, risky } = nameHits(arg); return { hits: hits.map((x) => ({ ref: x.ref, line: x.line, loose: !!loose })), near: near.slice(0, 8).map((x) => x.line).concat(hidden), risky: risky ? risky.word : undefined }; };

  // One action. Checks the target, records the "before" state, then acts. lite then
  // waits for the page to settle and calls lite.changes().
  // prod3 (fault D2): while lite itself types or clicks, the edit watcher (FRAME_WATCH_JS,
  // same isolated world) does not take the page's trusted input events for the owner's.
  lite.act = (...a) => {
    if (P3) window.__liteAgentTyping = true;
    try { return actInner(...a); } finally { window.__liteAgentTyping = false; syncFocus(); }
  };
  let lastResized = false;
  const actInner = (kind, n, arg, doc, w, fh) => {
    lite.pressing = kind === 'press' ? 1 : kind === 'fill' ? 2 : 0;
    pendingWait = null;
    lastResized = false;
    looks.clear();
    moved.clear();
    // An action counts as a change: a read straight after it still waits for quiet
    // from this moment (matters with LITE_FAST_ACT, where the reply does not wait).
    lastMut = performance.now();
    let el = null;
    // Round 8 (LITE_NAME_CLICK): click by exact shown name (case ignored). Exactly one
    // match is clicked, with every check a ref click gets; otherwise nothing is done.
    let asked = null, byName = false;
    // Cloud race 3: `click css:SELECTOR` clicks the first shown, enabled element the
    // selector matches, with every check a ref click gets (covered, off screen...). With
    // `until` in steps it is a loop on the page: 'until text "You got": click css:...'.
    // Evals 3: `hover Export` where Export is plain text that opens a menu (no control has
    // that name): the one shown element whose own words are exactly that.
    if (kind === 'click' && !n && arg && !/^css:/i.test(arg) && !lite.dragTo) {
      let nh = null;
      try { nh = nameHits(arg); } catch (e) { nh = null; }
      // Site test 81 (shopify.dev): `click Done` clicked a line of a code editor in the
      // page whose words were "Done", while the example's frame had a button "Done".
      // Plain words of the page are taken only when no frame has a control of that name.
      if (nh && !nh.hits.length && !(Array.isArray(fh) && fh.length)) {
        const want = norm(arg).toLowerCase(), m = [];
        const all = document.querySelectorAll('body *');
        // The words may be split over tags inside (<b>Uni</b>ted Kingdom): the innermost
        // shown element whose whole text is exactly the words.
        for (let i = 0; i < all.length && i < 20000 && m.length < 9; i++) {
          const e = all[i], tc = e.textContent;
          if (!tc) continue;
          // Evals: ...or whose own words are exactly those, with more inside it that is not
          // shown (a menu's title, its closed items inside the same element).
          let own = false;
          if (tc.length > want.length + 40 || norm(tc).toLowerCase() !== want) {
            if (tc.length > 4000) continue;
            let o = '';
            for (const c of e.childNodes) if (c.nodeType === 3) o += c.nodeValue + ' ';
            if (norm(o).toLowerCase() !== want) continue;
            own = true;
          }
          if (!own && [...e.children].some((c) => norm(c.textContent).toLowerCase() === want)) continue;
          if (shown(e)) m.push(e);
        }
        // Web test 4: a plain click takes it too (a suggestion in a type-ahead list is a
        // plain element the page listens on): exactly one shown element with exactly the words.
        // Site test 110 (vaadin.com): `click Cancel` while the dialog (in a frame) was
        // shut clicked the italic word "Cancel" in a paragraph of the documentation,
        // three times, and said "clicked". A word inside running text (an inline tag in
        // a longer block, no hand cursor, nothing to press) is not taken: refused, and
        // its ref given for the case that it is meant.
        let prose = false;
        if (m.length === 1) {
          try {
            const e = m[0], pb = e.parentElement;
            const inl = /^(EM|I|B|STRONG|CODE|SPAN|MARK|U|SMALL|KBD|VAR|CITE|Q|DFN|ABBR)$/.test(e.tagName) && getComputedStyle(e).display.startsWith('inline');
            prose = !!(inl && pb && norm(pb.textContent).length > want.length + 30 && getComputedStyle(e).cursor !== 'pointer'
              && !e.closest('[role],[tabindex],[onclick],button,a[href],label,summary,li[class],td'));
          } catch (_) { prose = false; }
        }
        // ...and no plain words are pressed while a frame has not answered: the control
        // may be in it (the first `click Cancel` after the page's frames reloaded).
        if (m.length === 1 && lite.fsilent > 0) {
          return { ok: false, holds: true, error: `no control of the page has that name, and ${lite.fsilent} frame(s) did not answer in time (still loading?), so it may be in one of them; nothing was done`,
            next: `the same command again in a moment, or litectl ${lite.hover ? 'hover' : 'click'} ${refOf(m[0])} for the plain words on the page`,
            candidates: [`[${refOf(m[0])}] ${safeRole(m[0])} "${clean(norm(m[0].textContent), 60)}"`] };
        }
        if (prose) {
          return { ok: false, holds: true, error: `no control has that name; the one shown element with those words is a word in the page's running text, which is not something to press; nothing was done`,
            next: `a control of that name may be in something closed or in a frame that has not loaded: litectl find "${pq(arg, 40)}" (hidden text too), or litectl ${lite.hover ? 'hover' : 'click'} ${refOf(m[0])} if the word itself is meant`,
            candidates: [`[${refOf(m[0])}] ${safeRole(m[0])} "${clean(norm(m[0].textContent), 60)}" (in: "${clean(norm(m[0].parentElement.textContent), 70)}")`] };
        }
        const ok = m.length === 1;
        if (ok) { n = refOf(m[0]); doc = null; byName = true; asked = '(no control has that name: the one shown element with those words)'; }
        // Web test 24: several shown elements with exactly the words (accordion titles):
        // say so and list them, where the reply said only that no control has the name.
        // Site test 68 (baseweb.design): `hover "Hover me"` (three examples with those
        // words) listed a radio "hover" and two links instead: near names came first.
        else if (m.length > 1 && !(nh.hidden && nh.hidden.length)) {
          return { ok: false, holds: true, error: `${m.length >= 9 ? 'many' : m.length} shown elements have exactly those words and none is a listed control; nothing was done`,
            next: `litectl ${lite.hover ? 'hover' : 'click'} REF (one of the refs below; the first is the first on the page)`,
            candidates: m.slice(0, 8).map((e) => `[${refOf(e)}] ${safeRole(e)} "${clean(norm(e.textContent), 60)}"`) };
        }
      }
    }
    if (kind === 'click' && !n && arg && /^css:/i.test(arg)) {
      const sel = arg.slice(4).trim();
      let list;
      try { list = document.querySelectorAll(sel); } catch (_) {
        return { ok: false, error: 'not a valid CSS selector; nothing was clicked', next: "litectl click 'css:li.option:not(.done) button'" };
      }
      // Web test 3: a selector does not reach into shadow roots; when the page itself has
      // no match, the open shadow roots are searched too (snapshot --ids lists ids there).
      if (!list.length) {
        const found = [];
        const walk = (root, d) => {
          if (d > 4 || found.length > 200) return;
          for (const e of root.querySelectorAll('*')) if (e.shadowRoot) { try { found.push(...e.shadowRoot.querySelectorAll(sel)); } catch (x) { /* same selector */ } walk(e.shadowRoot, d + 1); }
        };
        walk(document, 0);
        list = found;
      }
      let first = null, k = 0;
      for (let i = 0; i < list.length && i < 20000; i++) if (shown(list[i]) && !list[i].disabled) { k++; if (!first) first = list[i]; }
      // Site test 64: keys and a value for a field that is clipped away in a shown parent.
      if (!first && (kind === 'press' || kind === 'fill')) for (let i = 0; i < list.length && i < 2000; i++) if (kbdField(list[i], kind === 'fill')) { k++; if (!first) first = list[i]; }
      if (!first) {
        // Web test 14: say why (a button at opacity 0 takes a person's click at its spot).
        let whyNot = '';
        try {
          const f = list[0], cs = getComputedStyle(f);
          whyNot = f.disabled ? '; the first is disabled' : cs.display === 'none' ? '; the first has display: none' : cs.visibility === 'hidden' ? '; the first has visibility: hidden'
            : (+cs.opacity === 0 || !f.checkVisibility({ opacityProperty: true })) ? '; the first is invisible (opacity 0) but takes a click at its place: litectl click css:SELECTOR-OF-WHAT-HOLDS-IT --at X,Y' : '';
        } catch (e) { /* no reason given */ }
        return { ok: false, error: `no shown element matches ${clean(sel, 80)} (${list.length} on the page, none shown and enabled${whyNot}); nothing was clicked`,
          next: `litectl query '${clean(sel, 80)}'` };
      }
      n = refOf(first); doc = null; byName = true;
      asked = `(first of ${k} shown for ${clean(sel, 60)})`;
    } else if (kind === 'click' && !n && arg && OPTS.nameclick) {
      const { hits, near, hidden, loose, holds, risky, how, clash } = nameHits(arg);
      if (P4 && clash) {
        return { ok: false, holds: true, error: `the control that matches "${clean(arg, 40)}" is not clear: ${clash.why}; nothing was done`,
          next: 'litectl click REF (one of the refs below) if you are sure', candidates: [clash.line, ...clash.others] };
      }
      if (P3 && risky) {
        return { ok: false, holds: true, error: `the only control starting with "${clean(arg, 40)}" is not an exact match and its name also says "${risky.word}"; nothing was done`,
          next: 'litectl click REF (the ref below) if that is really the one, or the exact name', candidates: [risky.line] };
      }
      // prod3 (fault C3): lite asked the frames first; the name is in a frame too.
      if (P3 && hits.length && Array.isArray(fh) && fh.length) {
        return { ok: false, holds: true, error: `${hits.length + fh.length} controls have that name (${hits.length} on the page, ${fh.length} in frames); nothing was done`,
          next: 'litectl click REF (one of the refs below)', candidates: hits.slice(0, 4).map((x) => x.line).concat(fh.slice(0, 4)) };
      }
      if (hits.length !== 1) {
        // fix2 (gap C): `hidden:` lines name controls in a closed menu and what opens it.
        // r9u fix5: `holds` = a shown control holds the words, so litectl replies at once.
        return { ok: false, holds: holds || undefined, error: hits.length ? `${hits.length} controls ${loose ? 'match that name (symbols and case ignored)' : 'have that name'}; nothing was done` : 'no shown control has exactly that name; nothing was done',
          next: near.length ? 'litectl click REF (one of the refs below)' : hidden.length ? 'open the menu named below first (click its ref), then click the name' : 'litectl snapshot or litectl find TEXT',
          candidates: near.slice(0, 8).map((x) => x.line).concat(hidden) };
      }
      n = hits[0].ref; doc = null; byName = true;
      if (P3 && loose) asked = `(asked: ${clean(arg, 40)}; not an exact match, ${how})`;
    }
    if (n) {
      // prod4: a control found by its name now is not checked against old listings.
      const bad = check(n, doc, byName && P4 ? 'name' : true);
      if (bad) return bad;
      el = byRef(n);
    } else if (kind !== 'press') {
      return { ok: false, error: `${kind} needs a ref number`, next: 'litectl snapshot' };
    } else if (document.activeElement && isFrameEl(document.activeElement)) {
      // r9t frames: a key with no ref goes to the focused element; when that is inside
      // a frame, lite sends the key on to that frame (route = its window index).
      const j = frameIndex(document.activeElement);
      if (j >= 0) return { ok: false, route: [j] };
    }
    // r9u fix6: a click on a plain element (an <li> found by query) whose only shown
    // control inside has the same text clicks that control: the page's handler often
    // looks at the clicked element itself, and a click on the <li> would close the menu.
    let via = 0;
    if (FIX6 && el && kind === 'click' && !interactive(el) && el.querySelectorAll) {
      const tw = nameWords(el.innerText || '').join(' ');
      const inner = tw ? [...el.querySelectorAll('*')].filter((c) => interactive(c) && shown(c) && nameWords(c.innerText || '').join(' ') === tw) : [];
      if (inner.length === 1) { via = n; el = inner[0]; n = refOf(el); }
    }
    // Site test 48 (nordhealth.design, web components): `fill css:nord-input Ada` was
    // refused ("a clickable, not a text field") and `click css:nord-toggle` clicked the
    // component's outer tag, which did not switch it. A custom element that holds
    // exactly one shown field (for fill) or control (for click) in its open shadow root
    // stands for it.
    if (el && (kind === 'fill' || (kind === 'click' && !lite.at && !lite.hover && !lite.dragTo)) && el.shadowRoot && el.tagName.includes('-')) {
      const want = kind === 'fill' ? 'input:not([type=hidden]):not([type=button]):not([type=submit]), textarea, select'
        : 'input:not([type=hidden]), button, a[href], select, [role=switch], [role=checkbox], [role=button], [role=radio]';
      const inner = [...el.shadowRoot.querySelectorAll(want)].filter((c) => !c.disabled && shown(c));
      if (inner.length === 1) { via = via || n; el = inner[0]; n = refOf(el); }
    }
    let pt = null;
    if (el && kind === 'click') {
      if (lite.at) {
        // Evals 1 (`click REF|css:SEL --at X,Y`): press one point of an element that is a
        // picture to lite (a canvas, a map, an image). X,Y are pixels in the picture
        // `shot` gives (the window as it is: no scrolling here). The point must lie in
        // the named element and not be covered.
        const [x, y] = lite.at;
        const r0 = el.getBoundingClientRect();
        if (!(x >= Math.floor(r0.left) && x <= Math.ceil(r0.right) && y >= Math.floor(r0.top) && y <= Math.ceil(r0.bottom))) {
          return { ok: false, error: `--at ${x},${y} is not inside [${n}]: its box in the window is ${Math.round(r0.left)},${Math.round(r0.top)} to ${Math.round(r0.right)},${Math.round(r0.bottom)}; nothing was done`, next: 'litectl shot /full/path/page.png, and give a point of that picture' };
        }
        const h = (el.getRootNode().elementFromPoint ? el.getRootNode() : document).elementFromPoint(x, y);
        if (!h || !(h === el || el.contains(h))) return { ok: false, error: `that point of [${n}] is covered by something else; nothing was done`, next: 'litectl snapshot' };
        pt = { x, y };
      } else {
        pt = target(el, n);
        if (pt.ok === false) return pt;
      }
    } else if (el) {
      el.scrollIntoView({ block: 'center', behavior: 'instant' });
    }
    touched.clear(); noteTouched = !!TRK;
    before = state();
    before.target = n ? `[${n}] ` : null;
    before.kind = lite.dragTo ? 'drag' : lite.hover ? 'hover' : lite.right ? 'right' : kind;
    // Speed round: one walk over the page's text, used for both (it was walked twice).
    const bl = visLines();
    actText = norm(bl.join(' '));
    replyText = null;
    const beforeLines = bl.join('\n');
    memoDrop();
    let r = { ok: true };
    // Round 5: tell track.js that what runs now is caused by the action, and note
    // whether the action is about to load a new page (a followed link or a sent form).
    let nav = false;
    const onSubmit = (e) => { if (!e.defaultPrevented) nav = true; };
    if (TRK) {
      pendT = 0; pendN = 0; longT = 0; pendF = 0;
      dispatchEvent(new Event(TRK + 'arm'));
      addEventListener('submit', onSubmit);
    }
    // prod6 (LITE_NOSCRIPT_GUARD): a control that works by an inline handler (onclick=)
    // does nothing when the page's scripts do not run (mode noscripts, or a page that
    // forbids inline handlers). Ask the page first: a hidden probe element with an inline
    // handler that marks itself. If the mark does not appear, nothing is clicked and the
    // reply says why (it used to say "clicked" with exit 0: tester 4's false successes).
    if (kind === 'click' && OPTS.ns_guard !== false && el.closest && el.closest('[onclick],[onmousedown],[onmouseup],[onpointerdown]')) {
      const probe = document.createElement('i');
      probe.setAttribute('onclick', "this.setAttribute('data-lite-probe','1')");
      // Never put in the page: a detached element's click reaches no listener of the
      // page and no MutationObserver (put in the page, it toggled menus that listen on
      // document and slowed or broke earlier tests: fix5, fix6).
      probe.dispatchEvent(new MouseEvent('click'));
      const runs = probe.getAttribute('data-lite-probe') === '1';
      if (!runs) {
        if (TRK) removeEventListener('submit', onSubmit);
        before = null;
        return { ok: false, error: `[${n}] works by a page script, and this page's scripts are not running (mode noscripts, or the page blocks them); nothing was clicked`,
          next: 'litectl mode full (then try again)' };
      }
    }
    if (kind === 'click' && lite.right) {
      let t = el;
      const deep = (el.getRootNode().elementFromPoint ? el.getRootNode() : document).elementFromPoint(pt.x, pt.y);
      if (deep && el.contains(deep)) t = deep;
      const o = { bubbles: true, cancelable: true, composed: true, clientX: pt.x, clientY: pt.y, button: 2, buttons: 2, view: window };
      t.dispatchEvent(new PointerEvent('pointerdown', { ...o, pointerId: 1, pointerType: 'mouse', isPrimary: true }));
      t.dispatchEvent(new MouseEvent('mousedown', o));
      const open = t.dispatchEvent(new MouseEvent('contextmenu', o));
      t.dispatchEvent(new PointerEvent('pointerup', { ...o, buttons: 0, pointerId: 1, pointerType: 'mouse', isPrimary: true }));
      t.dispatchEvent(new MouseEvent('mouseup', { ...o, buttons: 0 }));
      r.did = `right-clicked ${safeRole(el)} "${pq(unhide(nameOf(el) || el.innerText || ''), 40)}" [${n}]` + (open ? " (the page did not stop the browser's own menu, which lite does not show; what the page itself did, if anything, is below)" : '');
    } else if (kind === 'click' && lite.dragTo) {
      const d = dragDest(String(lite.dragTo));
      if (!d.el) { before = null; if (TRK) removeEventListener('submit', onSubmit); return { ok: false, error: `drag: ${d.why}; nothing was moved`, next: 'litectl drag css:#source css:#target (litectl query finds ids)' }; }
      r.did = `dragged ${safeRole(el)} "${pq(unhide(nameOf(el) || el.innerText || ''), 40)}" [${n}] onto ${d.what}`;
      // Web test 4: a move with no words in it showed as "no visible change". Where the
      // element sits before and after is compared (its holder, its place in it, its box).
      const place = () => { const q = el.getBoundingClientRect(); return [el.parentElement, el.parentElement ? [...el.parentElement.children].indexOf(el) : -1, Math.round(q.left + window.scrollX), Math.round(q.top + window.scrollY)]; };
      const p0 = place();
      dragOver(el, pt.x, pt.y, d.el);
      const p1 = place();
      r.moved = !el.isConnected ? 'the dragged element is no longer on the page (taken, or drawn again)'
        : p1[0] !== p0[0] ? (d.el.contains(el) ? 'yes: the dragged element is now inside the target' : 'yes: the dragged element is now in another part of the page')
        : (p1[1] !== p0[1] || Math.abs(p1[2] - p0[2]) > 2 || Math.abs(p1[3] - p0[3]) > 2) ? 'yes: the dragged element changed place' : '';
      lastResized = /^yes/.test(r.moved);
      if (!r.moved) delete r.moved;
    } else if (kind === 'click' && lite.hover) {
      // Web test 6: a box that grows under the pointer (more of its text shows, no new
      // text in the page) read as "no visible change".
      actEl = el; actT = performance.now(); actWasOpen = true; actHover = true;
      const hb = el.getBoundingClientRect();
      // Web test 7: text that was there but not shown (opacity 0, moved out of sight) and
      // shows under the pointer is in the page's text before and after, so no text_new
      // named it. Not-shown elements with words near the target are looked at again after.
      const dark = [];
      try {
        let top = el;
        for (let k = 0; k < 3 && top.parentElement && top.parentElement !== document.body; k++) top = top.parentElement;
        const near = top.querySelectorAll('*');
        for (let i = 0; i < near.length && i < 400; i++) {
          const e = near[i];
          if (e.children.length || !norm(e.textContent) || shown(e)) continue;
          dark.push(e);
        }
      } catch (x) { /* none */ }
      // Web test 31: a tooltip drawn by style alone (content on ::before or ::after, shown
      // on hover) is not text of the page, so the reply saw no change. What those hold
      // and show is read before and after the pointer arrives.
      const pseudoShown = () => {
        const out = [];
        for (let e = el, k = 0; e && e.nodeType === 1 && k < 4; e = e.parentElement, k++) {
          for (const ps of ['::before', '::after']) {
            try {
              const c = getComputedStyle(e, ps);
              const m = /^"((?:[^"\\]|\\.)*)"(?:\s*\/\s*(?:"(?:[^"\\]|\\.)*"|attr\([^)]*\)))?$/.exec(c.content || '');
              if (m && m[1].trim().length > 1 && c.display !== 'none' && c.visibility !== 'hidden' && +c.opacity > 0.05) out.push(m[1].replace(/\\(.)/g, '$1'));
            } catch (x) { /* not styled */ }
          }
        }
        return out;
      };
      const psBefore = pseudoShown();
      hoverAt(el, pt.x, pt.y);
      lite._psNew = pseudoShown().filter((t) => !psBefore.includes(t));
      clipAt = 0;
      const lit = dark.filter((e) => shown(e)).map((e) => clean(e.textContent, 120)).filter(Boolean);
      if (lit.length) { r.shown_now = lit.slice(0, 10); lastResized = true; }
      const ha = el.getBoundingClientRect();
      if (Math.abs(ha.width - hb.width) > 2 || Math.abs(ha.height - hb.height) > 2)
        r.resized = `the element went from ${Math.round(hb.width)}x${Math.round(hb.height)} to ${Math.round(ha.width)}x${Math.round(ha.height)} under the pointer (more or less of it shows now: read or snapshot)`;
      lastResized = lastResized || !!r.resized;
      r.did = `pointer moved over ${safeRole(el)} "${pq(unhide(nameOf(el) || el.innerText || ''), 40)}" [${n}] (it stays there until the next hover or a click elsewhere)`;
      // Web test 19: a title= is the browser's own tooltip, which a tab that is not drawn never shows.
      if (lite._psNew && lite._psNew.length) r.did += `; a tip drawn by the page's style now shows: "${pq(lite._psNew.join(' | '), 120)}"`;
      lite._psTip = !!(lite._psNew && lite._psNew.length);
      lite._psNew = null;
      { const tt = el.closest && el.closest('[title]'); const tv = tt && tt.getAttribute('title'); if (tv && tv.trim()) r.did += `; its title, which a browser shows as a tooltip: "${pq(tv, 80)}"`; }
    } else if (kind === 'click') {
      if (hovered.length && !hovered.includes(el) && !(el.closest && el.closest('[data-lite-hover]'))) unhover();
      actErrs = [];
      // Web test 9: the name as it was when clicked (a button that renames itself on the
      // click was reported under its new name).
      const nm0 = unhide(nameOf(el) || el.innerText || el.textContent || '');
      // Web test 21: a click on a switch or tick box (or on the one thing that holds one)
      // says which way it now stands; the reply gave only "clicked".
      const tk = tickOf(el), tk0 = tk ? tickOn(tk) : null;
      // Site test 46 (react-aria.adobe.com): a click on a link that the page's own
      // router follows replied before the address changed, with no `url:` line. A link
      // to another page of this site is waited for until the address changes (0.9 s).
      try {
        const la = el.closest && el.closest('a[href]');
        navWant = la && !la.target && la.origin === location.origin && la.href.split('#')[0] !== location.href.split('#')[0] ? { from: location.href, title: document.title, t: performance.now() } : null;
        // Site test 107 (vant-ui.github.io): a link to another route after the # ("#/en-US/badge").
        // On a first visit the route's script took over a second to come: the reply was
        // "no visible change yet" and the page changed just after it. The address is
        // waited for up to 2.5 s; once it has changed the page's own changes are followed.
        if (!navWant && la && !la.target && la.origin === location.origin && /^#\//.test(la.hash || '') && la.hash !== location.hash) navWant = { from: location.href, title: document.title, t: performance.now(), hash: true };
      } catch (_) { navWant = null; }
      actEl = el; actT = performance.now(); actWasOpen = el.getAttribute && el.getAttribute('aria-expanded') === 'true'; actHover = false; actDlg = dlgOf(el);
      // Site test 109 (rewind-ui.dev): the same for a dialog that is not a <dialog>
      // (role=dialog, aria-modal): what it said of itself when the click came is kept.
      actRole = null;
      try {
        const rd = !actDlg && el.closest && el.closest('[role=dialog],[role=alertdialog],[aria-modal=true]');
        if (rd) actRole = { el: rd, hid: rd.getAttribute('aria-hidden'), st: rd.getAttribute('data-state'), cls: rd.className, sty: rd.getAttribute('style') };
      } catch (_) {}
      let clicked = clickAt(el, pt.x, pt.y);
      const wasDbl = lite.dbl;
      if (lite.dbl) {
        clicked = clickAt(el, pt.x, pt.y);
        const t2 = el.isConnected ? el : document.elementFromPoint(pt.x, pt.y);
        if (t2) t2.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, composed: true, clientX: pt.x, clientY: pt.y, button: 0, detail: 2, view: window }));
      }
      // prod6: the page's own handler for this click failed (for example its script never
      // ran, so the function it calls does not exist). lite turns this into an error when
      // nothing on the page changed (drive.rs, LITE_NOSCRIPT_GUARD).
      if (actErrs.length) r.handler_error = actErrs[0];
      actErrs = null;
      r.did = via ? `clicked [${n}] (the control inside [${via}])` : `clicked [${n}]`;
      // prod3: say what was clicked (role and name, at most 40 characters of the page's
      // name) and whether the name was an exact match.
      if (P3) r.did = `${lite.hold > 0 ? `pressed and holding for ${Math.min(lite.hold, 10)} s (it lets go then: litectl wait TEXT, or read after that)` : wasDbl ? 'double-clicked' : 'clicked'} ${safeRole(el)} "${pq(nm0, 40)}" [${n}]` + (via ? ` (the control inside [${via}])` : '') + (asked ? ' ' + asked : '');
      if (tk && tk.isConnected && tk0 !== null) { const t1 = tickOn(tk); r.did += t1 === tk0 ? '' : `; it is now ${t1 ? 'on' : 'off'}`; }
      const a = el.closest && el.closest('a[href]');
      if (TRK && clicked && a && !/^(javascript:|#)/i.test(a.getAttribute('href') || '')) nav = true;
    } else if (kind === 'fill') {
      const t = el.tagName;
      if (t === 'SELECT' && el.multiple) {
        // Evals 3: a list that takes several choices: `fill Schedule "Saturday, Sunday"`
        // selects exactly those (an option's whole text first, else the parts between commas).
        const opts = [...el.options];
        // Web test 16: the same option listed twice (two "Green") is one choice: the first.
        const find1 = (w) => { w = w.trim().toLowerCase(); const m = opts.filter((o) => o.value.toLowerCase() === w || o.text.trim().toLowerCase() === w); return m.length > 1 && m.every((o) => o.text.trim() === m[0].text.trim()) ? [m[0]] : m; };
        let picks = find1(String(arg));
        if (picks.length !== 1) {
          picks = [];
          for (const w of String(arg).split(',')) {
            if (!w.trim()) continue;
            const m = find1(w);
            if (m.length !== 1) { before = null; return { ok: false, error: `[${n}] has no one option "${clean(w.trim(), 40)}"; nothing was chosen`, options: opts.slice(0, 20).map((o) => clean(o.text, 30)) }; }
            picks.push(m[0]);
          }
        }
        el.focus({ preventScroll: true });
        for (const o of opts) o.selected = picks.includes(o);
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new Event('change', { bubbles: true }));
        r.did = `chose ${picks.length} of ${opts.length} options in [${n}] (a list that takes several: these are now the only ones chosen; several at once: "A, B")`;
      } else if (t === 'INPUT' && el.type === 'range') {
        // Evals 3: a slider takes a number: set, then tell the page as a drag would.
        const v = parseFloat(String(arg));
        if (!isFinite(v)) { before = null; return { ok: false, error: `[${n}] is a slider: it takes a number`, next: `litectl fill ${n} ${el.min || 0}` }; }
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(el, String(v));
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new Event('change', { bubbles: true }));
        r.did = `set slider [${n}] to ${el.value}` + (parseFloat(el.value) !== v ? ` (asked ${v}; it allows ${el.min || 0} to ${el.max || 100} in steps of ${el.step || 1})` : '');
      } else if (t === 'SELECT') {
        const want = String(arg).toLowerCase();
        const opts = [...el.options];
        let o = opts.find((o) => o.value.toLowerCase() === want || o.text.trim().toLowerCase() === want);
        if (!o) {
          let part = opts.filter((o) => o.text.toLowerCase().includes(want));
          // Evals 2: "Price: low to high" for the option "Price, low to high": the same
          // letters and digits, other punctuation.
          if (!part.length) { const bare = (t) => String(t).toLowerCase().replace(/[^\p{L}\p{N}]+/gu, ' ').trim(); const w2 = bare(want); if (w2) part = opts.filter((o) => bare(o.text) === w2); }
          // prod6 (tester 4: "fill Country United" chose United Kingdom of two): a part
          // of an option's text that fits more than one option is refused, with the list.
          if (part.length > 1 && (window.__liteOpts || {}).prod6 !== false) {
            before = null;
            return { ok: false, error: `the text asked for fits ${part.length} options of [${n}] (listed below); nothing was chosen`,
              next: `litectl fill ${n} "THE WHOLE OPTION TEXT"`, candidates: part.slice(0, 8).map((x) => clean(x.text, 60)) };
          }
          o = part[0];
        }
        // r9u fix7 loop 2: a date written another way ("15 May", "15/05/2027", "May 15")
        // picks the one option whose text or value is that day (same year when both say one).
        if (!o && (window.__liteOpts || {}).fix7 !== false) {
          const w = dateOf(want);
          if (w) {
            const same = opts.filter((x) => [dateOf(x.text.toLowerCase()), dateOf(x.value.toLowerCase())].some((d) => d && d.m === w.m && d.d === w.d && (!d.y || !w.y || d.y === w.y)));
            if (same.length === 1) o = same[0];
          }
        }
        if (!o) { before = null; return { ok: false, error: `[${n}] has no option "${clean(arg, 40)}"`, options: opts.slice(0, 20).map((o) => clean(o.text, 30)) }; }
        el.focus({ preventScroll: true });
        el.value = o.value;
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new Event('change', { bubbles: true }));
        r.did = `chose option ${opts.indexOf(o) + 1} "${pq(o.text, 40)}" in [${n}]`;
        r.chosen = clean(o.text, 40);
      } else if (t === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio')) {
        const want = /^(true|on|yes|1|checked|check)$/i.test(String(arg));
        if (el.checked !== want) {
          let p = target(el, n), on = el;
          // Web test 21: a hidden radio whose place is taken by other labels (a star
          // rating): press its own label, as a person does.
          if (p.ok === false && el.labels) {
            const lb = [...el.labels].find(shown);
            if (lb) { const q = target(lb, refOf(lb)); if (q.ok !== false) { p = q; on = lb; } }
          }
          if (p.ok === false) { before = null; return p; }
          clickAt(on, p.x, p.y);
        }
        r.did = `[${n}] ${el.checked ? 'checked' : 'unchecked'}`;
      } else if (isText(el)) {
        // Evals 1: a date field takes only 2027-03-14; a date in words ("14 March 2027",
        // "March 14, 2027") was typed as it stood and the field stayed empty.
        if (el.type === 'date' && !/^\d{4}-\d{2}-\d{2}$/.test(String(arg).trim())) {
          const d = dateOf(arg);
          if (d && d.y && d.m && d.d) arg = `${d.y}-${String(d.m).padStart(2, '0')}-${String(d.d).padStart(2, '0')}`;
        }
        // Web test 12: a field the page marks read-only took no text and the reply said
        // "filled".
        if (el.readOnly || el.getAttribute('aria-readonly') === 'true') {
          before = null;
          return { ok: false, error: `[${n}] is read-only (it holds "${clean(el.value || '', 60)}"); nothing was typed` };
        }
        typeInto(el, String(arg));
        // lite's own fill keeps the tab awake like a user's typing. prod3 (fault D2): it is
        // marked as the agent's edit, not the owner's: `look` may then load the next page
        // in this tab, and the budget may put it to sleep once hidden.
        post(P3 ? { t: 'edited', agent: true } : { t: 'edited' });
        r.did = el.type === 'password' ? `filled [${n}] (password, not shown)` : `filled [${n}]`;
        // Site test 54 (bits-ui.com): a digits-only field threw the text away and the reply
        // said "filled". What the field holds is compared with what was typed; when the
        // page (or the field's type) refused or changed it, the reply says what it holds.
        if (el.type !== 'password' && !el.isContentEditable && typeof el.value === 'string' && el.value !== String(arg)) {
          r.did = el.value === ''
            ? `typed into [${n}], but the field is EMPTY now: the page or the field's type refused "${clean(String(arg), 40)}" (a field for digits, a date or a set pattern takes only that)`
            : `typed into [${n}], but the field does not hold the text given now (the page changed or cut it): field_now says what it holds`;
          if (el.value !== '') r.field_now = clean(el.value, 60);
        }
      } else if (t === 'INPUT' && el.type === 'color') {
        // Web test 6: a colour field takes #rrggbb (or #rgb); it has no text to type into.
        let c = String(arg).trim().toLowerCase();
        if (/^#?[0-9a-f]{3}$/.test(c)) c = '#' + c.replace('#', '').split('').map((x) => x + x).join('');
        if (/^[0-9a-f]{6}$/.test(c)) c = '#' + c;
        if (!/^#[0-9a-f]{6}$/.test(c)) { before = null; return { ok: false, error: `[${n}] is a colour field: it takes a colour as #rrggbb; nothing was done`, next: `litectl fill ${n} "#00ff00"` }; }
        el.focus({ preventScroll: true });
        const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
        set.call(el, c);
        el.dispatchEvent(new Event('input', { bubbles: true }));
        el.dispatchEvent(new Event('change', { bubbles: true }));
        r.did = `set colour field [${n}] to ${el.value}`;
      } else if (/^(on|off)$/i.test(String(arg).trim()) && (el.hasAttribute('aria-checked') || el.hasAttribute('aria-pressed'))) {
        // Evals: a switch the page builds itself (role=switch, aria-checked) takes on/off
        // as a checkbox does: pressed only if it is not already so.
        const isOn = (el.getAttribute('aria-checked') || el.getAttribute('aria-pressed')) === 'true';
        const wantOn = /^on$/i.test(String(arg).trim());
        if (isOn !== wantOn) { const q = el.getBoundingClientRect(); clickAt(el, q.left + q.width / 2, q.top + q.height / 2); }
        r.did = isOn === wantOn ? `${safeRole(el)} [${n}] was already ${wantOn ? 'on' : 'off'}; nothing was pressed` : `pressed ${safeRole(el)} [${n}] to turn it ${wantOn ? 'on' : 'off'}`;
      } else if (el.getAttribute('role') === 'slider' && isFinite(parseFloat(arg)) && el.hasAttribute('aria-valuenow')) {
        // Web test 23: a slider the page builds itself (role=slider) takes a number: arrow
        // keys are pressed on it until it stands there (or stops moving).
        const want = parseFloat(arg), now = () => parseFloat(el.getAttribute('aria-valuenow'));
        try { el.focus({ preventScroll: true }); } catch (e) { /* not focusable */ }
        let v = now();
        for (let k = 0; k < 400 && isFinite(v) && v !== want; k++) {
          const key = v < want ? 'ArrowRight' : 'ArrowLeft', code = key === 'ArrowRight' ? 39 : 37;
          const o = { key, code: key, keyCode: code, which: code, bubbles: true, cancelable: true, composed: true, view: window };
          el.dispatchEvent(new KeyboardEvent('keydown', o)); el.dispatchEvent(new KeyboardEvent('keyup', o));
          const v2 = now();
          if (v2 === v || !isFinite(v2)) break;
          if ((v < want) !== (v2 < want) && v2 !== want) { v = v2; break; }
          v = v2;
        }
        if (now() === want) r.did = `set slider [${n}] to ${want}`;
        else {
          // The page moves it a moment after a key (not while lite can see): press the
          // track where the value lies, as a person would.
          const lo = parseFloat(el.getAttribute('aria-valuemin')), hi = parseFloat(el.getAttribute('aria-valuemax'));
          const hb = el.getBoundingClientRect();
          let tr = el.parentElement;
          const vert = el.getAttribute('aria-orientation') === 'vertical';
          while (tr && tr !== document.body) { const q = tr.getBoundingClientRect(); if ((vert ? q.height : q.width) >= 3 * Math.max(vert ? hb.height : hb.width, 8)) break; tr = tr.parentElement; }
          if (!tr || tr === document.body || !isFinite(lo) || !isFinite(hi) || hi <= lo) {
            before = null;
            return { ok: false, error: `slider [${n}] stands at ${now()} and did not move by arrow keys`, next: `litectl press ArrowRight ${n} (then read its value), or litectl click ${n} --at X,Y on its track` };
          }
          const q = tr.getBoundingClientRect(), f = Math.min(1, Math.max(0, (want - lo) / (hi - lo)));
          const x = vert ? q.left + q.width / 2 : q.left + f * q.width, y = vert ? q.bottom - f * q.height : hb.top + hb.height / 2;
          clickAt(document.elementFromPoint(x, y) || tr, x, y);
          r.did = `pressed the track of slider [${n}] where ${want} lies (it stood at ${now()}; the press may land one step off: read its value with litectl query, and correct with press ArrowLeft or ArrowRight)`;
        }
      } else {
        before = null;
        return { ok: false, error: `[${n}] is ${/^[aeio]/.test(safeRole(el)) ? 'an' : 'a'} ${safeRole(el)}, not a text field, select or checkbox`, next: `litectl click ${n}` };
      }
    } else if (kind === 'press') {
      if (el) el.focus({ preventScroll: true });
      // Site test 77 (oruga-ui.com): with the focus inside a shadow tree, the document's
      // active element is the tree's host, and a key with no target went to the host:
      // the slider thumb or dialog inside never got it ("key events only"). The key
      // goes to the focused element itself, however deep.
      let tgt = el || document.activeElement || document.body;
      if (!el) for (let k = 0; k < 20 && tgt.shadowRoot && tgt.shadowRoot.activeElement; k++) tgt = tgt.shadowRoot.activeElement;
      r = press(tgt, String(arg));
      if (!r.ok) before = null;
    }
    if (TRK) {
      removeEventListener('submit', onSubmit);
      if (nav) r.nav = true;
    }
    // --wait TEXT / --wait-gone TEXT: start watching at once, counting from before the
    // action (text already shown then does not count).
    if (r.ok && w && w.text) {
      const t = fold(norm(w.text), !!w.exact);
      pendingWait = watch(t, !!w.gone, count(fold(actText, !!w.exact), t), w.ms, beforeLines, !!w.exact);
    }
    return r;
  };

  // What changed since lite.act. Lists are cut to keep replies short.
  lite.changes = (fast) => {
    let emptied = 0;
    if (!before) return {};
    replyText = visText();
    const b = before, a = state();
    before = null;
    const out = {};
    if (a.url !== b.url) out.url = a.url;
    if (a.title !== b.title) out.title = clean(a.title, 80);
    const added = [], removed = [];
    for (const [r, l] of a.lines) if (b.lines.get(r) !== l) { added.push(l); if (P4 && listed.has(r)) { const e = byRef(r); if (e) listed.set(r, listKey(e)); } }
    for (const [r] of b.lines) if (!a.lines.has(r)) removed.push(r);
    const tplus = [...a.text].filter((t) => !b.text.has(t));
    // Web test 6: a line the page shows once more than before (a log's second "click").
    if (a.text.counts && b.text.counts) {
      let k = 0;
      for (const [l, c] of a.text.counts) {
        const was = b.text.counts.get(l) || 0;
        if (was > 0 && c > was && k < 6) { tplus.push(`${l} (now ${c} times, was ${was})`); k++; }
      }
    }
    // Web test 11: lines that only joined or split (a button's words now on its
    // neighbour's line) were given as new and gone. A line made up wholly of lines of the
    // other side, run together, is not a change.
    const madeOf = (line, set) => {
      let rest = line, k = 0;
      const parts = [...set].filter((p) => p.length >= 2 && p.length < line.length && line.includes(p)).sort((x, y) => y.length - x.length).slice(0, 12);
      if (!parts.length) return false;
      for (const p of parts) { while (rest.includes(p) && k++ < 20) rest = rest.replace(p, ' '); }
      return !rest.trim();
    };
    let tminus = [...b.text].filter((t) => !a.text.has(t));
    // Site test 70 (spectrum web components): a tooltip's words came on its button's
    // line ("Hover me | Tooltip overlay ...") and the line was dropped as "made of old
    // lines" (short words found anywhere on the page), leaving only `text_gone: Hover
    // me`. Only lines that went can have joined, and only new lines can be what a gone
    // line split into.
    const wentSet = new Set(tminus), cameSet = new Set(tplus);
    if (tplus.length <= 40) {
      for (let i = tplus.length - 1; i >= 0; i--) if (madeOf(tplus[i], wentSet)) tplus.splice(i, 1);
    }
    // ...and a "new" line that is a piece of a line that went (the line was split).
    if (tplus.length <= 40 && tminus.length <= 40) {
      for (let i = tplus.length - 1; i >= 0; i--) if (tplus[i].length >= 2 && tminus.some((g) => g.length > tplus[i].length && g.includes(tplus[i]))) tplus.splice(i, 1);
    }
    if (tminus.length <= 40) tminus = tminus.filter((l) => !madeOf(l, cameSet));
    // ...and a line that went only because more words came onto it is not gone.
    if (tminus.length <= 40 && tplus.length <= 40) tminus = tminus.filter((g) => !(g.length >= 4 && tplus.some((n) => n.length > g.length && n.includes(g))));
    const cut = (arr, n) => (arr.length > n ? [...arr.slice(0, n), `... ${arr.length - n} more`] : arr);
    // Evals 1 (LITE_REDRAW_NOTE): a page that redraws its board after every move gives
    // every control a new ref, and each reply listed them all again under new: and gone:
    // (runners called it the largest waste). A control that is there before and after
    // with the same role and name is now counted in one `redrawn:` line; new: and gone:
    // keep only what really came or went.
    let redrawn = 0;
    if (added.length && removed.length) {
      const body = (l) => String(l).replace(/^\[\d+\]\s*/, '');
      const had = new Map();
      for (const r of removed) { const k = body(b.lines.get(r)); had.set(k, (had.get(k) || []).concat(r)); }
      const keepNew = [], goneNow = new Set(removed);
      for (const l of added) {
        const m = /^\[(\d+)\]/.exec(l), same = had.get(body(l));
        // only a control under a new ref (not one whose line changed in place)
        if (m && !b.lines.has(+m[1]) && same && same.length) { goneNow.delete(same.shift()); redrawn++; } else keepNew.push(l);
      }
      if (redrawn) { added.length = 0; added.push(...keepNew); removed.length = 0; removed.push(...goneNow); }
    }
    // Site test 61: a side menu that was still scrolling to its place put its links under
    // `new:` after a click on something else (seven tests reported it; once it pushed a
    // menu's last items out of the list). A control that is newly in view, and that the
    // page neither added nor changed (nor anything around it), is counted, not listed,
    // when the action did list something the page did change.
    if (added.length > 1 && moved.size < 400) {
      const tref = b.target ? parseInt(String(b.target).replace(/\D/g, ''), 10) : 0;
      const keep = [], view = [];
      const tel = tref ? byRef(tref) : null;
      for (const l of added) {
        const m = /^\[(\d+)\]/.exec(l), r = m ? +m[1] : 0, e = r ? byRef(r) : null;
        let hit = !e || r === tref || b.lines.has(r);
        // QA: a control shown by a style rule (a list after an opened button) is not
        // "scrolled into view": only one inside a scrolling box that does not hold the
        // control acted on is counted so.
        if (!hit) {
          let box = null;
          const upF = (y) => y.assignedSlot || y.parentElement || (y.parentNode && y.parentNode.host) || null;
          for (let x = upF(e), k = 0; x && x !== document.body && x !== document.documentElement && k < 60; x = upF(x), k++) {
            if (x.scrollHeight > x.clientHeight + 4 && /auto|scroll/.test(getComputedStyle(x).overflowY)) { box = x; break; }
          }
          if (!box || (tel && box.contains(tel))) hit = true;
        }
        for (let x = e, k = 0; !hit && x && x.nodeType === 1 && x !== document.body && k < 60; x = x.parentElement, k++) if (moved.has(x)) hit = true;
        (hit ? keep : view).push(l);
      }
      if (view.length && (keep.length || view.length >= 3)) {
        added.length = 0; added.push(...keep);
        out.in_view = `${view.length} more control${view.length === 1 ? ' is' : 's are'} in view now that the page did not change (scrolled into view): litectl snapshot`;
      }
    }
    if (added.length) out.new = cut(added, 15);
    if (removed.length) out.gone = removed.length > 20 ? `${removed.length} refs` : removed;
    if (redrawn) out.redrawn = `${redrawn} controls were drawn again with new refs (same names): act by name, or snapshot`;
    // Site test 44 (patternfly.org): a click made while the page was still putting itself
    // together was reported as done, and the page then drew every control again and the
    // click was lost. When the control acted on was itself replaced among many, say so.
    if (redrawn >= 20 && b.target && !navWant) {
      const tn = parseInt(String(b.target).replace(/\D/g, ''), 10);
      const te = tn ? byRef(tn) : null;
      if (!te || !te.isConnected) out.redrawn = `the page drew itself again right after this action (${redrawn} controls, the one acted on among them): it was still starting, and the action may have been lost. Check the result; if it is not there, do the action again by name`;
    }
    // Site test 63 (primeng): the same loss, caught earlier: at the reply the page had
    // taken everything away (137 controls and all its text) and had put nothing back yet,
    // and the click was reported as done. The control acted on is gone with 20 or more
    // others, and nothing at all is new.
    if (!out.redrawn && b.target && removed.length >= 20 && !added.length && !out.url) {
      const tn = parseInt(String(b.target).replace(/\D/g, ''), 10);
      const te = tn ? byRef(tn) : null;
      if ((!te || !te.isConnected) && !navWant) emptied = removed.length;
    }
    // Web test 5: a section opened by this action whose words were already in the page's
    // text (squeezed shut, not removed) shows no new text. For a control that went from
    // collapsed to expanded with no new text, the start of what it opened is given.
    if (!tplus.length) {
      for (const [ref, l] of a.lines) {
        const was = b.lines.get(ref);
        if (!was || !/ expanded\b/.test(l) || !/ collapsed\b/.test(was)) continue;
        const e = byRef(ref);
        if (!e) continue;
        const id = e.getAttribute('aria-controls');
        let panel = id ? document.getElementById(id) : null;
        if (!panel) { const h = e.closest('h1,h2,h3,h4,h5,h6,[role=heading],summary,dt') || e; panel = h.nextElementSibling; }
        const t = panel && (panel.innerText || '').split('\n').map((x) => clean(x, 160)).filter(Boolean).slice(0, 4);
        if (t && t.length) { out.opened_text = t; break; }
      }
    }
    // Site tests 50 to 52: a dialog or popover that opened listed its buttons but not its
    // title and sentence, when those words stood elsewhere on the page too (in a code
    // sample), so they were not "new". The words of a dialog that holds a newly listed
    // control are given whole.
    if (!out.opened_text) {
      try {
        for (const [ref] of a.lines) {
          if (b.lines.has(ref)) continue;
          const e = byRef(ref);
          const dlg = e && e.closest && e.closest('[role=dialog],[role=alertdialog],dialog[open],[aria-modal=true]');
          if (!dlg || !shown(dlg)) continue;
          const t = (dlg.innerText || '').split('\n').map((x) => clean(x, 160)).filter(Boolean);
          if (t.length && t.length <= 40 && t.some((x) => !tplus.includes(x))) out.opened_text = t.slice(0, 8);
          break;
        }
      } catch (_) { /* no dialog text */ }
    }
    // Site test 108: a new line that the page now shows more than once (the same name
    // under "Billed to" and under "Spent by") was listed once, so the second place
    // looked empty. The count is said.
    if (a.text.counts && b.text.counts && tplus.length <= 40) {
      for (let i = 0; i < tplus.length; i++) {
        const c = a.text.counts.get(tplus[i]) || 0;
        if (c > 1 && !(b.text.counts.get(tplus[i]) > 0) && c <= 20) tplus[i] = `${tplus[i]} (${c} times)`;
      }
    }
    if (tplus.length) out.text_new = cut(tplus, 8);
    if (emptied && !tplus.length) out.redrawn = `the page drew itself again right after this action (${emptied} controls went, the one acted on among them, and nothing had come back yet): it was still starting, and the action may have been lost. Check the result; if it is missing, do the action again`;
    if (tminus.length) out.text_gone = cut(tminus, 5);
    // r9u fix6: the same lines in a new order (a sorted table) are a change too: say so
    // and give the first lines from where the order differs.
    if (!tplus.length && !tminus.length && a.order && b.order && a.order.join('\n') !== b.order.join('\n')) {
      let k = 0;
      while (k < a.order.length && a.order[k] === b.order[k]) k++;
      // Web test 30: only when it is the same lines. A line that went (a paragraph the
      // page hid, the same words still standing elsewhere) or came is said as that.
      const tally = (l) => { const m = new Map(); for (const x of l) m.set(x, (m.get(x) || 0) + 1); return m; };
      const ta = tally(a.order), tb = tally(b.order), went = [], came = [];
      for (const [x, c] of tb) if ((ta.get(x) || 0) < c) went.push(x);
      for (const [x, c] of ta) if ((tb.get(x) || 0) < c) came.push(x);
      if (went.length || came.length) {
        if (came.length) out.text_new = cut(came, 8);
        if (went.length) out.text_gone = cut(went, 5);
      } else {
        out.reordered = 'the same text in a new order (rows sorted or moved)';
        out.order_now = cut(a.order.slice(k, k + 6), 5);
      }
    }
    if (a.frames && b.frames) {
      const fr = a.frames.filter((u, i) => u !== b.frames[i]);
      if (fr.length) {
        out.frame_loaded = 'a frame on this page loads a new address: litectl read (or snapshot) shows its text';
        out.frame_now = cut(fr.map((u) => frameLabel(u)), 3);
      }
    }
    if (a.focus && a.focus !== b.focus && !added.includes(a.focus) && !(b.target && a.focus.startsWith(b.target))) out.focus = a.focus;
    // Round 7 (#161, LITE_SCROLL_NOTE): text is compared for the whole page, so a scroll
    // shows no new text; say how far the page moved instead.
    if (OPTS.scroll_note !== false && a.url === b.url && Math.abs(a.sy - b.sy) >= 1) {
      const pc = a.sh > 0 ? Math.round((100 * a.sy) / a.sh) : 100;
      out.scrolled = `${a.sy > b.sy ? 'down' : 'up'} ${Math.round(Math.abs(a.sy - b.sy))} px, now ${pc === 0 && a.sy > 0 ? 'under 1' : pc}% of the way down`;
    }
    if (a.url === b.url && a.boxes && b.boxes) {
      const was = new Map(b.boxes);
      for (const [e, top] of a.boxes) {
        const t0 = was.get(e);
        if (t0 === undefined || Math.abs(top - t0) < 1) continue;
        const max = e.scrollHeight - e.clientHeight, pc = max > 0 ? Math.round((100 * top) / max) : 100;
        const nm = e.id ? `#${e.id}` : (typeof e.className === 'string' && e.className.trim() ? '.' + e.className.trim().split(/\s+/)[0] : e.tagName.toLowerCase());
        out.scrolled_box = `a box inside the page (${pq(nm, 40)}) moved ${top > t0 ? 'down' : 'up'} ${Math.round(Math.abs(top - t0))} px, now ${pc}% of the way down it`;
        break;
      }
    }
    // With fast replies (LITE_FAST_ACT) the page may not have answered yet: say so
    // rather than claim nothing changed.
    const wasClick = b.kind === 'click';
    if (!out.text_new && !out.url && !out.opened_text && !out.redrawn) {
      const acted = b.target ? byRef(parseInt(String(b.target).replace(/\D/g, ''), 10)) : null;
      // The element acted on counts when its class changed (an item that turns blue when
      // chosen); a field does not (focus styles).
      const seen = [...looks].filter((e) => e.isConnected && (e !== acted || !/^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName)) && shown(e) && !e.hasAttribute('data-lite-hover'));
      if (seen.length) {
        const eg = seen.slice(0, 4).map((e) => {
          const c = typeof e.className === 'string' && e.className.trim() ? '.' + clean(e.className.trim().split(/\s+/).slice(0, 3).join('.'), 40) : '';
          const tx = clean(e.innerText || e.getAttribute('alt') || '', 24);
          return e.tagName.toLowerCase() + (e.id ? '#' + clean(e.id, 30) : '') + c + (tx ? ` "${tx}"` : '');
        });
        out.looks = `${seen.length} shown element${seen.length === 1 ? '' : 's'} changed class, style or picture with no new text (a colour, a mark, an image): ${eg.join('; ')}. See them: litectl query SELECTOR --attrs, or litectl shot FILE.png`;
      }
    }
    // Web test 12: a table sorted by a click holds the same lines in a new order. Only
    // lines there before and after are compared (a header that gained an arrow is new text).
    if (!out.new && !out.gone && !out.url && a.order && b.order && a.order.length < 3000 && b.order.length < 3000) {
      const ao = a.order.filter((l) => b.text.has(l)), bo = b.order.filter((l) => a.text.has(l));
      if (ao.length === bo.length && ao.length > 3) {
        let diff = 0, first = -1;
        for (let k = 0; k < ao.length; k++) if (ao[k] !== bo[k]) { diff++; if (first < 0) first = k; }
        if (diff >= 2) out.order_changed = `${diff} lines of the same text are in a new order (sorted or rearranged); from the first that moved: ${ao.slice(first, first + 4).map((x) => clean(x, 40)).join(' | ')}`;
      }
    }
    if (!Object.keys(out).length && !lastResized) out.nothing = fast ? 'no change yet (the page may still be working: use --wait TEXT, or read)' : longT ? 'no visible change yet (a timer over 1.5 s or a repeating one is still running: use --wait TEXT if you expect one)' :
      pendN > 0 ? 'no visible change yet (a request is still running: use --wait TEXT if you expect one)' : 'no visible change';
    const actedEl = b.target ? byRef(parseInt(String(b.target).replace(/\D/g, ''), 10)) : null;
    const isField = !!(actedEl && (isText(actedEl) || /^(TEXTAREA|SELECT)$/.test(actedEl.tagName) || actedEl.isContentEditable));
    if (out.nothing && wasClick && isField && out.nothing === 'no visible change') out.nothing = 'no visible change (the field was clicked and has the focus: litectl fill or litectl press to type)';
    else if (out.nothing && wasClick && !fast && out.nothing === 'no visible change' && a.focus === b.focus) out.nothing += "; if a person's click would do something here, either the result comes late (litectl wait TEXT, or read in a moment) or the page takes only real (trusted) clicks, which lite cannot make";
    // Site test 46: a tooltip that its page shows 1.5 s after the pointer arrives (2.2 s
    // measured here) was "no visible change", and a runner took the hover for dead.
    // Site test 102: the tip is in `did:` then; "no visible change" after it contradicted it.
    if (out.nothing === 'no visible change' && b.kind === 'hover' && lite._psTip) delete out.nothing;
    lite._psTip = false;
    if (out.nothing === 'no visible change' && b.kind === 'hover') out.nothing = 'no visible change yet. Many pages show a tooltip only 1 to 2 s after the pointer arrives: litectl hover TARGET --wait TEXT --timeout 4 waits for it (the pointer stays there meanwhile)';
    if (out.nothing && document.readyState !== 'complete') out.unloaded = UNLOADED_LATE;
    return out;
  };

  // Site test 45 (w3.org examples): a frame from another site hung for 16 s; the page
  // starts its controls on its load event, so every click did nothing, while `open` said
  // `loaded: yes`. A snapshot or look of a page whose load event has not fired says so.
  const UNLOADED = "the page's load event has not fired yet (a file or frame is still on its way): controls that the page starts on load may not answer yet. litectl net shows what is waiting; litectl wait load waits for it";
  for (const k of ['snap', 'look']) {
    const f = lite[k];
    lite[k] = (...a) => {
      const r = f(...a);
      if (r && typeof r === 'object' && r.ok !== false && document.readyState !== 'complete') r.unloaded = UNLOADED;
      return r;
    };
  }
  // Site test 106 (hyperui.dev): a search of a page whose lazy frames had not loaded
  // said "that is all of it". A reply that reads or searches the page says how many
  // frames are still waiting to load (lite loads them a few at a time).
  for (const k of ['look', 'query', 'find', 'read']) {
    const f = lite[k];
    if (typeof f !== 'function') continue;
    lite[k] = (...a) => {
      const r = f(...a);
      try {
        if (r && typeof r === 'object' && r.ok !== false && window === window.top) {
          const n = document.querySelectorAll('iframe[loading=lazy]').length;
          if (n) {
            const t = `${n} frame(s) on this page have not loaded yet (they load when scrolled to; lite loads them two at a time): what is in them is not in this reply. litectl wait TEXT, or the same command again in a few seconds`;
            r.note = typeof r.note === 'string' && r.note ? r.note + '; ' + t : t;
          }
        }
      } catch (_) {}
      return r;
    };
  }

  // net: resource timing entries the page has recorded (newest last). Status codes
  // only where WebKit fills responseStatus.
  lite.net = (n, failed) => {
    const es = performance.getEntriesByType('resource');
    let rows = es.map((e) => {
      const st = e.responseStatus || 0;
      // Cross-origin sizes read 0 unless the server allows timing, so only a known
      // 4xx/5xx status counts as failed. Loads that never answered show in console.
      const bad = st >= 400;
      return { bad, s: `${st || '-'} ${e.initiatorType} ${Math.round(e.duration)}ms ${Math.round((e.transferSize || e.encodedBodySize || 0) / 1024)}KB ${clean(e.name, 110)}` };
    });
    if (failed) rows = rows.filter((r) => r.bad);
    const total = rows.length;
    rows = rows.slice(-Math.max(1, n || 30));
    return { url: location.href, total, shown: rows.length, rows: rows.map((r) => r.s) };
  };

  // r9t frames: what a sub-frame sends lite, for the top page's read, find, look,
  // outline and snapshot: its text blocks (with refs, hidden ones marked) and its
  // snapshot lines, with {f: j} where its own child frame j sits. At most 200,000
  // characters of text.
  lite.frameDump = (ids) => {
    const I = pageIndex(null);
    const blocks = [], slots = I.slots || [];
    let si = 0, size = 0;
    for (let i = 0; i < I.blocks.length && size < 200000; i++) {
      while (si < slots.length && slots[si].at <= i) { blocks.push({ f: slots[si].j, hid: slots[si].hid }); si++; }
      const b = I.blocks[i];
      blocks.push({ t: b.text, h: b.h, r: bref(b), hid: !bshown(b) });
      size += b.text.length;
    }
    for (; si < slots.length; si++) blocks.push({ f: slots[si].j, hid: slots[si].hid });
    showIds = !!ids; // fix2: snapshot --ids
    let ctl;
    try { ctl = collect(null, true).map((x) => (x.slot !== undefined ? { f: x.slot } : x.line)); } finally { showIds = false; }
    return { doc: lite.doc, at: lastMut, url: location.href, ready: document.readyState, blocks, ctl };
  };

  // r9t (litectl scripts): the page's script text, read from the DOM only (nothing is
  // run): inline scripts' text (2 MB each at most) and external ones' addresses, in page
  // order (lite reads external text from WebKit's own copy), and on* handlers (200).
  lite.scriptsInline = () => {
    const list = [], handlers = [];
    for (const sc of document.querySelectorAll('script')) {
      const ty = (sc.getAttribute('type') || '').toLowerCase();
      if (ty && !/javascript|ecmascript|^module$/.test(ty)) continue; // JSON, templates
      if (list.length >= 300) break;
      // In page order: {src} for external scripts, {text} for inline ones.
      list.push(sc.src ? { src: sc.src } : { text: (sc.textContent || '').slice(0, 2000000) });
    }
    for (const el of document.querySelectorAll('[onclick],[onsubmit],[onchange],[oninput],[onload],[onkeydown],[onkeyup],[onmousedown],[onmouseup],[onfocus],[onblur]')) {
      if (handlers.length >= 200) break;
      for (const a of el.attributes) if (a.name.startsWith('on')) handlers.push(`<${el.tagName.toLowerCase()} ${a.name}="${a.value.slice(0, 2000)}">`);
    }
    return { url: location.href, list, handlers };
  };
  }; // end of boot

  // r9t frames: a sub-frame's link to lite. lite's isolated world in each frame posts
  // to the "litef" handler and lite answers later with the next request for this
  // frame (a held reply, so nothing reaches the page's own world and other sites'
  // frames are reached too). The frame names itself by its path of window indexes from
  // the top. The agent starts on the first request (its refs from k * 100000).
  const frameLink = () => {
    const H = window.webkit && webkit.messageHandlers && webkit.messageHandlers.litef;
    if (!H) return;
    window.__liteLinked = true;
    const fid = Math.random().toString(36).slice(2, 12);
    // r9u fix6 (loop 3): say when this frame's document is being left (a new page is
    // coming), so lite waits for the new page only then, not after every quiet click.
    const leaving = () => { try { H.postMessage(JSON.stringify({ t: 'leaving', fid })); } catch (_) {} };
    addEventListener('beforeunload', leaving);
    addEventListener('pagehide', leaving);
    const path = () => {
      const p = [];
      try {
        for (let w = window; w !== w.top;) {
          const par = w.parent;
          let j = -1;
          for (let i = 0; i < par.length; i++) if (par[i] === w) { j = i; break; }
          if (j < 0) return null;
          p.unshift(j);
          w = par;
        }
      } catch (_) { return null; }
      return p;
    };
    let k = 0, L = null;
    const send = (m) => H.postMessage(JSON.stringify(m));
    const run = async (q) => {
      if (!L) { boot(q.k * 100000); L = window.__lite; }
      switch (q.op) {
        case 'dump': return L.frameDump(q.ids);
        case 'query': return L.query(q.sel, q.attrs);
        case 'act': {
          // Web test 17: the click's options reach a frame too (hover and drag in a frame
          // were plain clicks: a hovered link was followed).
          const o = q.opts || {};
          L.at = o.at || null; L.hover = !!o.hover; L.dragTo = o.dragTo || null; L.right = !!o.right; L.dbl = !!o.dbl; L.hold = o.hold || 0;
          const r = L.act(q.kind, q.n, q.arg, null, q.w || null);
          if (!r || r.ok !== true) return r;
          if (q.w) r.waited = await L.waited();
          else {
            await L.calm(q.quiet || 150, 3000);
            // Site test 110 (vaadin.com): a click in an example's frame that opens a
            // dialog was "no visible change" one time in three: the reply came 150 ms
            // before the dialog showed. The frame replied as soon as it was quiet; the
            // top page also waits for work that is plainly due. The same here: while a
            // pop-up is due, a fade runs, or frames, requests or short timers the
            // action started are still to come (1 s more at most).
            const tF = performance.now();
            for (let k = 0; k < 8; k++) {
              let i = null;
              try { i = L.idle(); } catch (_) { break; }
              const el = performance.now() - tF;
              const more = i && (i.start === true || i.fade === true || i.pf > 0 || i.pn > 0 || (i.pt > 0 && el < 500));
              if (!more || el > 1000) break;
              await L.calm(100, 250);
            }
          }
          return Object.assign(r, L.changes(false));
        }
        case 'names': return L.names(q.arg);
        case 'wait': return await L.wait(q.text, q.gone, q.mode, q.ms, q.exact);
        case 'unwait': return L.cancelWaits();
        case 'mark': return L.mark();
        case 'read': return L.read(q.n, false, q.from, null, null);
        case 'section': return L.section(q.n, q.from, null, null, null);
      }
      return { ok: false, error: 'unknown frame request' };
    };
    const pause = (ms) => new Promise((r) => setTimeout(r, ms));
    (async () => {
      let errs = 0;
      for (;;) {
        const p = path();
        if (!p) return; // cannot be placed under the top page: stay out
        let q;
        try {
          q = await send({ t: 'poll', fid, k, path: p.join('.'), url: String(location.href).slice(0, 300) });
          errs = 0;
        } catch (_) {
          if (++errs > 20) return;
          await pause(500);
          continue;
        }
        if (typeof q !== 'string' || !q) { await pause(50); continue; }
        try { q = JSON.parse(q); } catch (_) { continue; }
        if (q.op === 'bye') return;
        if (q.k) k = q.k;
        // Handled while the next poll is already waiting, so long waits block nothing.
        Promise.resolve().then(() => run(q)).then(
          (res) => send({ t: 'res', fid, rid: q.rid, res: res === undefined ? null : res }),
          (e) => send({ t: 'res', fid, rid: q.rid, res: { ok: false, error: 'the frame failed: ' + String((e && e.message) || e).slice(0, 120) } }));
      }
    })();
  };
  if (IS_FRAME) frameLink(); else boot(0);
})();
