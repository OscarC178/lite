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
  // Lazy: document-start observation adds ~750 MB on heavy SPAs (e.g. heavy feeds) and crashes
  // a person's own tab before any agent ever runs. Attach on the first agent call instead.
  let mutOn = false;
  const ensureMut = () => {
    if (mutOn) return;
    mutOn = true;
    // Reset lastMut only if the page is still loading or just finished loading, so an
    // agent's first idle() waits one quiet window without slowing already-settled pages.
    const sl = sinceLoad();
    if (sl < 0 || sl < 150) lastMut = performance.now();
    new MutationObserver((ms) => {
      lastMut = performance.now();
      for (const m of ms) {
        if (looks.size >= 200) break;
        if (m.type !== 'attributes' || !/^(class|style|src|hidden|checked|aria-(checked|selected|pressed|current|invalid))$/.test(m.attributeName || '')) continue;
        const e = m.target;
        if (e.nodeType === 1 && !(e.hasAttribute && e.hasAttribute('data-lite'))) looks.add(e);
      }
      if (!noteTouched) return;
      for (const m of ms) {
        if (touched.size >= 200) break;
        if (m.type === 'attributes' && !/^(aria-label|title|placeholder)$/.test(m.attributeName || '')) continue;
        const e = m.target.nodeType === 1 ? m.target : m.target.parentElement;
        if (e) touched.add(e);
      }
    }).observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  };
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
      if (performance.now() - lastMut < 1000 && document.querySelector('[class*="-enter-from"], [class*="-leave-from"]')) return true;
      if (!document.getAnimations) return false;
      let k = 0;
      for (const a of document.getAnimations()) {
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
  // Milliseconds since the page finished loading (-1: not yet). A read's waits count from
  // here, so the second wait of one command does not start its time again from nothing.
  const sinceLoad = () => {
    try { const n = performance.getEntriesByType('navigation')[0]; const e = n && n.loadEventStart; return e > 0 ? Math.round(performance.now() - e) : -1; } catch (_) { return -1; }
  };
  // Build 8: a page with no script and no frame cannot change once it has loaded, so a read of
  // it waits for no quiet time.
  const noScripts = () => document.readyState === 'complete' && !document.scripts.length && !document.querySelector('iframe,frame,object,embed,meta[http-equiv=refresh i]')
    && !performance.getEntriesByType('resource').some((r) => r.initiatorType === 'script');
  lite.idle = () => { ensureMut(); return ({ doc: lite.doc, href: location.href.split('#')[0], ms: Math.round(performance.now() - lastMut), ready: document.readyState, sl: sinceLoad(), fade: fadeNow(), moving: movingNow(),
    pt: Math.max(pendT, 0), pn: Math.max(pendN, 0), pf: Math.max(pendF, 0), plain: noScripts(),
    blank: /^http/.test(location.protocol) && !!document.body && !document.querySelector('a[href],button,input,img,canvas,video,svg,iframe')
      && !document.body.innerText.trim() }); };
  // Round 5 (LITE_SMART_WAIT): counts of timers/frames (pendT) and requests (pendN)
  // that the last action started, reported by track.js in the page's world.
  let pendT = 0, pendN = 0, longT = 0; // longT: timers too long to wait for
  let pendF = 0; // prod7: of pendT, the animation frames (cannot come in a tab that cannot draw)
  // Speed round: lite.calm(q, ms) answers as soon as nothing the action started is left
  // and the page has been still for q ms, or after ms at the latest.
  // prod7: noFrames (a tab that cannot draw) leaves pending animation frames out.
  lite.calm = (q, ms, noFrames) => new Promise((done) => {
    ensureMut();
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
        try { moving = document.getAnimations().some((a) => a instanceof CSSTransition && (a.playState === 'running' || a.playState === 'pending')); } catch (e) { moving = false; }
      }
      if ((pt <= 0 && pendN <= 0 && still >= q && !moving) || now - t0 >= ms) return done(lite.idle());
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
    // The outermost editable element carries the attribute itself (or is the body of a page
    // in design mode), so WebKit is asked only about those: asking it about every element
    // took 470 of the 490 ms of a snapshot of Wikipedia's front page.
    if ((el.hasAttribute('contenteditable') || (t === 'BODY' && document.designMode === 'on')) && el.isContentEditable && !(el.parentElement && el.parentElement.isContentEditable)) return true;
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
        st.textContent = '*,*::before,*::after{transition-duration:0s!important;transition-delay:0s!important;animation-duration:0s!important;animation-delay:0s!important;scroll-behavior:auto!important}';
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
    for (let e = el.parentElement, k = 0; e && e !== document.body && k < 6; e = e.parentElement, k++) {
      if (clipMemo.has(e)) { ans = clipMemo.get(e); break; }
      path.push(e);
      const r = e.getBoundingClientRect();
      if (r.height < 1 || r.width < 1) {
        const cs = getComputedStyle(e);
        if ((r.height < 1 && cs.overflowY !== 'visible') || (r.width < 1 && cs.overflowX !== 'visible')) { ans = true; break; }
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
      // The box first: asking for the style of an element inside a hidden part makes WebKit
      // work it out from the top each time (half a second on Wikipedia's front page), and
      // one that draws nothing and has no shadow root is hidden whatever its display is.
      const g = document.createRange(); g.selectNodeContents(el);
      const q = g.getBoundingClientRect();
      if (!q.width && !q.height && !el.shadowRoot) return undefined;
      if (getComputedStyle(el).display !== 'contents') return undefined;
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
      if (el.tagName === 'INPUT' && (el.type === 'checkbox' || el.type === 'radio') && el.checkVisibility({ visibilityProperty: true }) && el.parentElement) {
        try {
          const q = el.getBoundingClientRect();
          if (q.width >= 8 && q.height >= 8 && +getComputedStyle(el).opacity === 0 && shown(el.parentElement)) return true;
        } catch (x) { /* fall through */ }
      }
      return !!(el.labels && [...el.labels].some(shown));
    }
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) return !!(el.labels && [...el.labels].some(shown));
    // prod3 (fault D3): placed off the page by positioning (left:-9999px, top:-9999px:
    // wholly left of or above the page's start, where no scrolling can reach), or a
    // 1-by-1 pixel "visually hidden" box: not shown. Text in the page's own colour on
    // the same background is not detected (a documented limit).
    if (P3 && (r.right + window.scrollX <= 0 || r.bottom + window.scrollY <= 0 || (r.width <= 1 && r.height <= 1)))
      return !!(el.labels && [...el.labels].some(shown));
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
        if (names.length >= 6) break;
      }
      if (!names.length) return '';
      const more = els.length > names.length && names.length >= 6 ? ' ...' : '';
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
    const tx = clean(unhide(itext(el)), 200);
    if (!tx || !/[\p{L}\p{N}]/u.test(tx)) return '';
    // Invisible format characters (zero-width space...) do not make the two differ.
    const vis = (x) => deacc(x).replace(/\p{Cf}/gu, '');
    const a = nameWords(vis(nm)), b = nameWords(vis(tx));
    // A one-character face ("X", "+") is an icon, not a second name.
    if (b.join('').length <= 1) return '';
    if (!b.length || a.join(' ') === b.join(' ')) return '';
    const A = new Set(a);
    if (b.every((w) => A.has(w))) return '';
    return clean(tx, 40);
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
    } else if (role === 'checkbox' || role === 'radio' || role === 'switch') {
      if (el.checked || el.getAttribute('aria-checked') === 'true') s += ' checked';
    } else if (t === 'SELECT') {
      s += el.multiple ? ` = "${clean([...el.selectedOptions].map((o) => o.text).join(', '), 60)}" (takes several)` : ` = "${clean(el.selectedOptions[0] ? el.selectedOptions[0].text : '', 40)}"`;
    } else if ((t === 'INPUT' || t === 'TEXTAREA') && role !== 'button' && el.value) {
      s += ` = "${clean(el.value, 60)}"`;
    }
    // Web test 8: a link the page marks as off with a class (Bootstrap's .disabled on the
    // link or on the item that holds only it).
    const pe = el.parentElement;
    const offClass = el.tagName === 'A' && (el.classList.contains('disabled') || (pe && pe.classList.contains('disabled') && pe.children.length === 1));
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

  // snapshot: lines from `from` (a 1-based line number) until about 2,000 characters.
  lite.snap = (from, F, ids) => {
    ensureMut();
    from = Math.max(1, from | 0);
    showIds = !!ids;
    let all;
    try { all = collect(F || null); } finally { showIds = false; }
    const lines = [];
    let size = 0, i = from - 1;
    const isLink = (x) => x && /^\[\d+\] link /.test(x.line);
    let links = 0;
    for (; i < all.length; i++) {
      if (size + all[i].line.length > 2000 && lines.length) break;
      // From the top, a run of 16 links or more gives its first 10 (--from N gives all).
      links = isLink(all[i]) ? links + 1 : 0;
      if (from === 1 && links === 11) {
        let e = i; while (isLink(all[e])) e++;
        if (e - i >= 6) { lines.push(`(${e - i} more links here: snapshot --from ${i + 1}, or click NAME)`); size += 60; i = e - 1; links = 0; continue; }
      }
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
    cutLateTitle(r);
    if (OPTS.video) { const v = videoLine(); if (v) r.video = v; }
    if (i < all.length) r.more = `${all.length - i} more lines: litectl snapshot --from ${i + 1}`;
    // Round 5, idea 2: a cut list says how much of it has been seen.
    if (RJ && (i < all.length || from > 1)) r.progress = `lines ${from}-${i} of ${all.length} (${pct(i, all.length)}%) of this page's controls and headings`;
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
    ensureMut();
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
    // Scorecard: innerText of a drop-down is every option it has; the one chosen is given.
    if (el) {
      let at = 0, k = 0;
      for (const sl of el.querySelectorAll('select')) {
        if (sl.multiple || sl.size > 1 || k++ >= 60) continue;
        const all = sl.innerText.replace(/[ \t]+/g, ' ').replace(/\n\s*\n+/g, '\n').trim();
        const i = all.length > 1 ? text.indexOf(all, at) : -1;
        if (i < 0) continue;
        const now = sl.selectedOptions[0] ? clean(sl.selectedOptions[0].text, 80) : '';
        text = text.slice(0, i) + now + text.slice(i + all.length);
        at = i + now.length;
      }
    }
    // As in look: a long menu is one line, and a name the page cut short is given whole.
    // innerText is searched in page order, so the same words elsewhere are not touched.
    if (el && !n) {
      let at = 0;
      const tidy = (x) => x.replace(/[ \t]+/g, ' ').replace(/\n\s*\n+/g, '\n').trim();
      for (const e of el.querySelectorAll(all ? 'a[title]' : 'ul,ol,a[title]')) {
        if (e.tagName === 'A') {
          const t = tidy(e.innerText || ''), f = uncut(t, e), i = f === t ? -1 : text.indexOf(t, at);
          if (i >= 0) { text = text.slice(0, i) + f + text.slice(i + t.length); at = i + f.length; }
          continue;
        }
        if (!e.closest(MENU) || !shown(e)) continue;
        const t = tidy(e.innerText || ''), names = t.split('\n').map((x) => x.trim()).filter(Boolean);
        if (names.length < MENU_MIN || e.querySelectorAll('a[href]').length < names.length * 0.9) continue;
        const i = text.indexOf(t, at);
        if (i >= 0) { const m = menuLine(names); text = text.slice(0, i) + m + text.slice(i + t.length); at = i + m.length; }
      }
    }
    const mark = `${lite.doc} ${text.length} ${location.href}`; // (as in look; before what only the first part adds)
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
    const r = { doc: lite.doc, url: location.href, text: part, mark };
    if (n) r.part = `[${n}]`;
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
  // A name the page cut short ("The Road to Little ...") whose title attribute holds the
  // whole of it: the whole of it, else the text as it is.
  const uncut = (t, el) => {
    const m = /^(.{4,}?)\s*(\.\.\.|…)$/.exec(t);
    if (!m || !el) return t;
    const e = el.closest('[title]') || (el.children.length === 1 && el.querySelector('[title]')), full = e ? clean(e.getAttribute('title'), 200) : '';
    return full.length > m[1].length && full.toLowerCase().startsWith(m[1].toLowerCase()) ? full : t;
  };
  // Is this block one link of a menu (navigation, a side column, the page's foot)?
  const MENU = 'nav,aside,footer,[role=navigation],[role=contentinfo],[role=complementary]';
  const menuLink = (b) => {
    const e = b.el;
    if (!e || b.h || b.text.length > 80 || !e.closest(MENU) || e.closest('td,th')) return false;
    const a = e.tagName === 'A' ? e : e.querySelector('a[href]');
    return !!a && norm(a.textContent).length >= b.text.length - 3;
  };
  const MENU_MIN = 12;
  const menuLine = (names) => `(menu of ${names.length} links: ${names.slice(0, 6).map((t) => clean(t, 40)).join(' | ')} | … ; find TEXT searches it, click NAME works)`;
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
        let t = buf.replace(/\s+/g, ' ').trim();
        if (t && cur) { t = uncut(t, cur); blocks.push({ el: cur, text: t, start: total, h: headLevel(cur), frame, fe }); total += t.length + 1; }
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
          if (n.shadowRoot) shadows.push(n.shadowRoot);
          return NodeFilter.FILTER_SKIP;
        },
      });
      const shadows = [];
      for (let n = tw.nextNode(); n; n = tw.nextNode()) {
        const b = blockOf(n);
        if (b !== cur) { flush(); cur = b; }
        buf += n.data;
      }
      flush();
      for (const sr of shadows) walkRoot(sr, frame, fe);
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
    for (let j = i + 1; j < I.blocks.length; j++) if (I.blocks[j].h && I.blocks[j].h <= lv) return j;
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
    ensureMut();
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
    const rowsSeen = new Set();
    for (const k of at) {
      {
        while (bi + 1 < I.blocks.length && I.blocks[bi + 1].start <= k) bi++;
        const i = bi, b = I.blocks[i], o = k - b.start;
        // A match in a table cell gives the whole row, once, under its table's caption.
        const tr = b.el && b.el.closest('td,th') && b.el.closest('tr'), rt = tr ? norm([...tr.cells].map((c) => norm(c.innerText || c.textContent)).filter(Boolean).join(' | ')) : '';
        if (rt && rt.length <= 300) {
          if (rowsSeen.has(tr)) continue;
          rowsSeen.add(tr);
          const tb = tr.closest('table'), cap = tb && tb.caption ? norm(tb.caption.textContent) : '', sc = sectionOf(I, i), under = cap || (sc && sc !== b ? sc.text : '');
          const w = [under ? `in "${clean(under, cap ? 80 : 40)}"` : '', bshown(b) ? '' : 'hidden'].filter(Boolean);
          hits.push(`[${bref(b)}] ${rt}${w.length ? ` (${w.join('; ')})` : ''}`);
          continue;
        }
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
    // What the page shows comes first; more than 5 hidden matches after shown ones wait
    // for --from.
    const isHid = (h) => / \((?:[^()]*; )?hidden(?:; [^()]*)?\)$/.test(h), nShown = hits.filter((h) => !isHid(h)).length;
    const fold = nShown && hits.length - nShown > 5;
    if (fold) hits.sort((x, y) => isHid(x) - isHid(y));
    const lines = [];
    let size = 0, i = from - 1;
    for (; i < hits.length; i++) {
      if (fold && from <= nShown && i >= nShown) break;
      if (size + hits[i].length > 3000 && lines.length) break;
      lines.push(hits[i]); size += hits[i].length + 1;
    }
    const r = { doc: lite.doc, url: location.href, matches: hits.length,
      found: lines };
    if (hits.length > lines.length) r.progress = `showing matches ${from}-${i} of ${hits.length} (the whole page was searched, hidden text too)`;
    const an = awayNote(I);
    if (an) r.unsearched = an;
    if (i < hits.length) r.more = `${hits.length - i} more matches${fold && i >= nShown ? ' (hidden text)' : ''}: litectl find "${clean(q, 40)}" --from ${i + 1}`;
    // fix2 (gap A): ids, classes and attributes are not text; say where to look.
    if (!hits.length) r.next = "litectl snapshot --ids # not in the text; this lists controls with their ids";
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
  // Elements for a selector. `li:has-text("Oak") button` is not CSS, but agents write it: the
  // part before it is narrowed to the elements that hold the words (case ignored; with
  // nothing before it, the innermost ones). Throws, as querySelectorAll does, on a bad one.
  const HASTEXT = /:(?:has-text|contains|text)\(\s*(?:"([^"]*)"|'([^']*)'|([^()"']*))\s*\)/i;
  const qsa = (sel, root) => {
    root = root || document;
    const m = HASTEXT.exec(sel);
    if (!m) return [...root.querySelectorAll(sel)];
    const parts = splitCommas(sel);
    let out = [];
    if (parts.length > 1) for (const p of parts) out.push(...qsa(p, root));
    else {
      const pre = sel.slice(0, m.index), post = sel.slice(m.index + m[0].length), w = norm(m[1] ?? m[2] ?? m[3]).toLowerCase();
      const bare = !pre.trim() || /[\s>+~]$/.test(pre);
      const base = [...root.querySelectorAll(bare ? pre + '*' : pre)].filter((e) => norm(e.textContent).toLowerCase().includes(w));
      const tail = post.match(/^[^\s>+~]*/)[0], rest = post.slice(tail.length);
      const set = new Set(base);
      if (bare) for (const e of base) for (let p = e.parentElement; p; p = p.parentElement) set.delete(p);
      const got = [...set].filter((e) => !tail || e.matches('*' + tail));
      if (!rest.trim()) out = got;
      else if (/^\s*[+~]/.test(rest)) throw new SyntaxError('has-text before + or ~');
      else for (const e of got) out.push(...qsa(':scope' + rest, e));
    }
    return [...new Set(out)].sort((a, b) => (a === b ? 0 : a.compareDocumentPosition(b) & 4 ? -1 : 1));
  };
  // The parts of a selector list: commas outside quotes and brackets.
  const splitCommas = (sel) => {
    const out = ['']; let q = '', d = 0;
    for (const c of sel) {
      if (q) { if (c === q) q = ''; } else if (c === '"' || c === "'") q = c;
      else if (c === '(' || c === '[') d++; else if (c === ')' || c === ']') d--;
      else if (c === ',' && !d) { out.push(''); continue; }
      out[out.length - 1] += c;
    }
    return out;
  };
  lite.query = (sel, attrs) => {
    ensureMut();
    let list;
    try { list = qsa(String(sel)); } catch (_) {
      return { ok: false, error: 'not a valid CSS selector; nothing was searched', next: "litectl query 'li:nth-child(3) a' # an example of the form; also a[href*=\"2027\"], input#entries" };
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

  // ---- agent mode (lean.rs)
  const picSrc = (i) => i.currentSrc || i.src || '';
  // Pictures that are content: not tiny, not drawn into the page's own code (data:).
  const realPics = () => [...document.images].filter((i) => /^https?:/.test(picSrc(i)) && !(+i.getAttribute('width') === 1 || +i.getAttribute('height') === 1) && getComputedStyle(i).display !== 'none' && (i.offsetParent || i.getClientRects().length));
  // Is the lean page enough to work on? {} or {kind} (see lean.rs), or {stop} for a bot check.
  lite.needs = () => {
    if (/^none/.test(pbHint())) return { stop: true };
    if (/^image\//.test(document.contentType || '')) return { kind: 'picture' };
    const t = norm(document.body ? document.body.innerText : ''), pics = realPics();
    const big = [...document.querySelectorAll('canvas')].some((c) => { const r = c.getBoundingClientRect(); return r.width >= 200 && r.height >= 150 && r.width * r.height >= innerWidth * innerHeight * 0.2; });
    if (big && t.length < 3000) return { kind: 'canvas' };
    if (t.length < 1500 && /(enable|turn on|allow|requires?|needs?) (your )?(browser'?s? )?(java ?script|images|pictures)|java ?script (is|must be) (disabled|required|enabled|turned)/i.test(t)) return { kind: 'asks' };
    if (t.length < 200 && pics.length && pics.length * 60 > t.length) return { kind: 'picture' };
    const fields = document.querySelector('input:not([type=hidden]),select,textarea,button,a[href]');
    if (t.length < 3 && !fields && document.body && document.body.childElementCount) return { kind: 'empty' };
    // Links and buttons that hold only a picture with no words for it.
    let mute = 0;
    for (const i of pics) { const c = i.closest('a[href],button,[role=button]'); if (c && !i.complete && !norm(i.alt) && !nameOf(c)) mute++; }
    // An article has such links among its many; what counts is a page worked by them.
    const ctl = document.querySelectorAll('a[href],button,[role=button]').length;
    if ((mute >= 3 && mute * 4 >= ctl) || document.querySelector('input[type=image]:not([alt])')) return { kind: 'buttons' };
    // A map or a gallery: pictures over half the window, and few words.
    if (t.length < 1500) {
      let area = 0;
      for (const i of pics) { const r = i.getBoundingClientRect(); area += Math.max(0, Math.min(r.right, innerWidth) - Math.max(r.left, 0)) * Math.max(0, Math.min(r.bottom, innerHeight) - Math.max(r.top, 0)); }
      if (area > innerWidth * innerHeight * 0.5) return { kind: 'picture' };
    }
    return {};
  };
  // After the picture setting and the filter have gone: ask again for what was refused.
  lite.refetch = () => {
    for (const l of [...document.querySelectorAll('link[rel~=stylesheet]')].slice(0, 40)) { const n = l.cloneNode(true); n.onload = n.onerror = () => l.remove(); l.after(n); }
    for (const s of [...document.querySelectorAll('style')].filter((s) => s.textContent.includes('@font-face')).slice(0, 20)) s.textContent = s.textContent;
    for (const v of document.querySelectorAll('video,audio')) if (v.error || v.networkState === 3) try { v.load(); } catch (_) {}
    return true;
  };
  // Pictures in view that are still on their way.
  lite.picturesDue = () => realPics().filter((i) => { const r = i.getBoundingClientRect(); return !i.complete && r.bottom > 0 && r.top < innerHeight; }).length + (document.fonts && document.fonts.status === 'loading' ? 1 : 0);
  lite.picsOut = () => realPics().filter((i) => !i.complete).length;
  const picLine = (i) => `[${refOf(i)}] "${clean(i.alt || i.title || '', 100)}" ${picSrc(i).slice(0, 200)}`;
  lite.pictures = () => realPics().slice(0, 1000).map(picLine);
  lite.pictureUrl = (n) => { const e = byRef(n), i = e && (e.tagName === 'IMG' ? e : e.querySelector('img')); return i ? picSrc(i) : ''; };

  // data ROW NAME=SELECTOR[@ATTR]...: one record for each element ROW matches, as JSON.
  // An empty selector is the row itself; @href and @src give the full address. The page is
  // only read; password values are never given. A part that is not there is null.
  // With no NAME=SELECTOR: every field it can find, named by column heading, class or tag.
  // For `litectl crawl`: what is shown, and where the page leads.
  lite.crawl = () => ({ title: clean(document.title, 300), url: location.href, text: visLines().join('\n').slice(0, 200000),
    links: [...new Set([...document.links].map((a) => a.href.split('#')[0]).filter((u) => /^https?:/.test(u)))].slice(0, 500) });
  lite.data = (row, spec) => {
    let rows;
    // Build 10: `title=h3\ a`: a backslash before a space or a quote, as for a shell. In CSS it
    // would make one name of "h3 a"; it is dropped unless the page has such a thing.
    let read = '';
    const plain = (s) => {
      const p = s.replace(/\\(?=[\s"'])/g, '').replace(/\s\\([>+~])\s/g, ' $1 ');
      if (p === s) return s;
      try { if (document.querySelector(s)) return s; } catch (_) { /* no selector as it stands */ }
      read = p; return p;
    };
    row = plain(row); spec = spec.map(([n, s, a]) => [n, plain(s), a]);
    try { rows = qsa(row); for (const [, s] of spec) if (s) qsa(s, document.createElement('i')); } catch (_) {
      return { ok: false, error: 'not a valid CSS selector; nothing was read', next: "litectl data 'li.item' name=h3 price=.price link='a@href'" };
    }
    const one = (e, a) => {
      if (!e) return null;
      if (e.tagName === 'INPUT' && (e.type === 'password' || (e.type === 'hidden' && SECRETISH.test(e.name || e.id || ''))) && (!a || a === 'value')) return e.value ? '(not shown)' : '';
      if (a) return /^(href|src)$/.test(a) && e[a] ? String(e[a]).slice(0, 500) : e.hasAttribute(a) ? clean(e.getAttribute(a), 500) : null;
      if (/^(INPUT|TEXTAREA)$/.test(e.tagName)) return /^(checkbox|radio)$/.test(e.type) ? String(e.checked) : clean(e.value, 500);
      if (e.tagName === 'SELECT') return clean(e.selectedOptions[0] ? e.selectedOptions[0].text : '', 200);
      return clean(uncut(norm(e.innerText || e.textContent), e), 500);
    };
    const key = (t) => norm(t).toLowerCase().replace(/[^\p{L}\p{N}]+/gu, '_').replace(/^_+|_+$/g, '').slice(0, 30);
    const nameFor = (e, from) => {
      const c = [...e.classList].find((x) => /^[a-z][\w-]*$/i.test(x));
      return c ? c.slice(0, 30) : from ? from : { A: 'link', IMG: 'image', H1: 'title', H2: 'title', H3: 'title', H4: 'title', H5: 'title', H6: 'title' }[e.tagName] || key(e.name || '') || e.tagName.toLowerCase();
    };
    const auto = (r) => {
      const o = {};
      let n = 0;
      const put = (k, v) => {
        if (v == null || v === '' || n >= 30) return;
        let x = k || 'text';
        for (let i = 2; Object.hasOwn(o, x); i++) x = `${k}_${i}`;
        o[x] = v; n++;
      };
      const seen = (e) => !e.checkVisibility || e.checkVisibility({ visibilityProperty: true });
      const own = (e) => norm([...e.childNodes].filter((c) => c.nodeType === 3).map((c) => c.nodeValue).join(' '));
      const visit = (e, name, top, from) => {
        if (/^(SCRIPT|STYLE|TEMPLATE|NOSCRIPT|SVG|BR|HR)$/i.test(e.tagName) || !seen(e)) return;
        const k = name || nameFor(e, from);
        if (/^(INPUT|SELECT|TEXTAREA)$/.test(e.tagName)) return put(key(nameOf(e)) || k, one(e));
        if (e.tagName === 'IMG') { put(k, clean(e.alt || '', 200)); return put(k + '_src', one(e, 'src')); }
        const words = own(e), kids = [...e.children];
        if (top && words) put('text', clean(words, 500));
        if (!top && (words || !kids.length)) {
          put(k, one(e));
          const a = e.tagName === 'A' ? e : e.querySelector('a[href]');
          if (a && a.href && norm(e.textContent)) put(k + '_href', one(a, 'href'));
          return;
        }
        const h = e.tagName === 'A' && e.getAttribute('href') && norm(e.textContent) ? one(e, 'href') : null;
        const pass = !top && kids.length === 1;
        for (const c of kids) visit(c, pass ? name : '', false, pass && (e.classList.length || /^H[1-6]$/.test(e.tagName)) ? k : '');
        if (h) put(k + '_href', h);
      };
      // The cells of a table row are named by the headings above them.
      const t = r.tagName === 'TR' && r.closest('table'), hr = t && [...t.rows].find((x) => x !== r && x.cells.length === r.cells.length && [...x.cells].every((c) => c.tagName === 'TH'));
      if (hr) [...r.cells].forEach((c, i) => visit(c, key(hr.cells[i].innerText || '') || 'column_' + (i + 1), false));
      else visit(r, '', true);
      return n ? o : { text: one(r) };
    };
    // A row of headings is no record.
    if (!spec.length) { const b = rows.filter((r) => !(r.tagName === 'TR' && r.cells.length && [...r.cells].every((c) => c.tagName === 'TH'))); if (b.length) rows = b; }
    const out = rows.slice(0, 1000).map((r) => JSON.stringify(spec.length ? Object.fromEntries(spec.map(([n, s, a]) => [n, one(s ? qsa(s, r)[0] : r, a)])) : auto(r)));
    return { ok: true, doc: lite.doc, url: location.href, count: rows.length, lines: out, read_as: read || undefined };
  };

  // Round 9 (LITE_UPLOAD): put a file lite read from disk (the agent named its path)
  // into a file field, as if chosen in the file dialog. The field may be hidden behind
  // a styled label; a label's ref works too. Nothing is sent.
  lite.upload = (n, doc, name, b64, type) => {
    const bad = check(n, doc, false);
    if (bad) return bad;
    let el = byRef(n);
    if (el && el.tagName === 'LABEL' && el.control) el = el.control;
    if (!el || el.tagName !== 'INPUT' || el.type !== 'file') return { ok: false, error: `[${n}] is not a file field`, next: 'litectl snapshot # file fields are listed as such' };
    if (el.disabled) return { ok: false, error: `[${n}] is disabled; nothing was done`, next: 'litectl snapshot # is there a field to fill or a box to tick first?' };
    const bin = atob(b64);
    const u8 = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) u8[i] = bin.charCodeAt(i);
    const dt = new DataTransfer();
    dt.items.add(new File([u8], name, { type: type || '' }));
    el.files = dt.files;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    lastMut = performance.now();
    return { ok: true, did: `chose ${name} (${u8.length} bytes, ${type || 'application/octet-stream'}) for [${n}]; the form was not sent` };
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
      try { list = qsa(to.slice(4).trim()); } catch (e) { return { why: 'the target is not a valid CSS selector' }; }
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
  const unhover = () => { for (const e of hovered) { try { e.removeAttribute('data-lite-hover'); e.dispatchEvent(new MouseEvent('mouseleave', { view: window })); } catch (x) { /* gone */ } } hovered = []; };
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
    const chain = [];
    for (let e = el; e && e.nodeType === 1; e = e.parentElement) chain.push(e);
    const o = { clientX: x, clientY: y, view: window, cancelable: true };
    el.dispatchEvent(new MouseEvent('pointerover', { ...o, bubbles: true }));
    el.dispatchEvent(new MouseEvent('mouseover', { ...o, bubbles: true }));
    for (const e of [...chain].reverse()) { e.setAttribute('data-lite-hover', ''); e.dispatchEvent(new MouseEvent('pointerenter', o)); e.dispatchEvent(new MouseEvent('mouseenter', o)); }
    el.dispatchEvent(new MouseEvent('pointermove', { ...o, bubbles: true }));
    el.dispatchEvent(new MouseEvent('mousemove', { ...o, bubbles: true }));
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
      if (groups.size >= 3 || vis('[role=radiogroup]').length >= 3) { /* list: in the guide */ }
      if (vis('input[role=combobox], input[list], input[aria-autocomplete], input[aria-controls], input[type=search]').length) { /* suggest: in the guide */ }
      if (vis('[role=tab]').length >= 2 || vis('details:not([open])').length >= 1 || vis('[aria-expanded=false]').length >= 2) { /* tabs: in the guide */ }
      if (vis('input:not([type=hidden]), select, textarea').length >= 2 && names.some((n) => /^(next|continue)\b/.test(n))) { /* form: in the guide */ }
      if (document.querySelector('a[rel=next], [aria-label*=pagination i], [class*=pagination i]') || names.some((n) => /^(next page|page \d+|load more|show more)/.test(n)) || vis('select').some((x) => /sort/i.test((x.name || '') + (x.id || '') + (x.getAttribute('aria-label') || '')))) { /* pages: in the guide */ }
      if (vis('iframe').some((f) => big(f, 100, 40))) out.push('frames');
      if (vis('[aria-busy=true], [class*=loading i], [class*=spinner i], [class*=skeleton i]').length) out.push('late');
    } catch (e) { return ''; }
    return out.length ? `${out.slice(0, 4).join(', ')}: litectl playbook NAME` : '';
  };
  lite.pbHint = pbHint;

  // Build 9: what a loop that turns pages needs to know, at once and with no waiting: the
  // shown words (one number a block, page counts and "Loading" left out), and what the page
  // itself says about where in the list this is ("Page 2 of 5", "1 to 10 of 140", a
  // numbered page list). `more`: it says there are later pages; `end`: that this is the last.
  const PG_OF = /\bpage:?\s*(\d{1,6})\s*(?:of|\/)\s*(\d{1,6})\b/i;
  const PG_RANGE = /\b(\d[\d,]*)\s*(?:to|-|\u2013|\u2014)\s*(\d[\d,]*)\s+(?:of|out of)\s+(?:about\s+)?(\d[\d,]*)/i;
  const PG_SHOW = /\bshowing\s+(\d[\d,]*)\s+(?:of|out of)\s+(\d[\d,]*)/i;
  const PG_WORDS = /\b(previous|prev|next|first|last|older|newer|back|go|page|pages|showing|results?|items?|entries|records|rows|of|to)\b|[^\p{L}]+/giu;
  const PG_LOADING = /^(loading|please wait|fetching|one moment|just a moment)\b.{0,40}$/i;
  lite.pageState = () => {
    const num = (s) => +String(s).replace(/,/g, '');
    const lines = [], weak = [], says = [];
    let loading = false;
    for (const b of pageIndex(null).blocks) {
      if (lines.length >= 3000) break;
      if (b.el && !shown(b.el)) continue;
      const t = b.text;
      if (t.length <= 120) {
        if (PG_LOADING.test(t)) { loading = true; continue; }
        const left = (x) => x.replace(PG_WORDS, ' ').trim();
        let m = PG_OF.exec(t), at = 0, all = 0;
        if (m) { at = num(m[1]); all = num(m[2]); }
        else if ((m = PG_RANGE.exec(t))) { at = num(m[2]); all = num(m[3]); if (num(m[1]) > at) m = null; }
        else if ((m = PG_SHOW.exec(t))) { at = num(m[1]); all = num(m[2]); }
        // At most one word beside the count ("1 to 10 of 140 boats"): a sentence is no count.
        if (m && at <= all && left(t.replace(m[0], ' ')).split(/\s+/).length <= 1) { says.push([at, all, clean(m[0], 40)]); continue; }
        if (/\bpage:?\s*\d/i.test(t) && !left(t)) { weak.push(t); continue; }
        if (/\p{L}/u.test(t) && !/\d/.test(t) && !left(t)) continue; // only the turners' own names
      }
      lines.push(t);
    }
    // A numbered page list: the marked number against the largest one.
    try {
      const n = (e) => { const m = /^\D{0,14}?(\d{1,4})\D{0,3}$/.exec(norm(e.textContent)); return m ? +m[1] : 0; };
      for (const c of [...document.querySelectorAll('[aria-current]:not([aria-current=false]), [class*=pagin i] :is(.active, .current, .selected, .is-active)')].slice(0, 20)) {
        const k = shown(c) ? n(c) : 0;
        const box = c.closest('nav, ul, ol, [role=navigation], [class*=pagin i], [class*=pager i]') || c.parentElement;
        if (!k || !box) continue;
        const ns = [...box.querySelectorAll('a, button, [role=button], [role=link]')].slice(0, 60).map(n).filter(Boolean);
        if (!ns.includes(k + 1) && !ns.includes(k - 1)) continue;
        const top = Math.max(k, ...ns);
        // The last number shown is the end only when the list is not cut short after it.
        if (top > k || !/(\u2026|\.\.\.)\W*(next|last|\u203a|\u00bb|>)?\W*$/i.test(norm(box.textContent))) says.push([k, top, `page ${k} of the ${top} listed`]);
      }
    } catch (_) { /* no list */ }
    // Build 10: in rows of pictures only, new pictures are new rows.
    for (const p of picRows()) lines.push(p);
    const h = (t) => { let x = 5381; for (let i = 0; i < t.length; i++) x = (x * 33 + t.charCodeAt(i)) >>> 0; return x; };
    const open = says.find(([a, z]) => a < z);
    // A page with nothing but its number: the number is what changes.
    return { ok: true, doc: lite.doc, lines: (lines.length ? lines : weak).map(h), only_number: !lines.length, loading, more: !!open, end: says.length > 0 && !open,
      says: open ? open[2] : says.length ? says[0][2] : '' };
  };
  // Build 9: may a step that names its control act now, without waiting for the whole page to
  // go quiet? Only when exactly that control is shown and enabled, the page has loaded, no
  // request is open and nothing is fading. A link also waits for the page's timers: a script
  // may be about to take it over (Wikipedia's search link leaves the page until then), but
  // not one timer left over when the step before waited for these very words (kind 'go').
  lite.canAct = (kind, arg) => {
    const i = lite.idle();
    if (i.ready !== 'complete' || i.moving || i.blank || i.pn > 0 || i.pt > 1 || i.ms < (kind === 'fill' ? 16 : 50)) return { href: i.href, go: false };
    let e = null;
    try {
      const m = /^css:(.*)$/is.exec(arg);
      if (m) e = qsa(m[1]).find((x) => shown(x) && !x.disabled) || null;
      else { const hs = nameHits(arg).hits; e = hs.length === 1 ? byRef(hs[0].ref) : null; }
    } catch (_) { e = null; }
    const link = !!(e && e.closest('a[href]'));
    return { href: i.href, go: !!e && shown(e) && !e.disabled && e.getAttribute('aria-disabled') !== 'true' && (i.pt === 0 || kind === 'go' || !(link || kind === 'fill')) };
  };

  lite.look = (qs, from, limit, F, pics) => {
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
      given: `${Math.min(M.given, M.total)} of ${M.total} characters (${M.mode})`,
      given_upto: Math.min(upto, M.total), total: M.total,
      text: M.out.slice(from, end), size: M.out.length, next: end < M.out.length ? end : 0,
      // Build 11: the same in every part, or the page changed between two of them (litectl look_page)
      mark: `${lite.doc} ${M.out.length} ${M.total} ${location.href}` };
    cutLateTitle(r);
    // A lean page with pictures still to come is not whole: text may wait for one of them.
    const po = pics && /^whole page/.test(M.mode) ? lite.picsOut() : 0;
    if (po) r.given = r.given.replace('(whole page', `(all but ${po} picture${po > 1 ? 's' : ''} and any text that waits for ${po > 1 ? 'them' : 'it'}: --pictures`);
    if (M.counts.length === 1 || M.stopped) r.matches_for = M.counts.join(', ');
    if (M.stopped) r.stopped = M.stopped;
    if (!from && !F) { const pb = pbHint(); if (pb) r.playbook = pb; }
    // `given: whole page` is true of page 1 of a 14-page list, and an agent took it for the
    // whole list. Only an element of its own counts, and only its numbers are repeated.
    if (!from) {
      let pn = null;
      const tw = document.createTreeWalker(document.body || document.documentElement, NodeFilter.SHOW_TEXT);
      for (let n; !pn && (n = tw.nextNode());) {
        if (n.data.length > 40 || !/page/i.test(n.data) || !n.parentElement) continue;
        const e = n.parentElement;
        pn = e.checkVisibility && !e.checkVisibility() ? null : [n.data, e.childElementCount < 4 ? e.textContent : ''].map((t) => t.trim().match(/^page\s+(\d{1,5})\s+of\s+(\d{1,5})$/i)).find(Boolean) || null;
      }
      if (pn && +pn[1] < +pn[2]) r.more_pages = `this is page ${pn[1]} of ${pn[2]} of a longer list; the other pages are not given here (filter it, or go through them: litectl playbook pages)`;
    }
    if (!from) { const st = styleText(); if (st.length) r.style_text = 'drawn by the page\'s style, not part of its text below: ' + st.map((t) => `"${t}"`).join(', '); }
    const an = awayNote(I);
    if (an) r.unsearched = an;
    // Agent mode: the pictures a lean tab did not load. Five or fewer are listed; more are
    // counted (`pictures` lists every one with its address).
    if (!from && !qs.length && pics) {
      const p = realPics().filter((i) => i.alt || i.getBoundingClientRect().width >= 60 || +i.getAttribute('width') >= 60);
      if (p.length) r.pictures = p.length <= 5 ? p.map(picLine) : [`${p.length}, not loaded: litectl pictures lists them (description, address)`];
    }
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
    let toldMenu = false, toldFind = false;
    let hidRun = 0, hidHead = '', hidAll = 0, hidParts = [], hidMenu = false, hidList = false, toldList = false;
    // prod3 (fault D5): is this hidden block part of a menu (a closed list that a button
    // opens)? Only then does the line say to open the menu first.
    const inMenu = (el) => {
      if (!P3) return true;
      if (!el || !el.closest) return false;
      if (el.closest('[role=menu],[role=menubar],[role=listbox],[role=tree],details,nav,[popover]')) return true;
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
      // Scorecard: the advice is given once a reply; later lines are the size and words only.
      // A word or two for screen readers, or a closed menu's few items: only the latter is
      // worth a line. The size of all of it is on `given:`.
      if (hidRun < 60 && !hidMenu && !hidList) { /* counted only */ }
      else if (FIX9 && hidRun <= 240) out += `(hidden text left out: "${hidParts.map((t) => clean(t, 60)).join(' | ')}"${hidMenu && !toldMenu ? '; to click an item, click its menu first' : ''}${hidList && !toldList ? '; to choose from a drop-down list: fill NAME OPTION' : ''})\n`;
      else out += `(hidden text left out: ${hidRun} characters, starting "${clean(hidHead, 40)}"${toldFind ? '' : '; litectl find TEXT searches it'})\n`;
      if (hidRun <= 240) { toldMenu = toldMenu || hidMenu; toldList = toldList || hidList; } else toldFind = true;
      hidAll += hidRun; hidRun = 0; hidHead = ''; hidParts = []; hidMenu = hidList = false;
    };
    // --for gives the items that hold the words, on a short page as on a long one (the whole
    // page used to follow them: 8,500 characters where one row was asked for). When no word
    // is on a page that fits, the page itself is the answer.
    const some = qs.some((q) => findAt(q.toLowerCase()).length);
    if (!qs.length || shownTotal <= 1500 || (!some && shownTotal <= limit)) {
      mode = shownTotal <= limit ? 'whole page' : 'start of page';
      let lastFrame = null, lastRow = null, menuEnd = 0, menuAll = 0;
      let cutAt = -1;
      for (let bx = 0; bx < I.blocks.length; bx++) {
        const b = I.blocks[bx];
        if (mode !== 'whole page' && given >= limit) { cutAt = bx; break; }
        // Scorecard: a drop-down gives the option chosen now, not every option it has
        // (`snapshot` lists them; `find` still searches them).
        const op = b.el && b.el.tagName === 'OPTION' ? b.el : null;
        if (op && !op.selected) { const sl = op.closest('select'); if (sl && !sl.multiple && sl.size < 2 && shown(sl)) continue; }
        if (skipHidden && !bshown(b)) { if (!hidRun) hidHead = b.text; hidRun += b.text.length; hidParts.push(b.text); if (b.el && b.el.closest('select')) hidList = true; else if (inMenu(b.el)) hidMenu = true; continue; }
        flushHidden();
        // A long menu is one line with its first names (an answer is rarely in one).
        if (bx >= menuEnd && menuLink(b)) {
          let e = bx; const names = [];
          while (e < I.blocks.length && (!bshown(I.blocks[e]) || menuLink(I.blocks[e]))) { if (bshown(I.blocks[e])) names.push(I.blocks[e].text); e++; }
          menuEnd = e;
          if (names.length >= MENU_MIN) { out += menuLine(names) + '\n'; menuAll += names.join('').length; bx = e - 1; lastRow = null; continue; }
        }
        if (b.frame && b.frame !== lastFrame) out += `(frame ${b.frame})\n`;
        else if (!b.frame && lastFrame) out += '(frame end)\n'; // r9t: back on the page itself
        lastFrame = b.frame;
        const t = mode === 'whole page' ? b.text : b.text.slice(0, limit - given);
        // Scorecard: the cells of a table row are one line, as in `read`.
        const cell = b.el && b.el.closest('td,th'), row = cell && t.length < 200 ? cell.parentElement : null;
        if (row && row === lastRow && out.endsWith('\n')) out = out.slice(0, -1) + ' ';
        lastRow = row;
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
      if (menuAll) mode += `; ${menuAll} characters of long menus left out: read --all`;
      for (const q of qs) counts.push(`"${clean(q, 40)}": ${findAt(q.toLowerCase()).length}`);
    } else {
      mode = 'matches only';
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
        if (qs.length > 1 || alone || !at.length) out += `== matches for "${clean(q, 60)}": ${alone ? 0 : at.length}${alone}\n`;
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
          // A table's row stands alone: its table's caption says what it is part of.
          const row = b.el && item.tagName === 'TR' ? item : null;
          for (let p = b.el && !row ? item.parentElement : null; p && p !== document.body && p !== document.documentElement; p = p.parentElement) {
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
          const cap = row && row.closest('table') && row.closest('table').caption, under = cap ? norm(cap.textContent) : secAt[bi] && secAt[bi] !== b ? secAt[bi].text : '';
          out += `[${bref(b)}] ${t}${under ? ` (in "${clean(under, cap ? 80 : 40)}")` : ''}${bshown(b) ? '' : ' (hidden)'}${b.frame ? ` (frame ${b.frame})` : ''}\n`;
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
    ensureMut();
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
    cutLateTitle(r);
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
    // (mark: as in look, the same in every part unless the page changed between two)
    const r = { doc: lite.doc, url: location.href, text: part, mark: `${lite.doc} ${text.length} ${I.total} ${location.href}` };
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
    ensureMut();
    if (!RJ) return off();
    const I = pageIndex(F || null);
    let i = -1, note = null;
    if (name) {
      const w = norm(name).toLowerCase();
      const hs = [];
      I.blocks.forEach((b, j) => { if (b.h) hs.push([b.text.toLowerCase(), j]); });
      const pick = hs.find(([t]) => t === w) || hs.find(([t]) => t.startsWith(w)) || hs.find(([t]) => t.includes(w));
      if (!pick) return { ok: false, error: 'no heading on this page has that name', next: `litectl find ${plain(name) ? `"${name}"` : shq(name)} # or litectl outline: the headings` };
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
      if (i < 0) return { ok: false, error: `[${n}] holds no text`, next: 'litectl outline # then litectl read --section with one of its headings' };
      if (!I.blocks[i].h) {
        const sec = sectionOf(I, i);
        if (!sec) return { ok: false, error: `[${n}] is not under any heading`, next: `litectl read ${n} # its own text; the whole page: litectl read --all` };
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
    return cutLateTitle(r);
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
        return { ok: false, error: `no [${n}] on this page; nothing was done (a bare number is a ref)`, next: `litectl click name:${n} # the control named ${n}` };
      return { ok: false, error: `no [${n}] on this page`, next: 'litectl snapshot' };
    }
    if (!el.isConnected) return { ok: false, error: `[${n}] is stale: the page removed or re-drew it`, next: 'litectl snapshot' };
    if (!act) return null;
    if (P4 && act === true && listed.has(n) && listed.get(n) !== listKey(el)) {
      return { ok: false, error: `[${n}] is stale: it was "${pq(listed.get(n), 40)}" when listed and is now "${pq(listKey(el), 40)}"; nothing was done`,
        next: 'litectl snapshot # or click it by its new name' };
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
          next: `litectl click ref:${n} # for the ref; for the control with that name: litectl click name:${clean(typed, 20)}`, candidates: [lineOf(el), ...other.slice(0, 3).map((x) => x.line)] };
      }
    }
    if (!shown(el)) {
      // r9u fix6: name the control(s) that open the closed part around it, by ref, so
      // the agent does not go round snapshot -> hidden -> snapshot.
      const chain = FIX6 ? openChain(el) : [];
      if (chain.length) return { ok: false, error: `[${n}] is hidden: it sits in a closed menu or part`,
        next: `litectl steps ${chain.map((o) => `'click ${refOf(o)}'`).join(' ')} 'click ${n}' # opens it first` };
      return { ok: false, error: `[${n}] is hidden`, next: 'litectl snapshot # it may sit in a closed menu or tab' };
    }
    if (el.disabled || el.getAttribute('aria-disabled') === 'true') return { ok: false, error: `[${n}] is disabled; nothing was done`, next: 'litectl snapshot # is there a field to fill or a box to tick first?' };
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
    if (!hit) return { ok: false, error: `[${n}] is off screen and could not be scrolled into view`, next: 'litectl snapshot' };
    // The cover's text is page text: it goes in covered_by (shown below the marker).
    return { ok: false, error: `[${n}] is covered by another element (see covered_by)`, covered_by: describe(hit),
      next: 'litectl press Escape # or close what covers it by its own button; more: litectl playbook covered' };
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
      for (let a = deep; a && a !== el && el.contains(a); a = a.parentElement) {
        if (interactive(a)) { el = deep; break; }
      }
    }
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

  const edText = (el) => (el.innerText || '').replace(/\u200b/g, '').replace(/\r\n/g, '\n').replace(/\n$/, '');

  // Place the DOM selection inside a rich editor's content wrapper ([data-contents="true"])
  // instead of selecting the outer contenteditable itself, so DraftJS/Lexical/Slate keep
  // their internal [data-block] tree intact when clearing or inserting text.
  const selectRich = (el, selectAll) => {
    if (!el.isConnected) return;
    const s = getSelection();
    if (!s) return;
    const root = el.querySelector('[data-contents="true"]') || el;
    const tw = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
    const texts = [];
    for (let n = tw.nextNode(); n; n = tw.nextNode()) texts.push(n);
    const rg = document.createRange();
    if (selectAll && texts.length) {
      const first = texts[0], last = texts[texts.length - 1];
      rg.setStart(first, 0);
      rg.setEnd(last, last.length);
    } else if (!selectAll && texts.length) {
      const last = texts[texts.length - 1];
      rg.setStart(last, last.length);
      rg.collapse(true);
    } else {
      const dt = root.querySelector('[data-text="true"]');
      const leaf = (dt && dt.parentElement) || root.querySelector('[data-offset-key]') || root.querySelector('[data-block="true"]') || root;
      rg.setStart(leaf, 0);
      rg.collapse(true);
    }
    s.removeAllRanges();
    s.addRange(rg);
    document.dispatchEvent(new Event('selectionchange'));
  };

  const tick = async (ms = 30) => {
    const wasTyping = !!window.__liteAgentTyping;
    if (wasTyping) window.__liteAgentTyping = false;
    try {
      await new Promise((r) => setTimeout(r, ms));
    } finally {
      if (wasTyping) window.__liteAgentTyping = true;
    }
  };
  const removedErr = () => ({ ok: false, error: 'field was removed from the page while filling' });
  const sendPaste = (el, text) => {
    if (!el.isConnected) return false;
    try {
      const dt = new DataTransfer();
      dt.setData('text/plain', text);
      const pev = new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: dt });
      // Some WebKit builds ignore clipboardData in the ClipboardEvent constructor.
      if (!pev.clipboardData || pev.clipboardData.getData('text/plain') !== text) {
        try { Object.defineProperty(pev, 'clipboardData', { value: dt }); } catch (_) {}
      }
      el.dispatchEvent(pev);
      return pev.defaultPrevented;
    } catch (_) {
      return false;
    }
  };
  const clearRich = async (el) => {
    if (!el.isConnected) return false;
    if (edText(el) === '') return true;
    selectRich(el, true);
    await tick(25);
    if (!el.isConnected) return false;
    el.dispatchEvent(new InputEvent('beforeinput', {
      inputType: 'deleteContentBackward', bubbles: true, cancelable: true, composed: true,
    }));
    await tick(40);
    if (!el.isConnected) return false;
    for (let pass = 0; pass < 2 && edText(el) !== ''; pass++) {
      if (!el.isConnected) return false;
      selectRich(el, true);
      document.execCommand('delete');
      await tick(20);
    }
    return el.isConnected;
  };

  // Replace the text in a text field. execCommand gives the page real-looking
  // beforeinput/input events; if it did not take (number/date fields), set the value
  // directly and send input + change ourselves.
  const typeInto = async (el, text) => {
    el.focus({ preventScroll: true });
    if (el.isContentEditable) {
      const isRich = !!el.closest('[data-contents],[data-lexical-editor],[data-slate-editor],.public-DraftEditor-content') ||
        !!el.querySelector('[data-contents],[data-block="true"]');
      const wantNorm = text.replace(/\r\n/g, '\n');
      const wantTrim = wantNorm.trim();
      if (isRich) {
        if (text === '') {
          if (!await clearRich(el)) return removedErr();
          el.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
          el.dispatchEvent(new Event('change', { bubbles: true }));
          return { ok: true };
        }
        const prev = edText(el);
        let handled = false;
        if (prev !== '') {
          // Select inside [data-contents] and let DraftJS commit selection + paste
          // asynchronously before falling back to clearing or execCommand.
          selectRich(el, true);
          await tick(30);
          if (!el.isConnected) return removedErr();
          handled = sendPaste(el, text);
          for (let i = 0; i < 8; i++) {
            await tick(30);
            if (!el.isConnected) return removedErr();
            if (edText(el) !== prev) break;
          }
          let got = edText(el);
          if (got !== '' && (got.trim() === wantTrim || (handled && got !== prev && !got.startsWith(prev)))) {
            el.dispatchEvent(new Event('change', { bubbles: true }));
            return { ok: true };
          }
          // Paste appended or did not replace the previous content: clear cleanly, then paste.
          if (!await clearRich(el)) return removedErr();
          selectRich(el, false);
          await tick(25);
          if (!el.isConnected) return removedErr();
          handled = sendPaste(el, text);
          for (let i = 0; i < 8; i++) {
            await tick(30);
            if (!el.isConnected) return removedErr();
            if (edText(el) !== '') break;
          }
          got = edText(el);
          if (got !== '') {
            el.dispatchEvent(new Event('change', { bubbles: true }));
            return { ok: true };
          }
        } else {
          selectRich(el, false);
          await tick(25);
          if (!el.isConnected) return removedErr();
          handled = sendPaste(el, text);
          for (let i = 0; i < 8; i++) {
            await tick(30);
            if (!el.isConnected) return removedErr();
            if (edText(el) !== '') break;
          }
          if (edText(el) !== '') {
            el.dispatchEvent(new Event('change', { bubbles: true }));
            return { ok: true };
          }
        }
        if (!el.isConnected) return removedErr();
        // Never double-insert via execCommand when the page accepted the paste event.
        if (handled) {
          return { ok: false, error: 'the page accepted the paste event, but no text appeared in the field' };
        }
        // Unhandled paste left the editor empty: fall back to line-by-line insertText.
        selectRich(el, false);
        const lines = wantNorm.split('\n');
        for (let i = 0; i < lines.length; i++) {
          if (lines[i] !== '') document.execCommand('insertText', false, lines[i]);
          if (i < lines.length - 1) {
            if (!document.execCommand('insertParagraph', false, null)) {
              document.execCommand('insertLineBreak', false, null);
            }
          }
        }
      } else {
        if (edText(el) !== '') {
          for (let pass = 0; pass < 2; pass++) {
            const rg = document.createRange();
            rg.selectNodeContents(el);
            const s = getSelection(); s.removeAllRanges(); s.addRange(rg);
            document.execCommand('selectAll');
            document.execCommand('delete');
            if (edText(el) === '') break;
          }
        }
        if (text === '') {
          el.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
          el.dispatchEvent(new Event('change', { bubbles: true }));
          return;
        }
        if (wantNorm.includes('\n')) {
          const handled = sendPaste(el, text);
          const got = edText(el).trim();
          if (got !== '' && (got === wantTrim || handled)) {
            el.dispatchEvent(new Event('change', { bubbles: true }));
            return;
          }
        }
        const rg = document.createRange();
        rg.selectNodeContents(el);
        const s = getSelection(); s.removeAllRanges(); s.addRange(rg);
        if (wantNorm.includes('\n')) {
          const lines = wantNorm.split('\n');
          for (let i = 0; i < lines.length; i++) {
            if (lines[i] !== '') document.execCommand('insertText', false, lines[i]);
            if (i < lines.length - 1) {
              if (!document.execCommand('insertParagraph', false, null)) {
                document.execCommand('insertLineBreak', false, null);
              }
            }
          }
        } else {
          document.execCommand('insertText', false, text);
        }
      }
    } else {
      if (el.select) el.select();
      if (text === '') document.execCommand('delete');
      else document.execCommand('insertText', false, text);
    }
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
    .filter((e) => !e.disabled && e.type !== 'hidden' && +(e.getAttribute('tabindex') || 0) >= 0 && shown(e));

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
    if (!key) return { ok: false, error: `unknown key ${k}`, next: 'litectl press Tab # keys: Enter Tab Escape Backspace Delete Space ArrowDown PageUp PageDown Home End Insert F1-F12, one character, Control+a; a right-click is click NAME --right' };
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
        // Hidden elements first and cheaply (they are left out below anyway): their style
        // is the slow part (see contentsBox), twice for every action.
        if (!e.getClientRects().length) continue;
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
  const textNow = () => {
    const order = ((document.body && document.body.innerText) || '').split('\n').map((s) => clean(s, 120)).filter(Boolean);
    for (const t of styleText()) order.push(t);
    const text = new Set(order);
    // Web test 6: how often each line shows (a log that adds "click" a second time).
    const tcount = new Map();
    for (const l of order) tcount.set(l, (tcount.get(l) || 0) + 1);
    text.counts = tcount;
    // Evals 2: text inside this page's own frames and open shadow roots counts too (a
    // click on a button in a frame replied "no visible change" while its answer showed
    // there). Bounded: 20 frames, 300 shadow hosts, 400 lines.
    {
      try {
        let n = 0;
        const add = (t) => { for (const l of String(t || '').split('\n')) { const c = clean(l, 120); if (c && n < 400) { text.add(c); n++; } } };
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
    return { text, order, frames };
  };
  const state = () => {
    const lines = new Map();
    for (const x of collect()) if (x.ref) lines.set(x.ref, x.line);
    const { text, order, frames } = textNow();
    const a = document.activeElement;
    const focus = a && a !== document.body && interactive(a) ? lineOf(a) : '';
    const se = document.scrollingElement || document.documentElement;
    return { lines, text, order: FIX6 ? order : null, frames, focus, url: location.href, title: document.title, sy: se ? se.scrollTop : scrollY, sh: se ? se.scrollHeight - innerHeight : 0, boxes: boxTops() };
  };
  let before = null;

  // Build 10: is what the page shows now the page its address names? lite asks before a reply
  // (drive.rs ready_gate) and again every 50 ms while the answer is `wait` (3 s at most).
  //   nothing: a script the action asked for is still coming and nothing has changed yet;
  //   stale:   the address changed since the action, the text of the page before still stands;
  //   bare:    only a loading notice shows, or next to nothing while scripts still fetch.
  const READY_MS = 3000, SHORT = 80;
  // (Build 11: not when only the query or the fragment differs and nothing is on its way: a
  // sort, a filter or a tab may rightly keep its text. Build 12: the reply says so, `same`.)
  // An address is another page's when more than an ordinary #anchor differs.
  const navKey = () => location.href.replace(/#(?![/!]).*$/, '');
  const LOADING = /^(?:(?:loading|fetching)(?:\W*$|\s+[\w-]+$|\b.{0,60}(?:\.\.\.|\u2026)$)|(?:please wait|one moment)\b.{0,60}$|(?:searching|working|processing|preparing)\b.{0,40}(?:\.\.\.|\u2026)$)/i;
  // Build 12: '#/tides' and '#!/tides' name a page, as a path does.
  const route = () => location.pathname + (/^#!?\//.test(location.hash) ? location.hash : '');
  // Build 12: a timer of 5 s or less, or an open WebSocket or EventSource (track.js).
  const onWay = () => {
    if (!TRK) return false;
    const q = new Event(TRK + 'way', { cancelable: true });
    dispatchEvent(q);
    return q.defaultPrevented;
  };
  let left = null;   // the page being left: { key, href, calm (answered without a wait), path (route), title, text, order, frames, at (when the address was seen to change) }
  let late = null;   // Build 11: { title, key, at }: the title of the page left, while its new address may still show it
  let actAt = 0, leftSeen = -1, actSeen = -1, bareAt = 0, bareOld = null, shortKey = null;
  // Rows of pictures with no words: a picture's address and description stand for the row.
  const picRows = () => {
    const out = [];
    let k = 0;
    for (const im of document.images) {
      if (++k > 600) break;
      const src = im.currentSrc || im.src || '';
      // (one still to be filled in is no new picture when its real address comes)
      if ((!src || /^data:/.test(src)) && (!im.alt || im.loading === 'lazy' || /\bdata-(lazy|src|original)/.test([...im.attributes].map((a) => a.name).join(' ')))) continue;
      let row = im.closest('li,tr,article,figure,[role=listitem],[role=row],[role=gridcell]');
      if (!row) {
        let e = im;
        for (let n = 0; n < 5 && e.parentElement && !row; n++) {
          if ([...e.parentElement.children].filter((c) => c.tagName === 'IMG' || c.querySelector('img')).length >= 2) row = e;
          else e = e.parentElement;
        }
      }
      if (!row || !shown(im) || norm(row.innerText || '')) continue;
      out.push(`(picture) ${src.slice(0, 500)} ${im.alt || ''}`);
    }
    return out;
  };
  // The lines of menus, page heads and feet.
  const menuLines = () => {
    const skip = new Set();
    for (const e of document.querySelectorAll('nav,[role=navigation],[role=banner],[role=contentinfo],header,footer')) {
      if (/^(HEADER|FOOTER)$/.test(e.tagName) && e.closest('main,[role=main],article,section,dialog,[role=dialog]')) continue;
      for (const l of (e.innerText || '').split('\n')) skip.add(clean(l, 120));
    }
    return skip;
  };
  // Has the main text changed since the page that was left? New lines count, and lines that
  // went; not menus, page heads and feet, loading notices, "3 minutes ago", or the title that a
  // site reads out to screen readers when the address changes.
  // Build 11: the same lines in a new order are new text too (a sort).
  const arrived = (was, now) => {
    const skip = menuLines();
    const title = document.title.toLowerCase();
    const counts = (l) => !skip.has(l) && !was.menus.has(l) && !LOADING.test(l) && !/\b(\d+|an?|a few) (second|minute|hour)s? ago\b|^(just )?now$/i.test(l) && !/^navigated to\b/i.test(l) && !title.includes(l.toLowerCase());
    let words = 0, digits = 0, gone = 0, old = 0;
    for (const l of now.text) if (!was.text.has(l) && counts(l)) { if (/\p{L}/u.test(l)) words++; else digits++; }
    for (const l of was.text) if (/\p{L}/u.test(l) && counts(l)) { old++; if (!now.text.has(l)) gone++; }
    // Only lines that show as often as before: one that came or went is judged above.
    const a = now.text.counts, b = was.text.counts, both = (l) => a.get(l) === b.get(l) && counts(l);
    const o1 = (was.order || []).filter(both), o2 = (now.order || []).filter(both);
    if (o1.length === o2.length && o1.some((l, i) => l !== o2[i])) return true;
    return words > 0 || digits >= 3 || (gone > 0 && gone >= old / 20) || now.frames.some((u) => u && !was.frames.includes(u)) || picRows().some((p) => !was.pics.has(p));
  };
  // The main text when it is under SHORT characters (loading notices apart), else null.
  const shortText = () => {
    const root = [...document.querySelectorAll('main,[role=main]')].find((e) => shown(e)) || document.body;
    if (!root || !/^http/.test(location.protocol)) return null;
    let n = 0, all = '', notice = false, whole = false;
    const vis = (e) => !e.checkVisibility || e.checkVisibility({ visibilityProperty: true });
    const walk = (r) => {
      const tw = document.createTreeWalker(r, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT, { acceptNode: (x) => {
        if (x.nodeType === 3) return x.data.trim() ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT;
        if (IX_SKIP.has(x.tagName) || (root === document.body && /^(NAV|HEADER|FOOTER)$/.test(x.tagName))) return NodeFilter.FILTER_REJECT;
        if (/^(IFRAME|FRAME|CANVAS|VIDEO|OBJECT|EMBED)$/.test(x.tagName)) { const b = x.getBoundingClientRect(); if (b.width >= 100 && b.height >= 40) whole = true; return NodeFilter.FILTER_REJECT; }
        if (x.shadowRoot) walk(x.shadowRoot);
        return NodeFilter.FILTER_SKIP;
      } });
      for (let x = tw.nextNode(); x && !whole; x = tw.nextNode()) {
        const t = x.data.replace(/\s+/g, ' ').trim();
        if (!x.parentElement || !vis(x.parentElement)) continue;
        // (a notice may be cut by tags: "Loading<b>...</b>")
        if (LOADING.test(t)) notice = true; else if (/[\p{L}\p{N}]/u.test(t)) n += t.length + 1;
        all += t + ' ';
        if (n >= SHORT) whole = true;
      }
    };
    walk(root);
    return whole ? null : { t: all, notice };
  };
  // At the start of an action.
  const readyMark = () => {
    // (a page still awaited stays so for its 3 s; after that what shows is the page there is)
    if (!(left && left.at && !left.calm && performance.now() - left.at < READY_MS && navKey() !== left.key && !arrived(left, before))) left = { key: navKey(), href: location.href, calm: false, path: route(), title: document.title, text: before.text, order: before.order, frames: before.frames, pics: new Set(picRows()), menus: menuLines(), at: 0 };
    actAt = performance.now(); leftSeen = actSeen = -1; bareAt = 0;
    shortKey = shortText() ? navKey() : null;
  };
  // busy: scripts or data are on their way; act: some that the action asked for; page: check
  // the page too (no: the next step waits by itself).
  lite.ready = (busy, act, page) => {
    const now = performance.now();
    // (a click that has shown nothing is watched for 250 ms: react.dev asks for its search box's
    // script a moment after the click; not a click into a field, nor where no script can act)
    if (before && now - actAt < (act ? READY_MS : before.kind === 'click' && !before.field && !noScripts() ? 250 : 0) && location.href === before.url) {
      if (actSeen === lastMut) return { s: 'nothing', wait: true };
      const a = state(), b = before, seen = lastMut;
      if (![...a.text].some((t) => !b.text.has(t)) && ![...b.text].some((t) => !a.text.has(t)) && a.lines.size === b.lines.size && ![...a.lines].some(([r, l]) => b.lines.get(r) !== l)) { actSeen = seen; return { s: 'nothing', wait: true }; }
    }
    if (!page) return { s: 'ok' };
    let kept = false; // Build 12: the address changed, the text did not, and that is the answer
    if (left && location.href !== left.href) {
      if (!left.at) left.at = now;
      const same = leftSeen === lastMut;
      leftSeen = lastMut;
      if (same || !arrived(left, textNow())) {
        // (an ordinary #anchor is never waited for; `calm` is kept, so later reads do not wait either)
        left.calm = left.calm || navKey() === left.key || (route() === left.path && !busy && !act && pendT <= 0 && pendN <= 0 && !onWay());
        if (!left.calm) return { s: 'stale', wait: now - left.at < READY_MS };
        kept = true;
      } else {
        if (route() !== left.path) late = { title: left.title, key: navKey(), at: left.at };
        left = null;
      }
    }
    const b = shortText();
    // (a page that was as short before the action, at the same address, is just a short page)
    if (!b || !(b.notice || (busy && shortKey !== navKey()))) { bareAt = 0; return { s: 'ok', same: kept }; }
    const r = { s: 'bare', notice: b.notice, wait: false };
    if (b.t === bareOld) return r;
    if (!bareAt) bareAt = now;
    if (now - bareAt < READY_MS) r.wait = true; else bareOld = b.t;
    return r;
  };

  // Build 11: a site may set its title up to a second after its new text (GitHub). For 3 s after
  // the address changed, a title that is still the old page's is left out, and the reply says so.
  const cutLateTitle = (r) => {
    if (late && performance.now() - late.at < READY_MS && navKey() === late.key && document.title === late.title) {
      delete r.title;
      r.title_left_out = 'the page still has the title of the page before it';
    }
    return r;
  };

  // ---- wait for text (work item 7) ---------------------------------------------------
  // Visible text = text a person could see: in a rendered element that is not
  // transparent (opacity or colour), not clipped to a dot and not pushed off the page.
  // innerText alone would count transparent text. Open shadow roots are included.
  const norm = (s) => String(s || '').replace(/\s+/g, ' ').trim();
  const visLines = (outLabels) => {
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
          const b = blockOf(n.parentElement);
          if (b !== curBlock) { cut(); curBlock = b; }
          cur += n.data;
        } else {
          if (outLabels && (n.hasAttribute('aria-label') || n.hasAttribute('title') || n.hasAttribute('placeholder')) && shown(n)) {
            for (const attr of ['aria-label', 'title', 'placeholder']) {
              const v = n.getAttribute(attr);
              if (v && /\S/.test(v)) outLabels.push(norm(v));
            }
          }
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
  const waitText = () => {
    const vl = [];
    const bl = visLines(vl);
    return norm(bl.join(' ') + (vl.length ? ' ' + vl.join(' ') : ''));
  };
  const elLabelText = (e) => {
    const parts = [];
    if (e.textContent && e.textContent.length < 2000) parts.push(e.textContent);
    if (e.getAttribute) {
      for (const attr of ['aria-label', 'title', 'placeholder']) {
        const v = e.getAttribute(attr);
        if (v) parts.push(v);
      }
    }
    return norm(parts.join(' '));
  };
  const count = (hay, t) => {
    if (!t) return 0;
    let n = 0;
    for (let i = hay.indexOf(t); i >= 0; i = hay.indexOf(t, i + t.length)) n++;
    return n;
  };
  // Visible text before the last action and when its reply was made, for a later
  // stand-alone wait (text already there before the action does not count).
  let actText = null, replyText = null;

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
      const c = count(fold(waitText(), exact), t);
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
  lite.mark = () => { ensureMut(); actText = waitText(); replyText = null; touched.clear(); noteTouched = !!TRK; return { ok: true }; };

  // Stand-alone wait. mode: 'after' (default: ignore text that was there before the
  // last action), 'now' (any visible copy counts), 'new' (a new page: any copy counts).
  lite.wait = (text, gone, mode, ms, exact) => {
    ensureMut();
    const t = fold(norm(text), exact);
    const vt = fold(waitText(), exact);
    let base = 0;
    if (!gone && mode === 'after' && actText !== null) {
      base = Math.min(count(fold(actText, exact), t), replyText === null ? Infinity : count(fold(replyText, exact), t), count(vt, t));
      // Written again since the action (Done -> Loading -> Done): it counts as new.
      for (const e of touched) if (e.isConnected && e !== document.body && count(fold(elLabelText(e), exact), t)) { base = 0; break; }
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
        const others = all.filter((x) => x.ref !== hits[0].ref && tw && wn(x).some((t) => (' ' + t + ' ').includes(' ' + tw + ' ')));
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
  // Several shown controls with one name that do the same thing: links to one address, or
  // submit buttons that send the same form (or the same form drawn twice, as the search
  // box on docs.python.org). Returns the one to press, or null when they differ or when
  // what they do cannot be told (a plain script button). Of two copies of a form, the one
  // that has been filled in is meant; if both have been, null.
  const formKey = (f, b) => JSON.stringify([f.action, f.method, f.target, b.name, b.value, b.getAttribute('formaction'),
    [...f.elements].filter((e) => e.name && !/^(submit|button|image|reset)$/.test(e.type)).map((e) => [e.name, e.type, e.type === 'hidden' ? e.value : ''])]);
  const filledIn = (f) => [...f.elements].some((e) => (e.type === 'checkbox' || e.type === 'radio') ? e.checked !== e.defaultChecked
    : e.tagName === 'SELECT' ? [...e.options].some((o) => o.selected !== o.defaultSelected && [...e.options].some((x) => x.defaultSelected))
      : 'defaultValue' in e && e.type !== 'hidden' && e.value !== e.defaultValue);
  const sameDeed = (hits) => {
    const els = hits.map((h) => byRef(h.ref));
    if (els.some((e) => !e || e.disabled || e.getAttribute('aria-disabled') === 'true')) return null;
    const scripted = (e) => [...e.attributes].some((a) => a.name.startsWith('on'));
    if (els.some(scripted)) return null;
    if (els.every((e) => e.tagName === 'A' && /^https?:/.test(e.href || '') && !/^\s*#/.test(e.getAttribute('href')) && !e.getAttribute('role'))) {
      return els.every((e) => e.href === els[0].href && e.target === els[0].target && e.download === els[0].download) ? { ref: hits[0].ref, nth: 'the first' } : null;
    }
    if (els.every((e) => /^(submit|image)$/.test(e.type || '') && e.form)) {
      if (els.some((e) => formKey(e.form, e) !== formKey(els[0].form, els[0]))) return null;
      const forms = [...new Set(els.map((e) => e.form))], used = forms.filter(filledIn);
      if (used.length > 1) return null;
      const i = used.length ? els.findIndex((e) => e.form === used[0]) : 0;
      return { ref: hits[i].ref, nth: i ? `number ${i + 1}` : 'the first' };
    }
    return null;
  };
  // A field asked for by name or selector that the page has but does not show: its line, and
  // the shown controls that may bring it out: the one that opens the closed part it is in
  // (openChain), else, going outwards, the buttons or links whose name shares a word with the
  // field's, or that say they open something. A button that sends a form is never one.
  // `risky`: its name says it may send or change something. null when there is no such field.
  lite.hiddenField = (q) => {
    const css = /^css:/i.test(q) ? q.slice(4).trim() : null;
    let list = [];
    try { list = css ? qsa(css) : [...document.querySelectorAll('input:not([type=hidden]),textarea,select,[contenteditable=true],[role=textbox],[role=searchbox],[role=combobox]')]; } catch (e) { return null; }
    const label = (e) => clean(nameOf(e) || e.placeholder || e.title || e.name || '', 60);
    const holds = (t, w) => (' ' + nameWords(t).join(' ') + ' ').includes(' ' + nameWords(w).join(' ') + ' ');
    list = list.filter((e) => !shown(e) && (css || (nameWords(q).length && holds(label(e), q))));
    const opens = (o) => o.hasAttribute('aria-expanded') || o.hasAttribute('aria-haspopup');
    const sendsForm = (o) => o.form && o.type === 'submit' && !opens(o) && !o.hasAttribute('aria-controls');
    for (const f of list.slice(0, 5)) {
      const words = new Set(nameWords(label(f)).filter((w) => w.length > 2));
      // Tied to the closed part itself (a <summary>, or an id it names): that is the one.
      const ids = new Set();
      for (let h = f.parentElement; h; h = h.parentElement) if (h.id) ids.add(h.id);
      const chain = openChain(f).filter((o) => shown(o) && !o.disabled && !sendsForm(o));
      let ops = chain.filter((o) => o.tagName === 'SUMMARY' || [...o.attributes].some((a) => /^(aria-controls|href|data-.*)$/.test(a.name) && a.value.replace(/^#/, '').split(/\s+/).some((x) => ids.has(x)))).slice(0, 1);
      for (let h = f.parentElement, d = 0; !ops.length && h && h !== document.body && d < 8; h = h.parentElement, d++) {
        let near = [...h.querySelectorAll('button,a[href],summary,[role=button],[aria-expanded]')].slice(0, 60).filter((o) => shown(o) && !o.disabled && !sendsForm(o));
        near = near.filter((o) => !near.some((p) => p !== o && p.contains(o)));
        ops = near.filter((o) => nameWords(nameOf(o) || '').some((w) => words.has(w)));
        if (!ops.length) ops = near.filter(opens);
      }
      // Nothing says so in words: the only button beside the closed part.
      if (!ops.length && chain.length) ops = [...chain[0].parentElement.children].filter((o) => o.matches('button,[role=button],summary') && shown(o));
      if (!ops.length) continue;
      if (ops.length > 1 && sameDeed(ops.map((o) => ({ ref: refOf(o) })))) ops = ops.slice(0, 1);
      const nm = clean(nameOf(ops[0]) || '', 40);
      return { ok: true, field: `${safeRole(f)} "${label(f)}"`, open: refOf(ops[0]), openers: ops.slice(0, 8).map(lineOf),
        name: sayable(nm), risky: RISKY.test(norm(nm).toLowerCase()) };
    }
    return list.length ? { ok: true, field: `${safeRole(list[0])} "${label(list[0])}"` } : null;
  };
  // A `next:` line is run in a shell: page text goes on it only when it is plain words (no
  // $, `, quotes or backslash), and the agent's own words go in single quotes.
  const plain = (t) => /^[\p{L}\p{N}][\p{L}\p{N} .,:()'\u2019-]*$/u.test(t);
  const shq = (t) => `'${clean(t, 200).replace(/'/g, '"')}'`;
  // A control's name that may stand on a `next:` line: plain words, and this one control's.
  const sayable = (nm) => (nm.length <= 40 && plain(nm) && !/^\d+$/.test(nm) && nameHits(nm).hits.length === 1 ? nm : '');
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
      // Two fields that send the same thing to the same place (a search box drawn twice).
      const same = el.form && el.name ? [el.type, el.name, el.form.action, el.form.method].join('\n') : '';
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
      out[r] = { group, ctx: clean(ctx, 60), value: isPw ? null : val.slice(0, 2000), set: val.length > 0, same };
    }
    return { ok: true, info: out };
  };
  lite.names = (arg) => { ensureMut(); const { hits, near, hidden, loose, risky } = nameHits(arg); return { hits: hits.map((x) => ({ ref: x.ref, line: x.line, loose: !!loose })), near: near.slice(0, 8).map((x) => x.line).concat(hidden), risky: risky ? risky.word : undefined }; };

  // One action. Checks the target, records the "before" state, then acts. lite then
  // waits for the page to settle and calls lite.changes().
  // prod3 (fault D2): while lite itself types or clicks, the edit watcher (FRAME_WATCH_JS,
  // same isolated world) does not take the page's trusted input events for the owner's.
  lite.act = async (...a) => {
    ensureMut();
    if (P3) window.__liteAgentTyping = true;
    try { return await actInner(...a); } finally { window.__liteAgentTyping = false; syncFocus(); }
  };
  let lastResized = false;
  // Names a click by part of a name does not guess at (nameHits).
  const RISKY = /^(send|post|publish|submit|reply|comment|repost|retweet|quote|share|like|unlike|love|react|follow|unfollow|connect|invite|accept|ignore|decline|withdraw|message|buy|pay|order|check ?out|purchase|subscribe|unsubscribe|delete|remove|block|unblock|mute|report|save|apply|easy apply|endorse|vote|join|leave|log ?out|sign ?out|confirm|yes|ok|update|edit|upload|add|book|donate|bookmark|tip|clear|reset|turn|enable|disable|set|allow|cancel .+|close .+|undo)\b/;
  // Which actions need --confirm (signed.rs): a control whose own name, label or address plainly
  // says that it pays, buys, deletes, posts, sends, signs out or closes an account. The answer
  // is why, or null. What says nothing, or has no name, is free.
  const SAYS = /^(?:(?:yes|ok|permanently|confirm)\s+)*(?:(?:pay|buy|purchase|donate|delete|erase|publish|tweet|repost|send)\b|(?:post|reply|comment)\b(?! (?:by|of|on|code|office|options|menu|settings|details|actions|history|preview|\d))|order(?: now)?$|(?:place|submit|complete|confirm|make) (?:an? |my |your |the )?(?:order|purchase|payment)\b|remove (?:my |your |this |the )?(?:account|post|comment|message|photo|video)\b|(?:easy apply|submit (?:my |your |the )?application|apply now|apply (?:to|for) (?:this |the |a )?(?:job|role|position|vacancy|post))\b(?! filter)|(?:close|deactivate|cancel|terminate) (?:my |your |this |the )?account\b|(?:apple|google|shop|amazon) pay\b|proceed to (?:pay(?:ment)?|check ?out)\b|checkout\b|check out(?: now)?$|transfer (?:money\b|(?:[£$€¥]|gbp|usd|eur) ?\d|\d[\d.]*(?: ?(?:£|€|gbp|usd|eur|pounds?|euros?|dollars?))?$))/;
  const OUT = /\b(?:log ?(?:out|off)|sign ?out)\b/;
  // A plain link only goes somewhere, so only a name that is nothing but the act counts:
  // "Pay rises stall" and "Delete your account: how to" are links to read.
  const LINK = /^(?:log ?(?:out|off)|sign ?out|(?:pay|buy|post|send|publish)(?: it)?(?: now)?|(?:post|send) (?:a |the )?(?:comment|reply|message)|(?:delete|remove|close|deactivate) (?:my |your |this |the )?(?:account|post|comment|message)|delete|place (?:my |your )?order|easy apply|submit (?:my |your |the )?application|apply now|apply (?:to|for) (?:this |the |a )?(?:job|role|position|vacancy|post)|proceed to (?:pay(?:ment)?|check ?out)|check ?out(?: now)?|transfer (?:money|(?:[£$€¥]|gbp|usd|eur) ?\d[\d.,]*))$/;
  const PLAIN = (nm) => (OUT.test(nm) && nm.length < 60) || nm.split(/\b(?:and|then)\b|[&+,;]/).some((p) => SAYS.test(p.trim()));
  // Words of a form's address. A form that only asks for a page (get) sends nothing.
  const formSays = (form, by) => {
    if (!form || ((by && by.getAttribute('formmethod')) || form.getAttribute('method') || '').toLowerCase() !== 'post') return false;
    let path = '';
    try { path = new URL((by && by.getAttribute('formaction')) || form.getAttribute('action') || '', document.baseURI).pathname.toLowerCase(); } catch { return false; }
    if (!((by && by.hasAttribute('formaction')) || form.hasAttribute('action'))) return false;
    const seg = path.split('/').filter(Boolean);
    return seg.some((x) => /^(delete|log-?_?out|sign-?_?out)(\.\w+)?$/.test(x)) || (seg.length > 0 && seg[seg.length - 1].split(/[-_.]/).some((x) => /^(pay|buy|purchase|donate|publish|send|post|reply|comment|delete)$/.test(x)));
  };
  const wordsOn = (c) => norm(nameOf(c) || c.innerText || c.value || '').toLowerCase().replace(/^[^\p{L}\p{N}]+/u, '');
  const says = (kind, el, arg) => {
    if (!el || kind === 'hover' || kind === 'right' || kind === 'drag' || kind === 'fill') return null;
    let c = el.closest('a[href],button,summary,select,input,textarea,[contenteditable],[role=button],[role=link],[role=tab],[role=menuitem],[role=option],[role=checkbox],[role=switch],[role=radio],label') || el;
    if (c.tagName === 'LABEL' && c.control) c = c.control; // a label presses its control
    const at = (k) => (c.getAttribute && c.getAttribute(k)) || '', tag = c.tagName, role = at('role');
    const why = (w) => `"${clean(w, 40)}" says it pays, buys, deletes, posts, sends or signs out`;
    const press = (c) => {
      const tag = c.tagName, type = tag === 'INPUT' || tag === 'BUTTON' ? c.type : '';
      if (tag === 'SELECT' || isText(c) || c.isContentEditable || /^(checkbox|radio|range|file)$/.test(type) || /^(checkbox|switch|radio|option)$/.test(role)) return null;
      const nm = wordsOn(c), own = shownOther(c, nameOf(c)).toLowerCase().replace(/^[^\p{L}\p{N}]+/u, '');
      if (tag === 'SUMMARY') return LINK.test(nm) ? why(nm) : null;
      if (tag === 'A' && /^https?:/.test(c.href) && at('href')[0] !== '#' && !role && !c.hasAttribute('onclick') && ![...c.attributes].some((a) => /^data-(turbo-)?method$|^(data-)?hx-/.test(a.name))) {
        if (LINK.test(nm) || LINK.test(own)) return why(nm);
        // Its address deletes or signs out: only where somebody is signed in.
        const word = /^(delete|log-?_?out|logoff|sign-?_?out)$/i;
        if (lite.signedIn && (c.pathname.split('/').some((x) => word.test(x.split('.')[0])) || [...new URLSearchParams(c.search)].some(([k, v]) => /^(action|act|do|cmd|op)$/i.test(k) && word.test(v)))) return `the address of "${clean(nm, 40)}" deletes something or signs out`;
        return null;
      }
      // A long name is a card or a piece of text, not a button's words.
      const plain = (w) => w && w.split(' ').length <= 10 && PLAIN(w);
      if (plain(nm) || plain(own)) return why(nm);
      if (c.form && /^(submit|image)$/.test(type) && formSays(c.form, c)) return `the form "${clean(nm, 40)}" sends has an address that pays, buys, deletes, posts or sends`;
      return null;
    };
    if (kind === 'click') return press(c);
    const k = arg.split('+'), key = k.pop(), text = isText(c) || c.isContentEditable;
    if (/^space$|^ $/i.test(key)) return text ? null : press(c);
    if (!/^enter$/i.test(key) || k.some((m) => /^shift$/i.test(m))) return null;
    if (!text && tag !== 'INPUT') return press(c);
    // Enter in a field: what the field says it is for, and the button Enter presses for it.
    const nm = wordsOn(c) || norm(at('placeholder')).toLowerCase();
    if (/\b(search|find|filter)\b/.test(nm) || c.type === 'search') return null;
    if (text && /\b(message|reply|comment|tweet)\b|\bpost\b(?! ?(code|office))|^send\b/.test(nm)) return `Enter in "${clean(nm, 40)}" may post or send it`;
    if (!c.form || tag !== 'INPUT') return null;
    const b = [...c.form.elements].find((x) => /^(submit|image)$/.test(x.type || ''));
    return b ? press(b) : formSays(c.form, null) ? 'Enter here sends a form whose address pays, buys, deletes, posts or sends' : null;
  };
  const actInner = async (kind, n, arg, doc, w, fh) => {
    pendingWait = null;
    lastResized = false;
    looks.clear();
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
    // A control copied as it is listed (`click link "Search"`): the one with that name and role.
    const rn = kind === 'click' && !n && arg && /^(link|button|tab|menuitem|checkbox|radio|switch|option|textbox|searchbox|combobox|select|summary) +"?(.+?)"?$/.exec(arg);
    if (rn && !nameHits(arg).hits.length) {
      const h = nameHits(rn[2]).hits.filter((x) => { const e = byRef(x.ref); return e && safeRole(e).split(':')[0] === rn[1]; });
      if (h.length === 1) { n = h[0].ref; doc = null; byName = true; }
      else if (h.length > 1) arg = rn[2];
    }
    if (kind === 'click' && !n && arg && !/^css:/i.test(arg) && !lite.dragTo) {
      let nh = null;
      try { nh = nameHits(arg); } catch (e) { nh = null; }
      if (nh && !nh.hits.length) {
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
        const ok = m.length === 1;
        if (ok) { n = refOf(m[0]); doc = null; byName = true; asked = '(no control has that name: the one shown element with those words)'; }
        // Web test 24: several shown elements with exactly the words (accordion titles):
        // say so and list them, where the reply said only that no control has the name.
        else if (m.length > 1 && !(nh.near && nh.near.length) && !(nh.hidden && nh.hidden.length)) {
          return { ok: false, holds: true, error: `${m.length >= 9 ? 'many' : m.length} shown elements have exactly those words and none is a listed control; nothing was done`,
            next: `litectl click ${refOf(m[0])} # the first on the page; the others are below`,
            candidates: m.slice(0, 8).map((e) => `[${refOf(e)}] ${safeRole(e)} "${clean(norm(e.textContent), 60)}"`) };
        }
      }
    }
    if (kind === 'click' && !n && arg && /^css:/i.test(arg)) {
      const sel = arg.slice(4).trim();
      let list;
      try { list = qsa(sel); } catch (_) {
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
      if (!first) {
        // Web test 14: say why (a button at opacity 0 takes a person's click at its spot).
        let whyNot = '';
        try {
          const f = list[0], cs = getComputedStyle(f);
          whyNot = f.disabled ? '; the first is disabled' : cs.display === 'none' ? '; the first has display: none' : cs.visibility === 'hidden' ? '; the first has visibility: hidden'
            : (+cs.opacity === 0 || !f.checkVisibility({ opacityProperty: true })) ? '; the first is invisible (opacity 0) but takes a click at its place: litectl click css:SELECTOR-OF-WHAT-HOLDS-IT --at X,Y' : '';
        } catch (e) { /* no reason given */ }
        // `li:has-text("Oak") button` on a page whose rows are not li: say what they are.
        const ht = HASTEXT.exec(sel);
        let row = '';
        if (ht && !list.length) try { const e = qsa(ht[0])[0], b = e && (e.closest('tr,li,article,[role=row],[role=listitem]') || e.parentElement); if (b) row = b.tagName.toLowerCase(); } catch (e) { /* none */ }
        if (row) return { ok: false, error: `no shown element matches ${clean(sel, 80)}: those words are in a <${row}>, not that; nothing was clicked`, next: `litectl query ${shq(row + ht[0] + ' button')}` };
        return { ok: false, error: `no shown element matches ${clean(sel, 80)} (${list.length} on the page, none shown and enabled${whyNot}); nothing was clicked`,
          next: `litectl query ${shq(sel)}` };
      }
      n = refOf(first); doc = null; byName = true;
      asked = `(first of ${k} shown for ${clean(sel, 60)})`;
    } else if (kind === 'click' && !n && arg && OPTS.nameclick) {
      const { hits, near, hidden, loose, holds, risky, how, clash } = nameHits(arg);
      if (P4 && clash) {
        return { ok: false, holds: true, error: `the control that matches "${clean(arg, 40)}" is not clear: ${clash.why}; nothing was done`,
          next: `litectl click ${/\d+/.exec(clash.line)[0]} # only if you are sure; the others are below`, candidates: [clash.line, ...clash.others] };
      }
      if (P3 && risky) {
        return { ok: false, holds: true, error: `the only control starting with "${clean(arg, 40)}" is not an exact match and its name also says "${risky.word}"; nothing was done`,
          next: `litectl click ${/\d+/.exec(risky.line)[0]} # only if that is really the one`, candidates: [risky.line] };
      }
      // prod3 (fault C3): lite asked the frames first; the name is in a frame too.
      if (P3 && hits.length && Array.isArray(fh) && fh.length) {
        return { ok: false, holds: true, error: `${hits.length + fh.length} controls have that name (${hits.length} on the page, ${fh.length} in frames); nothing was done`,
          next: `litectl click ${hits[0].ref} # or another of the refs below`, candidates: hits.slice(0, 4).map((x) => x.line).concat(fh.slice(0, 4)) };
      }
      const one = hits.length > 1 ? sameDeed(hits) : null;
      // The name is an option of a drop-down list: a list is set by `fill`, never by a click.
      if (!hits.length) {
        const want = norm(arg).toLowerCase(), l = [...document.querySelectorAll('select')].filter((e) => shown(e) && [...e.options].some((o) => norm(o.text).toLowerCase() === want));
        if (l.length) {
          const nm = norm(nameOf(l[0])), to = l.length === 1 && /^[\p{L}\p{N}][\p{L}\p{N} ]{0,39}$/u.test(nm) && !/^\d+$/.test(nm) ? `"${nm}"` : refOf(l[0]);
          return { ok: false, holds: true, error: `"${clean(arg, 40)}" is an option of a drop-down list, which is set with: fill NAME OPTION; nothing was clicked`,
            next: `litectl fill ${to} ${shq(norm(arg))}`, candidates: l.slice(0, 8).map((e) => `[${refOf(e)}] ${safeRole(e)} "${clean(nameOf(e), 60)}"`) };
        }
      }
      if (hits.length !== 1 && !one) {
        // fix2 (gap C): `hidden:` lines name controls in a closed menu and what opens it.
        // r9u fix5: `holds` = a shown control holds the words, so litectl replies at once.
        return { ok: false, holds: holds || undefined, error: hits.length ? `${hits.length} controls ${loose ? 'match that name (symbols and case ignored)' : 'have that name'}; nothing was done` : 'no shown control has exactly that name; nothing was done',
          next: near.length && near[0].ref ? `litectl click ${near[0].ref} # or another of the refs below` : hidden.length ? 'litectl snapshot # open the menu named below first (click its ref), then click the name' : 'litectl snapshot',
          candidates: near.slice(0, 8).map((x) => x.line).concat(hidden) };
      }
      n = one ? one.ref : hits[0].ref; doc = null; byName = true;
      if (one) asked = `(${one.nth} of ${hits.length} with that name; they do the same thing)`;
      else if (P3 && loose) asked = `(asked: ${clean(arg, 40)}; not an exact match, ${how})`;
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
    let pt = null;
    if (el && kind === 'click') {
      if (lite.at) {
        // Evals 1 (`click REF|css:SEL --at X,Y`): press one point of an element that is a
        // picture to lite (a canvas, a map, an image). X,Y are pixels in the picture
        // `shot` gives (the window as it is: no scrolling here). The point must lie in
        // the named element and not be covered.
        const [x, y] = lite.at;
        const r0 = el.getBoundingClientRect();
        if (!(x >= r0.left && x <= r0.right && y >= r0.top && y <= r0.bottom)) {
          return { ok: false, error: `--at ${x},${y} is not inside [${n}]: its box in the window is ${Math.round(r0.left)},${Math.round(r0.top)} to ${Math.round(r0.right)},${Math.round(r0.bottom)}; nothing was done`, next: 'litectl shot /tmp/page.png, and give a point of that picture' };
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
    // A point on a frame of a block-listed site: the press would not reach it, so do not say it did.
    if (el && kind === 'click' && lite.listedFrames) {
      const h = pt ? (el.getRootNode().elementFromPoint ? el.getRootNode() : document).elementFromPoint(pt.x, pt.y) : null;
      const f = [h, el].find((x) => x && isFrameEl(x));
      const no = f && lite.listedFrames[frameIndex(f)];
      if (no) return { ok: false, listed: no };
    }
    let unasked = false;
    if (lite.judge) {
      const on = el || (document.activeElement && document.activeElement !== document.body ? document.activeElement : null);
      if (lite.signedIn && on && on.tagName === 'INPUT' && on.type === 'password' && kind !== 'click') return { ok: false, error: 'signed-in site: a password is typed by a person, never by a command; nothing was done', next: 'ask the person to run: litectl signin SITE' };
      const sk = lite.dragTo ? 'drag' : lite.hover ? 'hover' : lite.right ? 'right' : kind;
      let why = says(sk, on, String(arg || ''));
      // The click lands on what is at the point: a button inside the element named counts too.
      const hit = !why && kind === 'click' && pt ? (el.getRootNode().elementFromPoint ? el.getRootNode() : document).elementFromPoint(pt.x, pt.y) : null;
      if (hit && hit !== el && el.contains(hit)) why = says(sk, hit, '');
      // judge: 1 --confirm was not given, 2 it was, 3 a person has turned the asking off.
      if (why && lite.judge === 1) return { ok: false, error: why, held: true };
      unasked = !!why && lite.judge === 3;
    }
    touched.clear(); noteTouched = !!TRK;
    before = state();
    before.target = n ? `[${n}] ` : null;
    before.field = !!el && (isText(el) || /^(TEXTAREA|SELECT)$/.test(el.tagName) || el.isContentEditable);
    readyMark();
    before.kind = lite.dragTo ? 'drag' : lite.hover ? 'hover' : lite.right ? 'right' : kind;
    // Speed round: one walk over the page's text and accessible labels.
    const vl = [];
    const bl = visLines(vl);
    actText = norm(bl.join(' ') + (vl.length ? ' ' + vl.join(' ') : ''));
    replyText = null;
    const beforeLines = bl.join('\n');
    memoDrop();
    let r = { ok: true };
    if (unasked) r.unasked = true;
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
          next: 'litectl mode full # then try again' };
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
      if (!d.el) { before = null; if (TRK) removeEventListener('submit', onSubmit); return { ok: false, error: `drag: ${d.why}; nothing was moved`, next: 'litectl drag css:#source css:#target # with your own; litectl snapshot --ids lists ids' }; }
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
              const m = /^"((?:[^"\\]|\\.)*)"$/.exec(c.content || '');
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
        if (!isFinite(v)) { before = null; return { ok: false, error: `[${n}] is a slider: it takes a number`, next: `litectl fill ${n} ${parseFloat(el.min) || 0}` }; }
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
              next: (plain(clean(part[0].text, 200)) ? `litectl fill ${n} "${clean(part[0].text, 200)}" # or another option below, its whole text` : `litectl query 'option' # fill takes the whole text of one of the options below`), candidates: part.slice(0, 8).map((x) => clean(x.text, 60)) };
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
          const isPw = el.tagName === 'INPUT' && (el.type || '').toLowerCase() === 'password';
          return {
            ok: false,
            error: isPw
              ? `[${n}] is read-only (password, not shown); nothing was typed`
              : `[${n}] is read-only (it holds "${clean(el.value || '', 60)}"); nothing was typed`
          };
        }
        const tr = await typeInto(el, String(arg));
        if (tr && tr.ok === false) { before = null; return tr; }
        // lite's own fill keeps the tab awake like a user's typing. prod3 (fault D2): it is
        // marked as the agent's edit, not the owner's: `look` may then load the next page
        // in this tab, and the budget may put it to sleep once hidden.
        post(P3 ? { t: 'edited', agent: true } : { t: 'edited' });
        r.did = el.type === 'password' ? `filled [${n}] (password, not shown)` : `filled [${n}]`;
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
            return { ok: false, error: `slider [${n}] stands at ${now()} and did not move by arrow keys`, next: `litectl press ArrowRight ${n} # then read its value; or click a point on its track: click ${n} --at X,Y` };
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
      const tgt = el || document.activeElement || document.body;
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
    ensureMut();
    if (!before) return {};
    replyText = waitText();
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
    if (tplus.length <= 40) {
      for (let i = tplus.length - 1; i >= 0; i--) if (madeOf(tplus[i], b.text)) tplus.splice(i, 1);
    }
    let tminus = [...b.text].filter((t) => !a.text.has(t));
    // ...and a "new" line that is a piece of a line that went (the line was split).
    if (tplus.length <= 40 && tminus.length <= 40) {
      for (let i = tplus.length - 1; i >= 0; i--) if (tplus[i].length >= 2 && tminus.some((g) => g.length > tplus[i].length && g.includes(tplus[i]))) tplus.splice(i, 1);
    }
    if (tminus.length <= 40) tminus = tminus.filter((l) => !madeOf(l, a.text));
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
    let repeated = false;
    // A choice in a list and the link inside it are one thing: the inner one is given.
    const nameIn = (l) => (/"(.*?)"(?: |$)/.exec(l) || [])[1];
    for (let i = added.length - 2; i >= 0; i--) if (/^\[\d+\] (option|menuitem|listitem|treeitem) /.test(added[i]) && nameIn(added[i]) && nameIn(added[i]) === nameIn(added[i + 1])) added.splice(i, 1);
    // Text that only repeats the new controls' names, or a drop-down's options, says nothing more.
    if (added.length && tplus.length && tplus.length <= 200) {
      const names = added.map(nameIn).filter(Boolean).sort((x, y) => y.length - x.length), opts = new Set();
      for (const l of added) { const e = byRef(+(/^\[(\d+)\]/.exec(l) || [])[1]); if (e && e.tagName === 'SELECT') for (const o of e.options) opts.add(clean(o.text, 160)); }
      const said = (t) => { if (opts.has(t) || (t.length > 2 && names.some((m) => m.includes(t)))) return true; let r = t; for (const m of names) r = r.split(m).join(' '); for (const o of opts) r = r.split(o).join(' '); return !r.trim(); };
      const only = tplus.filter((t) => !said(t)); repeated = only.length < tplus.length; tplus.length = 0; tplus.push(...only);
    }
    if (added.length) out.new = cut(added, 10);
    if (removed.length) out.gone = removed.length > 20 ? `${removed.length} refs` : removed;
    if (redrawn) out.redrawn = `${redrawn} controls have new refs (same names): act by name`;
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
    if (tplus.length) out.text_new = cut(tplus, 8);
    // What went is news only when nothing came in its place.
    if (tminus.length && !tplus.length && !added.length) out.text_gone = cut(tminus, 5);
    // r9u fix6: the same lines in a new order (a sorted table) are a change too: say so
    // and give the first lines from where the order differs.
    if (!repeated && !tplus.length && !tminus.length && a.order && b.order && a.order.join('\n') !== b.order.join('\n')) {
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
    if (!out.text_new && !out.new && !out.url && !out.opened_text && !out.redrawn) {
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
    return out;
  };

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
    ensureMut();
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
          // The block list, checked in this very document (signed.rs).
          const no = o.listed && window.__liteListed(o.listed);
          if (no) return { ok: false, listed: no };
          L.listedFrames = o.listedFrames || null;
          L.at = o.at || null; L.hover = !!o.hover; L.dragTo = o.dragTo || null; L.right = !!o.right; L.dbl = !!o.dbl; L.hold = o.hold || 0; L.judge = o.judge || 0; L.signedIn = !!o.signed;
          const r = await L.act(q.kind, q.n, q.arg, null, q.w || null);
          if (!r || r.ok !== true) return r;
          if (q.w) r.waited = await L.waited();
          else await L.calm(q.quiet || 150, 3000);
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
