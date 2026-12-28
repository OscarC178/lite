(() => {
  // See stills.rs. `known`: addresses of pictures too large to play by themselves. `held`: the
  // <img> elements that show a still now, with what is needed to undo it.
  if (window.__liteStills) return; window.__liteStills = true;
  const ask = (q) => webkit.messageHandlers.litestill.postMessage(String(q));
  const known = new Set(), held = new Map(), stills = new Map();
  let n = 0, timer = 0;
  const bare = (u) => String(u || '').split('#')[0];

  // The first frame with a play mark on it, as an address this document can show.
  const still = (u) => {
    if (!stills.has(u)) stills.set(u, ask(u).then(async (d) => {
      if (!d) return null;
      const i = new Image(); i.src = d; await i.decode();
      const c = document.createElement('canvas'); c.width = i.naturalWidth; c.height = i.naturalHeight;
      const x = c.getContext('2d'), r = Math.min(c.width, c.height) / 9;
      x.drawImage(i, 0, 0); x.translate(c.width / 2, c.height / 2);
      x.fillStyle = 'rgba(0,0,0,.6)'; x.beginPath(); x.arc(0, 0, r, 0, 7); x.fill();
      x.fillStyle = '#fff'; x.beginPath(); x.moveTo(-r * .32, -r * .5); x.lineTo(r * .55, 0); x.lineTo(-r * .32, r * .5); x.fill();
      return c.toDataURL('image/png');
    }).catch(() => null));
    return stills.get(u);
  };

  const undo = (el) => { const h = held.get(el); held.delete(el); if (h) for (const [p, v, w] of h.old) v ? el.style.setProperty(p, v, w) : el.style.removeProperty(p); };
  const set = (el, h, p, v) => { h.old.push([p, el.style.getPropertyValue(p), el.style.getPropertyPriority(p)]); el.style.setProperty(p, v, 'important'); };
  const hold = async (el, u, prop) => {
    const h = { u, old: [] }; held.set(el, h);
    const d = await still(u);
    if (d && held.get(el) === h) { h.prop = prop; set(el, h, prop, `url("${d}")`); }
  };

  const look = (root) => {
    for (const el of root.querySelectorAll('*')) {
      if (el.shadowRoot) look(el.shadowRoot);
      if (el.localName === 'img') {
        const u = bare(el.currentSrc || el.src), h = held.get(el);
        if (h && h.u !== u) undo(el);
        if (!held.has(el) && known.has(u)) hold(el, u, 'content');
      } else if (!held.has(el)) {
        const b = getComputedStyle(el).backgroundImage;
        if (b.startsWith('url("')) { const u = bare(b.slice(5, b.indexOf('")'))); if (known.has(u)) hold(el, u, 'background-image'); }
      }
    }
  };
  // Pages change: a list may show the picture again in a new element. Only in a document that
  // has loaded one of these pictures.
  const again = () => { if (document.visibilityState === 'visible') look(document); };

  addEventListener('click', (e) => {
    if (!e.isTrusted || !held.size) return;
    const el = document.elementsFromPoint(e.clientX, e.clientY).flatMap((x) => x.shadowRoot ? [x, ...x.shadowRoot.elementsFromPoint(e.clientX, e.clientY)] : [x]).find((x) => held.has(x));
    if (!el || held.get(el).asked || !held.get(el).prop) return;
    e.preventDefault(); e.stopImmediatePropagation();
    const h = held.get(el); h.asked = true;
    ask('play ' + h.u).then((d) => { if (d && held.get(el) === h) el.style.setProperty(h.prop, `url("${d}")`, 'important'); else h.asked = false; });
  }, true);

  // A site's own rules may not allow the still: then the picture stays as WebKit shows it (one
  // frame, no mark), and clicks are the page's.
  document.addEventListener('securitypolicyviolation', (e) => { if (e.blockedURI === 'data' && e.effectiveDirective === 'img-src') for (const [el, h] of [...held]) { undo(el); h.prop = 0; held.set(el, h); } });

  const here = () => { const p = performance.getEntriesByType('resource'); return p.length >= 250 || p.some((r) => known.has(bare(r.name))) || [...document.images].some((i) => known.has(bare(i.currentSrc || i.src))); };
  (async () => {
    for (;;) {
      let v; try { v = JSON.parse(await ask(n)); } catch (_) { return; }
      n = v.n; known.clear(); v.urls.forEach((u) => known.add(u));
      if (!timer) {
        // A page that has it now, or gets it in the next moments or later.
        const go = () => { if (!timer && here()) { again(); timer = setInterval(again, 500); } };
        go(); if (!timer) { addEventListener('load', go, true); }
      } else again();
    }
  })();
})();
