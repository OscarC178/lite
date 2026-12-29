(function () {
  'use strict';
  if (window.__lite1pInstalled) return;
  window.__lite1pInstalled = true;
  // Top frame only (also how Lite injects it): answers and fills go to the main frame
  // and logins are matched to the tab's address, never to an embedded frame's.
  if (window.top !== window) return;

  // Only run on HTTPS pages or local loopback test servers.
  const proto = location.protocol;
  const host = (location.hostname || '').toLowerCase();
  const isLocal = host === 'localhost' || host === '127.0.0.1' || host === '[::1]';
  if (proto !== 'https:' && !(proto === 'http:' && isLocal)) return;

  const MAX_ITEMS = 8;
  const BADGE_SIZE = 24;
  const KEY_SVG = '<svg viewBox="0 0 24 24" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="7.5" cy="15.5" r="4.5"></circle><path d="m10.85 12.15 8.65-8.65"></path><path d="m16 7 3 3"></path><path d="m14 9 2 2"></path></svg>';
  const LOCK_SVG = '<svg viewBox="0 0 24 24" width="12" height="12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="11" width="16" height="10" rx="2"></rect><path d="M8 11V7a4 4 0 0 1 8 0v4"></path></svg>';

  let activeEl = null;
  let open = false;
  let loading = false;
  let reqCounter = 0;
  let currentReqId = 0;
  let items = [];
  let errorText = '';
  let selIdx = 0;
  let fillPending = false;
  let statusText = '';
  let badgeHost = null;
  let badgeBtn = null;
  let popHost = null;
  let popRoot = null;
  let popCard = null;
  let lastQueryAt = 0;

  function postLite(msg) {
    try {
      if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.lite) {
        window.webkit.messageHandlers.lite.postMessage(JSON.stringify(msg));
        return true;
      }
    } catch (_) {}
    return false;
  }

  function isVisibleInput(el) {
    if (!el || el.nodeType !== 1 || el.tagName !== 'INPUT') return false;
    if (el.disabled || el.readOnly) return false;
    const r = el.getBoundingClientRect();
    if (r.width < 40 || r.height < 16) return false;
    const st = getComputedStyle(el);
    if (st.visibility === 'hidden' || st.display === 'none' || Number(st.opacity) === 0) return false;
    return true;
  }

  function isLoginInput(el) {
    if (!isVisibleInput(el)) return false;
    const t = (el.type || 'text').toLowerCase();
    const excludeTypes = new Set([
      'search', 'hidden', 'checkbox', 'radio', 'submit', 'button',
      'reset', 'image', 'file', 'date', 'datetime-local', 'month',
      'week', 'time', 'number', 'range', 'color', 'url', 'tel'
    ]);
    if (excludeTypes.has(t)) return false;
    const role = (el.getAttribute('role') || '').toLowerCase();
    if (role === 'searchbox' || role === 'combobox') return false;

    const ac = (el.autocomplete || '').toLowerCase();
    const meta = [
      el.name || '',
      el.id || '',
      el.placeholder || '',
      el.getAttribute('aria-label') || '',
      el.getAttribute('data-testid') || ''
    ].join(' ').toLowerCase();

    if (t === 'password') return true;
    if (/(^|\s)(search|filter|query|find)(\s|$)/.test(meta) && !/email|user|login|pass/.test(meta)) {
      return false;
    }
    if (t === 'email') return true;
    if (/\b(username|email|current-password|new-password|one-time-code)\b/.test(ac)) return true;
    if (/\b(user(name)?|e-?mail|login|account|identifier|signin|sign-in|log-in)\b|identifierid|login_field/.test(meta)) {
      return true;
    }
    if (t === 'text' && el.form) {
      const hasPw = el.form.querySelector('input[type="password"]');
      if (hasPw && isVisibleInput(hasPw)) return true;
    }
    return false;
  }

  function ensureShadowUI() {
    if (!badgeHost) {
      badgeHost = document.createElement('div');
      badgeHost.id = 'lite-1p-badge';
      badgeHost.setAttribute('data-lite', '1p');
      badgeHost.setAttribute('aria-hidden', 'true');
      badgeHost.style.cssText = 'all:initial !important;position:fixed !important;z-index:2147483646 !important;pointer-events:none !important;top:0 !important;left:0 !important;right:auto !important;bottom:auto !important;margin:0 !important;padding:0 !important;border:0 !important;width:auto !important;height:auto !important;max-width:none !important;max-height:none !important;transform:none !important;overflow:visible !important;display:none !important;';
      const br = badgeHost.attachShadow({ mode: 'closed' });
      const bst = document.createElement('style');
      bst.textContent = `
        button {
          all: initial;
          width: ${BADGE_SIZE}px;
          height: ${BADGE_SIZE}px;
          border-radius: 6px;
          background: #ffffff;
          color: #111111;
          border: 1px solid rgba(0, 0, 0, 0.14);
          box-shadow: 0 1px 4px rgba(0, 0, 0, 0.08);
          display: inline-flex;
          align-items: center;
          justify-content: center;
          cursor: pointer;
          pointer-events: auto;
          transition: background-color 110ms ease, border-color 110ms ease;
        }
        button:hover { background: #f0f0f3; border-color: rgba(0, 0, 0, 0.28); }
      `;
      badgeBtn = document.createElement('button');
      badgeBtn.type = 'button';
      badgeBtn.title = 'Autofill with 1Password';
      badgeBtn.innerHTML = KEY_SVG;
      badgeBtn.addEventListener('mousedown', (e) => {
        e.preventDefault();
        e.stopPropagation();
        if (!activeEl) return;
        if (open) {
          closeDropdown();
        } else {
          openForInput(activeEl, true);
        }
      });
      br.append(bst, badgeBtn);
      (document.documentElement || document.body).appendChild(badgeHost);
    }

    if (!popHost) {
      popHost = document.createElement('div');
      popHost.id = 'lite-1p-host';
      popHost.setAttribute('data-lite', '1p');
      popHost.setAttribute('data-state', 'closed');
      popHost.setAttribute('data-count', '0');
      popHost.style.cssText = 'all:initial !important;position:fixed !important;z-index:2147483647 !important;top:0 !important;left:0 !important;right:auto !important;bottom:auto !important;margin:0 !important;padding:0 !important;border:0 !important;width:auto !important;height:auto !important;max-width:none !important;max-height:none !important;transform:none !important;overflow:visible !important;display:none !important;pointer-events:auto !important;';
      popRoot = popHost.attachShadow({ mode: 'closed' });
      const st = document.createElement('style');
      st.textContent = `
        :host { all: initial; }
        .card {
          font-family: "Adwaita Sans", -apple-system, "SF Pro Text", "Noto Sans", system-ui, sans-serif;
          font-size: 13.5px;
          line-height: 1.35;
          color: #1c1c1e;
          background: #ffffff;
          border: 1px solid rgba(0, 0, 0, 0.13);
          border-radius: 12px;
          box-shadow: 0 12px 32px rgba(0, 0, 0, 0.14), 0 2px 6px rgba(0, 0, 0, 0.05);
          overflow: hidden;
          min-width: 0;
          max-width: calc(100vw - 16px);
          box-sizing: border-box;
        }
        .head {
          display: flex;
          align-items: center;
          justify-content: space-between;
          gap: 8px;
          padding: 8px 11px;
          background: #f5f5f7;
          border-bottom: 1px solid rgba(0, 0, 0, 0.08);
          font-size: 11.5px;
          font-weight: 600;
          color: #52525b;
          letter-spacing: 0.01em;
        }
        .head-l { display: inline-flex; align-items: center; gap: 6px; color: #111111; flex-shrink: 0; }
        .host-lbl { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; text-align: right; }
        .list { max-height: 240px; overflow-y: auto; padding: 4px; }
        .row {
          all: initial;
          box-sizing: border-box;
          display: flex;
          align-items: center;
          gap: 10px;
          width: 100%;
          padding: 8px 9px;
          border-radius: 8px;
          cursor: pointer;
          font-family: inherit;
          color: #1c1c1e;
          text-align: left;
          transition: background-color 90ms ease;
        }
        .row:hover, .row.sel { background: #f0f0f3; }
        .ico {
          width: 26px;
          height: 26px;
          border-radius: 7px;
          background: #f5f5f7;
          border: 1px solid rgba(0, 0, 0, 0.08);
          color: #111111;
          display: inline-flex;
          align-items: center;
          justify-content: center;
          flex-shrink: 0;
        }
        .txt { min-width: 0; flex: 1; }
        .title {
          font-size: 13px;
          font-weight: 600;
          color: #111111;
          white-space: nowrap;
          overflow: hidden;
          text-overflow: ellipsis;
        }
        .sub {
          font-size: 11.5px;
          color: #6e6e73;
          white-space: nowrap;
          overflow: hidden;
          text-overflow: ellipsis;
        }
        .vault {
          font-size: 10.5px;
          font-weight: 500;
          color: #52525b;
          background: #f0f0f3;
          border: 1px solid rgba(0, 0, 0, 0.08);
          border-radius: 5px;
          padding: 2px 6px;
          flex-shrink: 0;
          max-width: 96px;
          white-space: nowrap;
          overflow: hidden;
          text-overflow: ellipsis;
        }
        .msg {
          padding: 11px 12px;
          font-size: 12.5px;
          color: #52525b;
        }
        .msg.err { color: #991b1b; }
        .foot {
          display: flex;
          align-items: center;
          justify-content: space-between;
          gap: 8px;
          padding: 6px 10px;
          border-top: 1px solid rgba(0, 0, 0, 0.08);
          background: #fafafa;
          font-size: 11px;
          color: #6e6e73;
        }
        .all-btn {
          all: initial;
          font-family: inherit;
          font-size: 11.5px;
          font-weight: 600;
          color: #111111;
          cursor: pointer;
          padding: 2px 6px;
          border-radius: 5px;
        }
        .all-btn:hover { background: #e8e8ed; }
      `;
      popCard = document.createElement('div');
      popCard.className = 'card';
      popRoot.append(st, popCard);
      (document.documentElement || document.body).appendChild(popHost);
    }
  }

  function setHostShow(el, show) {
    el.style.setProperty('display', show ? 'block' : 'none', 'important');
  }

  function setHostPos(el, top, left) {
    el.style.setProperty('top', top + 'px', 'important');
    el.style.setProperty('left', left + 'px', 'important');
  }

  function viewportBounds() {
    const rootEl = document.compatMode === 'CSS1Compat' ? document.documentElement : null;
    const ws = [window.innerWidth, rootEl ? rootEl.clientWidth : 0, window.visualViewport ? window.visualViewport.width : 0].filter((n) => n > 0);
    const hs = [window.innerHeight, rootEl ? rootEl.clientHeight : 0, window.visualViewport ? window.visualViewport.height : 0].filter((n) => n > 0);
    const vw = ws.length ? Math.floor(Math.min.apply(null, ws)) : 1024;
    const vh = hs.length ? Math.floor(Math.min.apply(null, hs)) : 768;
    const vx = window.visualViewport && window.visualViewport.offsetLeft > 0 ? Math.floor(window.visualViewport.offsetLeft) : 0;
    const vy = window.visualViewport && window.visualViewport.offsetTop > 0 ? Math.floor(window.visualViewport.offsetTop) : 0;
    return { vw, vh, vx, vy, vr: vx + vw, vb: vy + vh };
  }

  function positionUI() {
    if (!activeEl || !isVisibleInput(activeEl)) {
      if (badgeHost) setHostShow(badgeHost, false);
      if (popHost && open) closeDropdown();
      return;
    }
    ensureShadowUI();
    const { vw, vh, vx, vy, vr, vb } = viewportBounds();
    const r = activeEl.getBoundingClientRect();
    const inViewport = r.bottom > vy && r.top < vb && r.right > vx && r.left < vr;
    if (!inViewport) {
      setHostShow(badgeHost, false);
      setHostShow(popHost, false);
      return;
    }

    const bTop = Math.round(Math.max(vy + 4, Math.min(Math.max(vy + 4, vb - BADGE_SIZE - 4), r.top + (r.height - BADGE_SIZE) / 2)));
    const bLeft = Math.round(Math.max(vx + 4, Math.min(Math.max(vx + 4, vr - BADGE_SIZE - 4), Math.max(r.left + 4, r.right - BADGE_SIZE - 8))));
    setHostPos(badgeHost, bTop, bLeft);
    setHostShow(badgeHost, true);

    if (!open) {
      setHostShow(popHost, false);
      return;
    }
    const maxW = Math.max(160, vw - 16);
    const width = Math.min(380, maxW, Math.max(Math.min(280, maxW), Math.round(r.width)));
    popCard.style.width = width + 'px';
    popCard.style.maxWidth = maxW + 'px';
    setHostShow(popHost, true);
    setHostPos(popHost, vy, vx + 8);
    const measured = popCard.getBoundingClientRect();
    const cardW = Math.min(maxW, Math.ceil(measured.width || width));
    const cardH = Math.ceil(measured.height || 140);
    const spaceBelow = vb - r.bottom - 8;
    const spaceAbove = r.top - vy - 8;
    const rawTop = spaceBelow >= cardH || spaceBelow >= spaceAbove
      ? Math.round(r.bottom + 6)
      : Math.round(r.top - cardH - 6);
    const top = Math.round(Math.max(vy + 8, Math.min(Math.max(vy + 8, vb - cardH - 8), rawTop)));
    let left = Math.round(Math.max(vx + 8, Math.min(vr - cardW - 8, r.left)));
    setHostPos(popHost, top, left);
    // Post-layout self-correction in case page zoom, scrollbars or borders shift the rendered card.
    const after = popCard.getBoundingClientRect();
    if (after.right > vr - 8) {
      left = Math.round(Math.max(vx + 8, left - Math.ceil(after.right - (vr - 8))));
      setHostPos(popHost, top, left);
    }
    const after2 = popCard.getBoundingClientRect();
    if (after2.left < vx + 8) {
      left = Math.round(left + Math.ceil((vx + 8) - after2.left));
      setHostPos(popHost, top, left);
    }
  }

  function renderDropdown() {
    ensureShadowUI();
    popHost.setAttribute('data-state', open ? 'open' : 'closed');
    popHost.setAttribute('data-count', String(items.length));
    popCard.innerHTML = '';

    const head = document.createElement('div');
    head.className = 'head';
    const hl = document.createElement('span');
    hl.className = 'head-l';
    hl.innerHTML = LOCK_SVG + '<span>1Password</span>';
    const hr = document.createElement('span');
    hr.className = 'host-lbl';
    hr.textContent = host;
    head.append(hl, hr);
    popCard.appendChild(head);

    if (fillPending || statusText) {
      const m = document.createElement('div');
      m.className = 'msg';
      m.textContent = statusText || 'Filling from 1Password…';
      popCard.appendChild(m);
    } else if (loading) {
      const m = document.createElement('div');
      m.className = 'msg';
      m.textContent = 'Connecting to 1Password…';
      popCard.appendChild(m);
    } else if (errorText) {
      const m = document.createElement('div');
      m.className = 'msg err';
      m.textContent = errorText;
      popCard.appendChild(m);
    } else if (!items.length) {
      const m = document.createElement('div');
      m.className = 'msg';
      m.textContent = 'No saved logins match ' + host + '.';
      popCard.appendChild(m);
    } else {
      const list = document.createElement('div');
      list.className = 'list';
      items.slice(0, MAX_ITEMS).forEach((it, idx) => {
        const row = document.createElement('button');
        row.type = 'button';
        row.className = 'row' + (idx === selIdx ? ' sel' : '');
        row.setAttribute('data-op-idx', String(idx));
        const ico = document.createElement('span');
        ico.className = 'ico';
        ico.innerHTML = KEY_SVG;
        const txt = document.createElement('span');
        txt.className = 'txt';
        const title = document.createElement('div');
        title.className = 'title';
        title.textContent = it.title || host;
        txt.appendChild(title);
        if (it.subtitle) {
          const sub = document.createElement('div');
          sub.className = 'sub';
          sub.textContent = it.subtitle;
          txt.appendChild(sub);
        }
        row.append(ico, txt);
        if (it.vault) {
          const v = document.createElement('span');
          v.className = 'vault';
          v.textContent = it.vault;
          row.appendChild(v);
        }
        row.addEventListener('mousedown', (e) => {
          e.preventDefault();
          e.stopPropagation();
          triggerFill(it);
        });
        row.addEventListener('mouseenter', () => {
          selIdx = idx;
          Array.from(list.children).forEach((c, ci) => c.classList.toggle('sel', ci === idx));
        });
        list.appendChild(row);
      });
      popCard.appendChild(list);
    }

    const foot = document.createElement('div');
    foot.className = 'foot';
    const allBtn = document.createElement('button');
    allBtn.type = 'button';
    allBtn.className = 'all-btn';
    allBtn.textContent = 'All logins…';
    allBtn.addEventListener('mousedown', (e) => {
      e.preventDefault();
      e.stopPropagation();
      closeDropdown();
      postLite({ t: 'op_open_menu' });
    });
    const note = document.createElement('span');
    note.textContent = 'No passwords saved locally';
    foot.append(allBtn, note);
    popCard.appendChild(foot);

    positionUI();
  }

  function triggerFill(it) {
    if (!it || fillPending) return;
    fillPending = true;
    statusText = 'Filling ' + (it.title || 'login') + '…';
    currentReqId = ++reqCounter;
    renderDropdown();
    postLite({
      t: 'op_fill',
      reqId: currentReqId,
      id: it.id,
      vault: it.vault || ''
    });
  }

  function closeDropdown() {
    // A dismissal also drops any answer still on its way: without a new request id a
    // late op_query reply would pass the id check in show() and reopen the picker.
    currentReqId = ++reqCounter;
    open = false;
    loading = false;
    fillPending = false;
    statusText = '';
    if (popHost) {
      popHost.setAttribute('data-state', 'closed');
      setHostShow(popHost, false);
    }
  }

  function openForInput(el, forceQuery, passiveWarmOnly) {
    activeEl = el;
    window.__lite1pActiveInput = el;
    selIdx = 0;
    fillPending = false;
    statusText = '';
    errorText = '';
    const now = Date.now();
    // Avoid stacking duplicate op calls while one is already in flight.
    if (!forceQuery && loading && now - lastQueryAt < 5000) {
      open = !passiveWarmOnly;
      renderDropdown();
      return;
    }
    if (passiveWarmOnly) {
      // Passive page autofocus: show the subtle key badge, and open ONLY if cache is already warm.
      open = false;
      currentReqId = ++reqCounter;
      positionUI();
      postLite({ t: 'op_query', reqId: currentReqId, host, warmOnly: true });
      return;
    }
    open = true;
    if (forceQuery || !items.length || now - lastQueryAt > 15000) {
      loading = true;
      currentReqId = ++reqCounter;
      lastQueryAt = now;
      renderDropdown();
      postLite({ t: 'op_query', reqId: currentReqId, host });
    } else {
      loading = false;
      renderDropdown();
    }
  }

  // Expose isolated-world callbacks for Lite's Rust handler.
  // Never exposed in the page's main JavaScript world.
  window.__lite1p = {
    show(reqId, payload) {
      if (reqId !== currentReqId) return;
      if (payload && payload.warmMiss) {
        loading = false;
        open = false;
        positionUI();
        return;
      }
      if (!open && payload && Array.isArray(payload.items) && payload.items.length && activeEl) {
        // Warm cache hit from passive autofocus: open smoothly without prompting 1Password!
        open = true;
      }
      if (!open) return;
      loading = false;
      fillPending = false;
      statusText = '';
      errorText = (payload && payload.error) ? String(payload.error) : '';
      items = (payload && Array.isArray(payload.items)) ? payload.items : [];
      selIdx = 0;
      renderDropdown();
    },
    filled(reqId, ok, errMsg) {
      if (reqId !== currentReqId) return;
      fillPending = false;
      if (ok) {
        statusText = '';
        closeDropdown();
      } else {
        errorText = errMsg ? String(errMsg) : 'Could not autofill this login.';
        statusText = '';
        renderDropdown();
      }
    },
    state() {
      return {
        open,
        count: items.length,
        loading,
        error: errorText,
        activeId: activeEl ? (activeEl.id || activeEl.name || activeEl.type || '') : '',
        badgeVisible: !!(badgeHost && badgeHost.style.display !== 'none'),
        rect: popCard && open ? popCard.getBoundingClientRect().toJSON() : null
      };
    },
    clickItem(idx) {
      const it = items[idx || 0];
      if (!it) return false;
      triggerFill(it);
      return true;
    },
    close: closeDropdown
  };

  // The element an event really started on. For an input inside an open shadow root a
  // document-level listener sees the shadow host as e.target; composedPath()[0] is the input.
  function deepTarget(e) {
    const path = typeof e.composedPath === 'function' ? e.composedPath() : null;
    return (path && path.length && path[0] && path[0].nodeType === 1) ? path[0] : e.target;
  }
  // The focused element, followed down through open shadow roots.
  function deepActive() {
    let el = document.activeElement;
    while (el && el.shadowRoot && el.shadowRoot.activeElement) el = el.shadowRoot.activeElement;
    return el;
  }

  document.addEventListener('focusin', (e) => {
    const el = e.target;
    const inp = deepTarget(e);
    if (isLoginInput(inp)) {
      openForInput(inp, false);
    } else if (isLoginInput(el)) {
      openForInput(el, false);
    } else if (popHost && !popHost.contains(el) && el !== badgeHost) {
      closeDropdown();
    }
  }, true);

  document.addEventListener('mousedown', (e) => {
    const el = e.target;
    if (popHost && (el === popHost || popHost.contains(el))) return;
    if (badgeHost && (el === badgeHost || badgeHost.contains(el))) return;
    const inp = deepTarget(e);
    if (isLoginInput(inp)) {
      // Allow clicking an already-focused login field to reopen the dropdown.
      if (!open || activeEl !== inp) {
        openForInput(inp, false);
      }
    } else if (open) {
      closeDropdown();
    }
  }, true);

  document.addEventListener('keydown', (e) => {
    if (!open) return;
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      closeDropdown();
    } else if (e.key === 'ArrowDown' && items.length) {
      e.preventDefault();
      selIdx = (selIdx + 1) % Math.min(MAX_ITEMS, items.length);
      renderDropdown();
    } else if (e.key === 'ArrowUp' && items.length) {
      e.preventDefault();
      const n = Math.min(MAX_ITEMS, items.length);
      selIdx = (selIdx - 1 + n) % n;
      renderDropdown();
    } else if (e.key === 'Enter' && e.isTrusted && items.length && !e.shiftKey && !e.ctrlKey && !e.metaKey) {
      // isTrusted: only a key the person pressed may ask for a fill. A page script can
      // dispatch its own Enter keydown; that one must never release credentials.
      // Let Enter submit the form if the user already filled the field; only trigger
      // autofill when the user navigated down or the active field is empty.
      if (activeEl && !activeEl.value) {
        e.preventDefault();
        triggerFill(items[selIdx]);
      }
    }
  }, true);

  window.addEventListener('scroll', positionUI, true);
  window.addEventListener('resize', positionUI, true);
  if (window.visualViewport) {
    window.visualViewport.addEventListener('resize', positionUI);
    window.visualViewport.addEventListener('scroll', positionUI);
  }

  // If the page auto-focused a login input before our script ran, attach the subtle key badge
  // and open ONLY if 1Password metadata cache is already warm (never ambush with a prompt).
  const focusedAtStart = deepActive();
  if (focusedAtStart && isLoginInput(focusedAtStart)) {
    openForInput(focusedAtStart, false, true);
  }
})();
