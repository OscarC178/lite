//! Distraction-free Reader Mode (#25, Ctrl+Alt+R).
//!
//! Runs completely inside lite's isolated script world (`crate::tabs::WORLD`) so hostile
//! page scripts cannot interfere with or read the overlay's controls. Removes scripts,
//! ads, navigation chrome, iframes, forms, and inline event handlers before mounting.

/// JavaScript snippet executed in the isolated world to toggle Reader Mode on or off.
/// Returns `"on"` when opened, `"off"` when closed, or `"empty"` if no readable text is found.
pub fn toggle_js() -> &'static str {
    READER_JS
}

const READER_JS: &str = r#"(function(){
  'use strict';
  const OVERLAY_ID = 'lite-reader-overlay';
  const existing = document.getElementById(OVERLAY_ID);
  if (existing) {
    existing.remove();
    document.documentElement.style.overflow = existing.dataset.prevOverflow || '';
    if (window.__liteReaderEsc) {
      document.removeEventListener('keydown', window.__liteReaderEsc, true);
      window.__liteReaderEsc = null;
    }
    return 'off';
  }

  // Pick the most likely article container.
  function pickRoot() {
    const direct = document.querySelector('article, [itemprop="articleBody"], main article');
    if (direct && (direct.innerText || '').trim().length > 220) return direct;
    const mains = document.querySelectorAll('main, [role="main"], .post-content, .article-content, .entry-content');
    for (const el of mains) {
      if ((el.innerText || '').trim().length > 220) return el;
    }
    let best = null;
    let bestScore = 0;
    const cands = document.querySelectorAll('section, div');
    for (const el of cands) {
      if (el.closest('nav, header, footer, aside')) continue;
      const ps = el.querySelectorAll(':scope > p');
      if (ps.length < 2) continue;
      let score = 0;
      for (const p of ps) score += (p.innerText || '').trim().length;
      if (score > bestScore) { bestScore = score; best = el; }
    }
    return best || document.body;
  }

  const root = pickRoot();
  if (!root) return 'empty';
  const rawText = (root.innerText || '').trim();
  if (rawText.length < 40) return 'empty';

  const clone = root.cloneNode(true);
  // Strip noisy / active elements and inline handlers.
  const dropSel = 'script, style, noscript, iframe, object, embed, form, nav, aside, footer, button, input, select, textarea, svg.icon, .ad, .ads, .advert, [role="banner"], [role="navigation"], [role="complementary"], [aria-hidden="true"]';
  clone.querySelectorAll(dropSel).forEach(n => n.remove());
  // The clone's own root too: querySelectorAll('*') gives descendants only, and an article
  // root's inline style, class and id would override the Reader theme.
  [clone, ...clone.querySelectorAll('*')].forEach(el => {
    for (const attr of Array.from(el.attributes)) {
      const k = attr.name.toLowerCase();
      if (k.startsWith('on') || k === 'style' || k === 'class' || k === 'id') {
        el.removeAttribute(attr.name);
      }
    }
    if (el.tagName === 'A') {
      const href = el.getAttribute('href') || '';
      if (/^\s*javascript:/i.test(href)) el.removeAttribute('href');
    }
  });

  // Reading time estimate (~220 words per minute).
  const words = rawText.split(/\s+/).filter(Boolean).length;
  const mins = Math.max(1, Math.round(words / 220));
  const titleText = (document.querySelector('h1')?.innerText || document.title || location.hostname).trim();
  const hostText = (location.hostname || '').replace(/^www\./, '') || 'Local page';

  // Ensure an H1 exists at the top of the article.
  if (!clone.querySelector('h1') && titleText) {
    const h = document.createElement('h1');
    h.textContent = titleText;
    clone.prepend(h);
  }

  const themes = {
    obsidian: { bg: '#0d1016', bar: '#131822', ink: '#e7ecf4', muted: '#8e9bad', line: 'rgba(255,255,255,0.09)', accent: '#2dd4bf' },
    sepia:    { bg: '#f4ecd8', bar: '#e9dec4', ink: '#2f2419', muted: '#6b5a47', line: 'rgba(47,36,25,0.14)', accent: '#9a3412' },
    paper:    { bg: '#fafafa', bar: '#f0f1f3', ink: '#18181b', muted: '#63666f', line: 'rgba(24,24,27,0.10)', accent: '#0f766e' },
  };

  let curTheme = 'obsidian';
  let curFont = 'sans';
  let curSize = 18;

  const ov = document.createElement('div');
  ov.id = OVERLAY_ID;
  ov.dataset.prevOverflow = document.documentElement.style.overflow || '';
  ov.style.cssText = 'position:fixed;inset:0;z-index:2147483647;overflow-y:auto;margin:0;padding:0;font-family:system-ui,-apple-system,"Segoe UI",sans-serif;-webkit-font-smoothing:antialiased;';

  const bar = document.createElement('div');
  bar.style.cssText = 'position:sticky;top:0;display:flex;align-items:center;justify-content:space-between;gap:12px;padding:10px 20px;border-bottom:1px solid;backdrop-filter:blur(10px);z-index:2;flex-wrap:wrap;';

  const meta = document.createElement('div');
  meta.style.cssText = 'font-size:13px;font-weight:600;display:flex;align-items:center;gap:10px;';
  const hostSpan = document.createElement('span');
  hostSpan.textContent = hostText;
  const timeSpan = document.createElement('span');
  timeSpan.textContent = mins + ' min read · ' + words.toLocaleString('en-GB') + ' words';
  timeSpan.style.fontWeight = '400';
  meta.append(hostSpan, timeSpan);

  const controls = document.createElement('div');
  controls.style.cssText = 'display:flex;align-items:center;gap:6px;flex-wrap:wrap;';

  function makeBtn(label, title) {
    const b = document.createElement('button');
    b.type = 'button';
    b.textContent = label;
    if (title) b.title = title;
    b.style.cssText = 'cursor:pointer;border-radius:8px;padding:5px 10px;font-size:12px;font-weight:600;border:1px solid;background:transparent;';
    return b;
  }

  const themeBtns = {};
  for (const [key, label] of [['obsidian', 'Obsidian'], ['sepia', 'Sepia'], ['paper', 'Paper']]) {
    const b = makeBtn(label, 'Switch theme to ' + label);
    b.onclick = () => { curTheme = key; applyStyle(); };
    themeBtns[key] = b;
    controls.appendChild(b);
  }
  const fontBtn = makeBtn('Serif', 'Toggle serif / sans-serif font');
  fontBtn.onclick = () => { curFont = curFont === 'sans' ? 'serif' : 'sans'; applyStyle(); };
  const decBtn = makeBtn('A−', 'Smaller text');
  decBtn.onclick = () => { curSize = Math.max(14, curSize - 2); applyStyle(); };
  const incBtn = makeBtn('A+', 'Larger text');
  incBtn.onclick = () => { curSize = Math.min(28, curSize + 2); applyStyle(); };
  const closeBtn = makeBtn('Close (Esc)', 'Exit Reader Mode');
  closeBtn.onclick = closeReader;
  controls.append(fontBtn, decBtn, incBtn, closeBtn);
  bar.append(meta, controls);

  const articleWrap = document.createElement('div');
  articleWrap.style.cssText = 'max-width:68ch;margin:0 auto;padding:42px 24px 96px;line-height:1.72;';

  const styleEl = document.createElement('style');
  articleWrap.appendChild(clone);
  ov.append(styleEl, bar, articleWrap);

  function applyStyle() {
    const t = themes[curTheme];
    const fam = curFont === 'serif'
      ? 'Georgia, "Liberation Serif", Cambria, "Times New Roman", serif'
      : 'system-ui, -apple-system, "Segoe UI", Cantarell, sans-serif';
    ov.style.background = t.bg;
    ov.style.color = t.ink;
    ov.style.fontFamily = fam;
    bar.style.background = t.bar;
    bar.style.borderBottomColor = t.line;
    timeSpan.style.color = t.muted;
    hostSpan.style.color = t.ink;
    articleWrap.style.fontSize = curSize + 'px';
    fontBtn.textContent = curFont === 'sans' ? 'Serif' : 'Sans';
    for (const [k, b] of Object.entries(themeBtns)) {
      b.style.borderColor = k === curTheme ? t.accent : t.line;
      b.style.color = k === curTheme ? t.accent : t.ink;
    }
    for (const b of [fontBtn, decBtn, incBtn, closeBtn]) {
      b.style.borderColor = t.line;
      b.style.color = t.ink;
    }
    styleEl.textContent = `
      #${OVERLAY_ID} h1 { font-size: 1.9em; line-height: 1.2; letter-spacing: -0.02em; margin: 0 0 0.7em; }
      #${OVERLAY_ID} h2 { font-size: 1.38em; line-height: 1.28; margin: 1.6em 0 0.5em; }
      #${OVERLAY_ID} h3 { font-size: 1.14em; margin: 1.4em 0 0.4em; }
      #${OVERLAY_ID} p, #${OVERLAY_ID} li { margin: 0 0 1em; }
      #${OVERLAY_ID} a { color: ${t.accent}; text-decoration: underline; text-underline-offset: 3px; }
      #${OVERLAY_ID} blockquote { margin: 1.2em 0; padding: 0.2em 1em; border-left: 3px solid ${t.accent}; color: ${t.muted}; }
      #${OVERLAY_ID} pre, #${OVERLAY_ID} code { font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 0.88em; }
      #${OVERLAY_ID} pre { overflow-x: auto; padding: 14px; border-radius: 10px; border: 1px solid ${t.line}; }
      #${OVERLAY_ID} img { max-width: 100%; height: auto; border-radius: 10px; margin: 1em 0; }
    `;
  }

  function closeReader() {
    ov.remove();
    document.documentElement.style.overflow = ov.dataset.prevOverflow || '';
    if (window.__liteReaderEsc) {
      document.removeEventListener('keydown', window.__liteReaderEsc, true);
      window.__liteReaderEsc = null;
    }
  }

  window.__liteReaderEsc = function(e) {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      closeReader();
    }
  };
  document.addEventListener('keydown', window.__liteReaderEsc, true);
  document.documentElement.style.overflow = 'hidden';
  applyStyle();
  document.body.appendChild(ov);
  return 'on';
})();"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_js_has_sanitisation_and_themes() {
        let js = toggle_js();
        assert!(js.contains("lite-reader-overlay"));
        assert!(js.contains("script, style, noscript"));
        assert!(js.contains("startsWith('on')"));
        assert!(js.contains("obsidian") && js.contains("sepia") && js.contains("paper"));
        assert!(js.contains("Serif") && js.contains("Escape"));
    }
}
