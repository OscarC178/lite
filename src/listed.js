((list) => {
  // The block-list entry this document falls under, or null: its own address, or that of any
  // page it sits inside (a blank frame has no address of its own). list: [[site, part], ...].
  // Run in the document that is about to be acted on, just before the act (signed.rs).
  const hit = (host, path) => {
    host = host.toLowerCase().replace(/\.$/, '');
    let p = path;
    if (p !== null) {
      // As norm_path in signed.rs: both forms, with `..` resolved and left in.
      p = p.replace(/(?:%[0-9a-f]{2})+/gi, (m) => new TextDecoder().decode(Uint8Array.from(m.slice(1).split('%'), (x) => parseInt(x, 16))));
      const segs = p.replace(/\\/g, '/').toLowerCase().split('/').map((s) => s.split(';')[0]).filter((s) => s && s !== '.'), up = [];
      for (const s of segs) if (s === '..') up.pop(); else up.push(s);
      p = [up.join('/'), segs.join('/')];
    }
    const e = list.find(([site, part]) => (host === site || host.endsWith('.' + site)) && (!part || (p !== null && p.some((x) => x === part || x.startsWith(part + '/')))));
    return e ? e[0] + (e[1] ? '/' + e[1] : '') : null;
  };
  const outer = location.ancestorOrigins;
  for (let w = window, i = -1; ; w = w.parent, i++) {
    let l = null, h = null;
    try { l = w.location; void l.href; } catch (_) { l = null; }
    if (l) { if (/^https?:$/.test(l.protocol)) h = hit(l.hostname, l.pathname); }
    // Another site's page around this one: only its site can be seen (lite knows its path).
    else if (i >= 0 && outer && outer[i]) { try { h = hit(new URL(outer[i]).hostname, null); } catch (_) {} }
    if (h) return h;
    if (w === w.top) return null;
  }
})
