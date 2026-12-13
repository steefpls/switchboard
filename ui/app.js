'use strict';
/* Switchboard UI: vanilla JS, keyed DOM updates so animations survive live state changes. */

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

let S = null;                 // latest state from the backend
const HASH = location.hash.slice(1); // deep links: #recording, #hotkeys, #hotkeys-new, #auto, #settings
let page = ['playback', 'recording', 'hotkeys', 'auto', 'settings'].find((p) => HASH === p || HASH.startsWith(p + '-')) || 'playback';
const ORDER = ['playback', 'recording', 'hotkeys', 'auto', 'settings'];
const levels = new Map();     // id -> { peak, vol, muted, shown }
const touched = new Map();    // key -> time of last local edit (suppresses echo from polling)
let lastInteract = 0;
let renderTimer = 0;

/* ------------------------------------------------------------------ icons */
const P = {
  speakers: '<path d="M11 5 6 9H3v6h3l5 4z"/><path d="M15.5 8.5a5 5 0 0 1 0 7"/><path d="M18.5 5.5a9 9 0 0 1 0 13"/>',
  headphones: '<path d="M3 18v-6a9 9 0 0 1 18 0v6"/><path d="M21 19a2 2 0 0 1-2 2h-1a2 2 0 0 1-2-2v-3a2 2 0 0 1 2-2h3zM3 19a2 2 0 0 0 2 2h1a2 2 0 0 0 2-2v-3a2 2 0 0 0-2-2H3z"/>',
  headset: '<path d="M3 17v-5a9 9 0 0 1 18 0v5"/><path d="M21 17a2 2 0 0 1-2 2h-1v-6h3zM3 17a2 2 0 0 0 2 2h1v-6H3z"/><path d="M19 19c0 1.7-1.8 3-4 3h-2"/>',
  microphone: '<rect x="9" y="2" width="6" height="12" rx="3"/><path d="M5 10v1a7 7 0 0 0 14 0v-1"/><path d="M12 18v4"/><path d="M8 22h8"/>',
  micoff: '<path d="m2 2 20 20"/><path d="M15 9.3V5a3 3 0 0 0-5.7-1.3"/><path d="M9 9v2a3 3 0 0 0 5.1 2.1"/><path d="M19 10v1a7 7 0 0 1-.6 2.8M16.9 16.9A7 7 0 0 1 5 11v-1"/><path d="M12 18v4M8 22h8"/>',
  display: '<rect x="2" y="3" width="20" height="14" rx="2"/><path d="M8 21h8"/><path d="M12 17v4"/>',
  digital: '<path d="M12 2v5"/><rect x="8" y="7" width="8" height="7" rx="1.5"/><path d="M12 14v8"/><path d="M10 7V4M14 7V4"/>',
  handset: '<path d="M22 16.9v3a2 2 0 0 1-2.2 2 19.8 19.8 0 0 1-8.6-3.1 19.5 19.5 0 0 1-6-6A19.8 19.8 0 0 1 2.1 4.2 2 2 0 0 1 4.1 2h3a2 2 0 0 1 2 1.7c.1 1 .4 1.9.7 2.8a2 2 0 0 1-.5 2.1L8 9.9a16 16 0 0 0 6 6l1.3-1.3a2 2 0 0 1 2.1-.4c.9.3 1.8.6 2.8.7a2 2 0 0 1 1.7 2z"/>',
  muted: '<path d="M11 5 6 9H3v6h3l5 4z"/><path d="m22 9-6 6"/><path d="m16 9 6 6"/>',
  keyboard: '<rect x="2" y="5" width="20" height="14" rx="2.5"/><path d="M6 9h.01M10 9h.01M14 9h.01M18 9h.01M6 13h.01M18 13h.01M10 13h4M7 16h10"/>',
  auto: '<path d="M4 12a8 8 0 0 1 14-5.3L20 9"/><path d="M20 4v5h-5"/><path d="M20 12a8 8 0 0 1-14 5.3L4 15"/><path d="M4 20v-5h5"/>',
  settings: '<path d="M12.2 2h-.4a2 2 0 0 0-2 2v.2a2 2 0 0 1-1 1.7l-.4.3a2 2 0 0 1-2 0l-.2-.1a2 2 0 0 0-2.7.7l-.2.4a2 2 0 0 0 .7 2.7l.2.1a2 2 0 0 1 1 1.7v.5a2 2 0 0 1-1 1.8l-.2.1a2 2 0 0 0-.7 2.7l.2.4a2 2 0 0 0 2.7.7l.2-.1a2 2 0 0 1 2 0l.4.3a2 2 0 0 1 1 1.7v.2a2 2 0 0 0 2 2h.4a2 2 0 0 0 2-2v-.2a2 2 0 0 1 1-1.7l.4-.3a2 2 0 0 1 2 0l.2.1a2 2 0 0 0 2.7-.7l.2-.4a2 2 0 0 0-.7-2.7l-.2-.1a2 2 0 0 1-1-1.8v-.5a2 2 0 0 1 1-1.7l.2-.1a2 2 0 0 0 .7-2.7l-.2-.4a2 2 0 0 0-2.7-.7l-.2.1a2 2 0 0 1-2 0l-.4-.3a2 2 0 0 1-1-1.7V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>',
  external: '<path d="M15 3h6v6"/><path d="M10 14 21 3"/><path d="M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6"/>',
  star: '<path d="m12 2 3.1 6.3 6.9 1-5 4.9 1.2 6.8L12 17.8 5.8 21l1.2-6.8-5-4.9 6.9-1z"/>',
  more: '<circle cx="5" cy="12" r="1.2"/><circle cx="12" cy="12" r="1.2"/><circle cx="19" cy="12" r="1.2"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  edit: '<path d="M17 3a2.8 2.8 0 0 1 4 4L7.5 20.5 2 22l1.5-5.5z"/>',
  trash: '<path d="M3 6h18"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>',
  up: '<path d="m18 15-6-6-6 6"/>',
  down: '<path d="m6 9 6 6 6-6"/>',
  x: '<path d="M18 6 6 18M6 6l12 12"/>',
  check: '<path d="M20 6 9 17l-5-5"/>',
  info: '<circle cx="12" cy="12" r="10"/><path d="M12 16v-4M12 8h.01"/>',
  alert: '<path d="m21.7 18-8-14a2 2 0 0 0-3.4 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.7-3z"/><path d="M12 9v4M12 17h.01"/>',
  play: '<polygon points="6 3 20 12 6 21 6 3"/>',
  phone: '<path d="M22 16.9v3a2 2 0 0 1-2.2 2 19.8 19.8 0 0 1-8.6-3.1 19.5 19.5 0 0 1-6-6A19.8 19.8 0 0 1 2.1 4.2 2 2 0 0 1 4.1 2h3a2 2 0 0 1 2 1.7c.1 1 .4 1.9.7 2.8a2 2 0 0 1-.5 2.1L8 9.9a16 16 0 0 0 6 6l1.3-1.3a2 2 0 0 1 2.1-.4c.9.3 1.8.6 2.8.7a2 2 0 0 1 1.7 2z"/>',
  power: '<path d="M12 2v10"/><path d="M18.4 6.6a9 9 0 1 1-12.8 0"/>',
  folder: '<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.7-.9l-.8-1.2A2 2 0 0 0 7.9 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2z"/>',
  cycle: '<path d="m17 2 4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14"/><path d="m7 22-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/>',
  rocket: '<path d="M4.5 16.5c-1.5 1.3-2 5-2 5s3.7-.5 5-2c.7-.8.7-2.1-.1-2.9a2.2 2.2 0 0 0-2.9-.1z"/><path d="m12 15-3-3a22 22 0 0 1 2-3.9A12.9 12.9 0 0 1 22 2c0 2.7-.8 7.5-6 11a22.4 22.4 0 0 1-4 2z"/><path d="M9 12H4s.6-3 2-4c1.6-1.1 5 0 5 0M12 15v5s3-.6 4-2c1.1-1.6 0-5 0-5"/>',
  window: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M3 9h18"/>',
  tray: '<path d="M22 12h-6l-2 3h-4l-2-3H2"/><path d="M5.5 5.1 2 12v6a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-6l-3.5-6.9A2 2 0 0 0 16.8 4H7.2a2 2 0 0 0-1.7 1.1z"/>',
  sparkle: '<path d="M12 3l1.9 5.8L20 10.7l-6.1 1.9L12 18.5l-1.9-5.9L4 10.7l6.1-1.9z"/>',
  palette: '<circle cx="13.5" cy="6.5" r="1"/><circle cx="17.5" cy="10.5" r="1"/><circle cx="8.5" cy="7.5" r="1"/><circle cx="6.5" cy="12.5" r="1"/><path d="M12 2a10 10 0 0 0 0 20c.9 0 1.7-.8 1.7-1.7 0-.4-.2-.8-.4-1.1-.3-.3-.4-.7-.4-1.1 0-.9.8-1.7 1.7-1.7h2A5.6 5.6 0 0 0 22 11c0-5-4.5-9-10-9z"/>',
  osd: '<rect x="2" y="3" width="20" height="14" rx="2"/><rect x="7" y="11" width="10" height="3" rx="1.5"/><path d="M8 21h8M12 17v4"/>',
};
const ic = (n, cls = '') =>
  `<svg class="${cls}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">${P[n] || P.speakers}</svg>`;
const formIcon = (f) => ({ line: 'digital', network: 'digital' }[f] || f);

/* ------------------------------------------------------------------ keys */
const CODE_VK = {
  Backspace: 8, Tab: 9, Enter: 13, NumpadEnter: 13, Pause: 19, CapsLock: 20, Escape: 27, Space: 32,
  PageUp: 33, PageDown: 34, End: 35, Home: 36, ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40,
  PrintScreen: 44, Insert: 45, Delete: 46, ContextMenu: 93,
  NumpadMultiply: 106, NumpadAdd: 107, NumpadSubtract: 109, NumpadDecimal: 110, NumpadDivide: 111,
  NumLock: 144, ScrollLock: 145, Semicolon: 186, Equal: 187, Comma: 188, Minus: 189, Period: 190, Slash: 191,
  Backquote: 192, BracketLeft: 219, Backslash: 220, BracketRight: 221, Quote: 222, IntlBackslash: 226,
  AudioVolumeMute: 173, AudioVolumeDown: 174, AudioVolumeUp: 175, MediaTrackNext: 176, MediaTrackPrevious: 177,
  MediaStop: 178, MediaPlayPause: 179, LaunchMail: 180, LaunchApp1: 182, LaunchApp2: 183,
};
for (let i = 0; i < 26; i++) CODE_VK['Key' + String.fromCharCode(65 + i)] = 65 + i;
for (let i = 0; i < 10; i++) { CODE_VK['Digit' + i] = 48 + i; CODE_VK['Numpad' + i] = 96 + i; }
for (let i = 1; i <= 24; i++) CODE_VK['F' + i] = 111 + i;
const MOD_CODES = new Set(['ControlLeft', 'ControlRight', 'ShiftLeft', 'ShiftRight', 'AltLeft', 'AltRight', 'MetaLeft', 'MetaRight', 'OSLeft', 'OSRight']);
// Some keyboards/remappers and injected input send no `code`; check key name and keyCode too.
const isModifier = (e) => MOD_CODES.has(e.code) || ['Control', 'Shift', 'Alt', 'Meta', 'OS', 'AltGraph'].includes(e.key) || [16, 17, 18, 91, 92].includes(e.keyCode);
const VK_NAME = {
  8: 'Backspace', 9: 'Tab', 13: 'Enter', 19: 'Pause', 20: 'Caps Lock', 27: 'Esc', 32: 'Space', 33: 'Page Up', 34: 'Page Down',
  35: 'End', 36: 'Home', 37: '←', 38: '↑', 39: '→', 40: '↓', 44: 'Print Screen', 45: 'Insert', 46: 'Delete', 93: 'Menu',
  106: 'Num *', 107: 'Num +', 109: 'Num −', 110: 'Num .', 111: 'Num /', 144: 'Num Lock', 145: 'Scroll Lock',
  186: ';', 187: '=', 188: ',', 189: '-', 190: '.', 191: '/', 192: '`', 219: '[', 220: '\\', 221: ']', 222: "'", 226: '\\',
  173: 'Mute', 174: 'Volume −', 175: 'Volume +', 176: 'Next track', 177: 'Prev track', 178: 'Stop', 179: 'Play/Pause',
  180: 'Mail', 182: 'App 1', 183: 'App 2',
};
const vkName = (vk) => {
  if (VK_NAME[vk]) return VK_NAME[vk];
  if ((vk >= 65 && vk <= 90) || (vk >= 48 && vk <= 57)) return String.fromCharCode(vk);
  if (vk >= 96 && vk <= 105) return 'Num ' + (vk - 96);
  if (vk >= 112 && vk <= 135) return 'F' + (vk - 111);
  return 'Key ' + vk;
};
const comboParts = (mods, vk) => {
  const p = [];
  if (mods & 2) p.push('Ctrl');
  if (mods & 1) p.push('Alt');
  if (mods & 4) p.push('Shift');
  if (mods & 8) p.push('Win');
  if (vk) p.push(vkName(vk));
  return p;
};
const kbds = (parts) => parts.map((k, i) => `${i ? '<span class="plus">+</span>' : ''}<kbd style="--i:${i}">${esc(k)}</kbd>`).join('');

/* ------------------------------------------------------------------ helpers */
const settings = () => S.config.settings;
const devById = (id) => S?.devices.find((d) => d.id === id);
const refOf = (d) => ({ id: d.id, flow: d.flow, name: d.name, desc: d.desc, iface: d.iface });
const title = (d) => d.desc || d.name;
const sub = (d) => d.iface || d.name;
const isFav = (d) => S.config.favourites.some((f) => f.id === d.id);
const touch = (k) => { touched.set(k, Date.now()); lastInteract = Date.now(); };
const recently = (k, ms = 700) => Date.now() - (touched.get(k) || 0) < ms;
const rolesLabel = (r, flow) => {
  const w = flow === 'recording' ? 'input' : 'output';
  return { both: `Default ${w} + communications`, default: `Default ${w}`, comms: `Communications ${w}` }[r] || '';
};
const flowName = (f) => (f === 'recording' ? 'Input' : 'Output');

async function call(cmd, args, okMsg) {
  try {
    const r = await invoke(cmd, args);
    if (okMsg) toast(okMsg, 'ok');
    return r;
  } catch (e) {
    toast(String(e), 'err');
    throw e;
  }
}

/* ------------------------------------------------------------------ theme */
function applyTheme() {
  const t = S?.config.settings.theme || 'system';
  const dark = t === 'dark' || (t === 'system' && matchMedia('(prefers-color-scheme: dark)').matches);
  const root = document.documentElement;
  root.dataset.theme = dark ? 'dark' : 'light';
  root.classList.toggle('mica', !!S?.mica);
  if (S?.accent) {
    root.style.setProperty('--accent', S.accent);
    const n = parseInt(S.accent.slice(1), 16);
    const lum = (0.299 * (n >> 16) + 0.587 * ((n >> 8) & 255) + 0.114 * (n & 255)) / 255;
    root.style.setProperty('--on-accent', lum > 0.62 ? '#111' : '#fff');
  }
}
matchMedia('(prefers-color-scheme: dark)').addEventListener('change', applyTheme);

/* ------------------------------------------------------------------ motion utils */
function ripple(el, e) {
  const r = el.getBoundingClientRect();
  const s = document.createElement('span');
  s.className = 'ripple';
  s.style.left = (e.clientX - r.left) + 'px';
  s.style.top = (e.clientY - r.top) + 'px';
  el.appendChild(s);
  s.addEventListener('animationend', () => s.remove(), { once: true });
}

/** FLIP: animate elements (matched by data-key) from where they were to where they are now. */
function flip(getKids, mutate) {
  const first = new Map(getKids().map((k) => [k.dataset.key, k.getBoundingClientRect()]));
  mutate();
  if (reduced) return;
  for (const k of getKids()) {
    const f = first.get(k.dataset.key);
    if (!f) continue;
    const l = k.getBoundingClientRect();
    const dx = f.left - l.left, dy = f.top - l.top;
    if (Math.abs(dx) > 0.5 || Math.abs(dy) > 0.5) {
      k.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: 'none' }], { duration: 480, easing: 'cubic-bezier(.34,1.56,.64,1)' });
    }
  }
}

/* ------------------------------------------------------------------ drag to reorder */
const GRIP = '<svg viewBox="0 0 24 24" fill="currentColor"><circle cx="9" cy="6" r="1.7"/><circle cx="15" cy="6" r="1.7"/><circle cx="9" cy="12" r="1.7"/><circle cx="15" cy="12" r="1.7"/><circle cx="9" cy="18" r="1.7"/><circle cx="15" cy="18" r="1.7"/></svg>';
const gripBtn = () => `<button class="grip no-hit" aria-label="Reorder: drag, or use the arrow keys" data-tip="Drag to reorder">${GRIP}</button>`;
let drag = null;              // the active drag session, if any
let stateDuringDrag = false;  // a backend update arrived mid-drag; apply it after the drop

/**
 * Pointer-driven reordering for a list or grid. The grabbed item lifts and follows the
 * pointer; siblings FLIP into their new slots as it passes over them; on release it springs
 * into place. Esc cancels. The grip also takes ArrowUp/Down/Left/Right.
 */
function sortable(container, itemSel, { onDrop, onLive } = {}) {
  const items = () => [...container.children].filter((x) => x.matches(itemSel) && !x.classList.contains('leaving'));
  const keys = () => items().map((x) => x.dataset.key);
  const moveTo = (el, to) => {
    const list = items();
    const from = list.indexOf(el);
    if (from === to || to < 0 || to >= list.length) return false;
    const ref = to > from ? list[to].nextSibling : list[to];
    flip(() => items().filter((x) => x !== el), () => container.insertBefore(el, ref));
    onLive?.(items());
    return true;
  };

  container.addEventListener('keydown', (e) => {
    const grip = e.target.closest('.grip');
    const el = grip?.closest(itemSel);
    if (!el || el.parentElement !== container) return;
    const d = { ArrowUp: -1, ArrowLeft: -1, ArrowDown: 1, ArrowRight: 1 }[e.key];
    if (!d) return;
    e.preventDefault();
    if (moveTo(el, items().indexOf(el) + d)) {
      grip.focus();
      onDrop?.(keys());
    }
  });

  container.addEventListener('pointerdown', (e) => {
    const grip = e.target.closest('.grip');
    const el = grip?.closest(itemSel);
    if (!el || e.button !== 0 || el.parentElement !== container || drag) return;
    e.preventDefault();
    e.stopPropagation();
    hideTip();
    closeMenu();
    const scroller = $('#view');
    const s = { el, sx: e.clientX, sy: e.clientY, px: e.clientX, py: e.clientY, ox: el.offsetLeft, oy: el.offsetTop, st0: scroller.scrollTop, raf: 0, before: keys() };
    drag = s;
    // .dragging cancels animations; its entrance (rise / entering) is long over, so drop the
    // class too, or it would play again from opacity 0 the moment .dragging comes off
    el.classList.remove('rise', 'entering');
    el.classList.add('dragging');
    document.body.classList.add('is-dragging');

    const place = () => {
      const dx = s.px - s.sx - (el.offsetLeft - s.ox);
      const dy = s.py - s.sy - (el.offsetTop - s.oy) + (scroller.scrollTop - s.st0);
      el.style.transform = `translate(${dx}px, ${dy}px) scale(1.025)`;
    };
    // Hit-test against layout boxes (not animated positions) so siblings mid-FLIP don't flicker.
    const hit = () => {
      const cr = container.getBoundingClientRect();
      const x = s.px - cr.left, y = s.py - cr.top;
      const list = items();
      const t = list.find((o) => o !== el && x >= o.offsetLeft && x <= o.offsetLeft + o.offsetWidth && y >= o.offsetTop && y <= o.offsetTop + o.offsetHeight);
      if (t) moveTo(el, list.indexOf(t));
    };
    // Auto-scroll when dragging near the top/bottom edge of the page.
    const tick = () => {
      s.raf = 0;
      const vr = scroller.getBoundingClientRect(), edge = 56;
      let v = 0;
      if (s.py < vr.top + edge) v = -Math.ceil((vr.top + edge - s.py) / 4);
      else if (s.py > vr.bottom - edge) v = Math.ceil((s.py - vr.bottom + edge) / 4);
      if (!v) return;
      const was = scroller.scrollTop;
      scroller.scrollTop += v;
      if (scroller.scrollTop !== was) { hit(); place(); s.raf = requestAnimationFrame(tick); }
    };
    const move = (ev) => {
      s.px = ev.clientX;
      s.py = ev.clientY;
      hit();
      place();
      if (!s.raf) s.raf = requestAnimationFrame(tick);
    };
    const finish = (cancel) => {
      removeEventListener('pointermove', move, true);
      removeEventListener('pointerup', up, true);
      removeEventListener('pointercancel', up, true);
      removeEventListener('blur', up);
      document.removeEventListener('keydown', onKey, true);
      cancelAnimationFrame(s.raf);
      if (cancel) {
        flip(() => items().filter((x) => x !== el), () => {
          for (const k of s.before) { const n = items().find((x) => x.dataset.key === k); if (n) container.appendChild(n); }
        });
        onLive?.(items());
      }
      const from = el.style.transform;
      el.style.transform = '';
      el.classList.remove('dragging');
      el.classList.add('dropping');
      document.body.classList.remove('is-dragging');
      const settle = () => el.classList.remove('dropping');
      if (!reduced && from) {
        el.animate([{ transform: from }, { transform: 'none' }], { duration: 460, easing: 'cubic-bezier(.34,1.56,.64,1)' }).finished.then(settle, settle);
      } else settle();
      drag = null;
      const after = keys();
      if (!cancel && after.join('\n') !== s.before.join('\n')) onDrop?.(after);
      if (stateDuringDrag) { stateDuringDrag = false; setTimeout(onState, 480); }
    };
    const up = () => drag === s && finish(false);
    const onKey = (ev) => { if (ev.key === 'Escape') { ev.stopPropagation(); ev.preventDefault(); finish(true); } };
    // Window-level listeners: moving the item in the DOM would drop pointer capture.
    addEventListener('pointermove', move, true);
    addEventListener('pointerup', up, true);
    addEventListener('pointercancel', up, true);
    addEventListener('blur', up);
    document.addEventListener('keydown', onKey, true);
  });
}

function leave(el, cls = 'leaving', keep = false) {
  return new Promise((res) => {
    if (!el || reduced) { if (!keep) el?.remove(); return res(); }
    el.classList.add(cls);
    let ended = false;
    const done = () => { if (ended) return; ended = true; if (!keep) el.remove(); res(); };
    el.addEventListener('animationend', done, { once: true });
    setTimeout(done, 600);
  });
}

/* segmented control */
function segHtml(name, options, value) {
  return `<div class="seg" data-seg="${name}">${options
    .map(([v, label]) => `<button data-v="${v}" class="${v === value ? 'on' : ''}">${esc(label)}</button>`)
    .join('')}<span class="seg-ind"></span></div>`;
}
function placeSeg(seg, animate = true) {
  const on = $('button.on', seg) || $('button', seg);
  const ind = $('.seg-ind', seg);
  if (!on || !ind) return;
  if (!animate) ind.style.transition = 'none';
  ind.style.width = on.offsetWidth + 'px';
  ind.style.transform = `translateX(${on.offsetLeft}px)`;
  if (!animate) { ind.offsetWidth; ind.style.transition = ''; }
}
function wireSeg(seg, onChange) {
  requestAnimationFrame(() => placeSeg(seg, false));
  seg.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b || b.classList.contains('on')) return;
    $$('button', seg).forEach((x) => x.classList.toggle('on', x === b));
    placeSeg(seg);
    touch('seg');
    onChange(b.dataset.v);
  });
}
function setSeg(seg, v) {
  if (!seg) return;
  const cur = $('button.on', seg)?.dataset.v;
  if (cur === v) return;
  $$('button', seg).forEach((x) => x.classList.toggle('on', x.dataset.v === v));
  placeSeg(seg);
}
const sw = (on, attrs = '') => `<button class="switch" role="switch" aria-checked="${!!on}" ${attrs}></button>`;

/* ------------------------------------------------------------------ toasts, tooltip */
function toast(msg, kind = 'ok', t = kind === 'err' ? 5000 : 2800) {
  const el = document.createElement('div');
  el.className = 'toast ' + kind;
  el.style.setProperty('--t', t + 'ms');
  el.innerHTML = `${ic(kind === 'err' ? 'alert' : 'check')}<span>${esc(msg)}</span><i class="bar"></i>`;
  $('#toasts').appendChild(el);
  const kill = () => leave(el);
  el.addEventListener('click', kill);
  setTimeout(kill, t);
  while ($('#toasts').children.length > 3) $('#toasts').firstElementChild.remove();
}

const tip = $('#tip');
let tipTimer = 0, tipFor = null;
document.addEventListener('pointerover', (e) => {
  const t = e.target.closest('[data-tip]');
  if (t === tipFor) return;
  tipFor = t;
  clearTimeout(tipTimer);
  tip.classList.remove('show');
  if (!t) return;
  tipTimer = setTimeout(() => {
    if (!t.isConnected || !t.dataset.tip) return;
    tip.textContent = t.dataset.tip;
    const r = t.getBoundingClientRect();
    const w = tip.offsetWidth, h = tip.offsetHeight;
    let x = Math.max(8, Math.min(innerWidth - w - 8, r.left + r.width / 2 - w / 2));
    let y = r.top - h - 8;
    if (y < 8) y = r.bottom + 8;
    tip.style.left = x + 'px';
    tip.style.top = y + 'px';
    tip.classList.add('show');
  }, 450);
});
const hideTip = () => { clearTimeout(tipTimer); tip.classList.remove('show'); tipFor = null; };
document.addEventListener('pointerdown', hideTip, true);
document.addEventListener('wheel', hideTip, { passive: true, capture: true });

/* ripple on everything pressable */
document.addEventListener('pointerdown', (e) => {
  if (e.button !== 0 || reduced) return;
  const host = e.target.closest('.btn, .card:not(.inactive), .pick, .chip, .nav-item, .mi');
  if (!host || e.target.closest('.no-hit')) return;
  ripple(host, e);
});

/* ------------------------------------------------------------------ popover menu */
let openMenuEl = null;
function closeMenu() {
  if (!openMenuEl) return;
  const m = openMenuEl;
  openMenuEl = null;
  leave(m);
}
function openMenu(anchor, items) {
  closeMenu();
  const m = document.createElement('div');
  m.className = 'menu';
  let i = 0;
  m.innerHTML = items
    .map((it) => {
      if (it === '-') return '<hr>';
      if (it.header) return `<div class="mh">${esc(it.header)}</div>`;
      return `<button class="mi ${it.danger ? 'danger' : ''}" style="--i:${i++}" ${it.disabled ? 'disabled' : ''}>${ic(it.icon || 'check')}<span>${esc(it.label)}</span>${it.hint ? `<span class="k">${esc(it.hint)}</span>` : ''}</button>`;
    })
    .join('');
  const actions = items.filter((x) => x !== '-' && !x.header);
  $$('.mi', m).forEach((b, k) => b.addEventListener('click', () => { closeMenu(); actions[k].run(); }));
  $('#layer').appendChild(m);
  const mw = m.offsetWidth, mh = m.offsetHeight;
  let x, y, ox = 'right', oy = 'top';
  if (anchor instanceof Element) {
    const r = anchor.getBoundingClientRect();
    x = r.right - mw; y = r.bottom + 6;
    if (x < 8) { x = r.left; ox = 'left'; }
    if (y + mh > innerHeight - 8) { y = r.top - mh - 6; oy = 'bottom'; }
  } else {
    x = anchor.x; y = anchor.y; ox = 'left';
    if (x + mw > innerWidth - 8) { x = anchor.x - mw; ox = 'right'; }
    if (y + mh > innerHeight - 8) { y = anchor.y - mh; oy = 'bottom'; }
  }
  m.style.left = Math.max(8, x) + 'px';
  m.style.top = Math.max(8, y) + 'px';
  m.style.setProperty('--ox', ox);
  m.style.setProperty('--oy', oy);
  openMenuEl = m;
}
document.addEventListener('pointerdown', (e) => { if (openMenuEl && !openMenuEl.contains(e.target)) closeMenu(); }, true);
addEventListener('resize', closeMenu);
addEventListener('blur', closeMenu);

/* ------------------------------------------------------------------ modal */
let modalStack = [];
function openModal(html, { onClose } = {}) {
  closeMenu();
  const bd = document.createElement('div');
  bd.className = 'backdrop';
  bd.innerHTML = `<div class="modal" role="dialog" aria-modal="true">${html}</div>`;
  $('#layer').appendChild(bd);
  const api = {
    el: $('.modal', bd),
    close: async () => {
      if (!bd.isConnected || bd.dataset.closing) return;
      bd.dataset.closing = '1';
      modalStack = modalStack.filter((m) => m !== api);
      onClose?.();
      await leave(bd);
    },
  };
  bd.addEventListener('pointerdown', (e) => { if (e.target === bd) api.close(); });
  modalStack.push(api);
  return api;
}

/* ------------------------------------------------------------------ navigation */
function moveIndicator(animate = true) {
  const el = $(`.nav-item[data-page="${page}"]`);
  const ind = $('#navind');
  $$('.nav-item').forEach((n) => n.classList.toggle('active', n === el));
  if (!el) return;
  if (!animate) ind.style.transition = 'none';
  ind.style.transform = `translateY(${el.offsetTop}px)`;
  ind.style.height = el.offsetHeight + 'px';
  if (!animate) { ind.offsetWidth; ind.style.transition = ''; return; }
  ind.classList.add('stretch');
  setTimeout(() => ind.classList.remove('stretch'), 260);
}

function go(p) {
  if (p === page) return;
  const dir = ORDER.indexOf(p) > ORDER.indexOf(page) ? 1 : -1;
  page = p;
  closeMenu();
  hideTip();
  moveIndicator();
  document.documentElement.style.setProperty('--dir', dir);
  const run = () => { renderView(true); $('#view').scrollTop = 0; };
  if (document.startViewTransition && !reduced) document.startViewTransition(run);
  else run();
}

function renderView(fresh) {
  clearTimeout(renderTimer);
  if (!S) return;
  if (page === 'playback' || page === 'recording') renderDevices(page, fresh);
  else if (page === 'hotkeys') renderHotkeys(fresh);
  else if (page === 'auto') renderAuto(fresh);
  else renderSettings(fresh);
}

/** Non-keyed pages re-render after the user's own animation has finished. */
function scheduleRender() {
  clearTimeout(renderTimer);
  const wait = Math.max(0, 480 - (Date.now() - lastInteract));
  renderTimer = setTimeout(() => {
    if (drag) { stateDuringDrag = true; return; }
    const v = $('#view');
    const top = v.scrollTop;
    renderView(false);
    v.scrollTop = top;
  }, wait);
}

const prevCounts = {};
function renderChrome() {
  const counts = {
    playback: S.devices.filter((d) => d.flow === 'playback' && d.state === 'active').length,
    recording: S.devices.filter((d) => d.flow === 'recording' && d.state === 'active').length,
    hotkeys: S.config.hotkeys.length || '',
  };
  for (const [k, v] of Object.entries(counts)) {
    const el = $(`[data-count="${k}"]`);
    if (String(prevCounts[k]) !== String(v)) {
      el.textContent = v;
      if (prevCounts[k] !== undefined) { el.classList.remove('bump'); el.offsetWidth; el.classList.add('bump'); }
      prevCounts[k] = v;
    }
  }
  $('#auto-dot').classList.toggle('on', S.config.priority_playback.enabled || S.config.priority_recording.enabled);

  const n = $('#notice');
  if (S.notice && !n.firstElementChild) {
    n.innerHTML = `<div class="notice">${ic('info')}<p>${esc(S.notice)}</p><button class="ibtn" data-tip="Dismiss">${ic('x')}</button></div>`;
    $('button', n).onclick = async () => { await leave(n.firstElementChild); invoke('dismiss_notice'); };
  } else if (!S.notice && n.firstElementChild) {
    leave(n.firstElementChild);
  }
}

/* ------------------------------------------------------------------ devices page */
function renderDevices(flow, fresh) {
  const v = $('#view');
  let root = v.firstElementChild;
  const s = settings();
  if (fresh || !root || root.dataset.flow !== flow) {
    v.innerHTML = `<section class="page" data-flow="${flow}">
      <div class="page-head rise">
        <div><h1>${flowName(flow)}</h1><p class="lead"></p></div>
        <div class="filters">
          <button class="chip" data-filter="show_disabled" data-tip="Show devices that are switched off in Windows"><span class="ck"><svg viewBox="0 0 12 12"><path d="M2.5 6.2 5 8.5l4.5-5"/></svg></span>Disabled</button>
          <button class="chip" data-filter="show_unplugged" data-tip="Show devices with nothing plugged into their jack"><span class="ck"><svg viewBox="0 0 12 12"><path d="M2.5 6.2 5 8.5l4.5-5"/></svg></span>Unplugged</button>
        </div>
      </div>
      <div class="cards"></div>
      <div class="empty-slot"></div>
    </section>`;
    root = v.firstElementChild;
    sortable($('.cards', root), '.card', {
      onDrop: (ids) => { invoke('set_device_order', { flow, ids }).catch((e) => toast(String(e), 'err')); },
    });
    $$('.chip', root).forEach((c) => c.addEventListener('click', () => {
      const k = c.dataset.filter;
      settings()[k] = !settings()[k];
      touch('filter');
      invoke('save_settings', { settings: settings() });
      renderDevices(flow, false);
    }));
  }
  $('.lead', root).textContent = s.dual_switch
    ? 'Click a device to make it the default for apps and calls.'
    : 'Click a device to make it the default. Use ⋯ for the communications device.';
  $$('.chip', root).forEach((c) => c.classList.toggle('on', !!s[c.dataset.filter]));

  const list = S.devices.filter((d) => d.flow === flow && (d.state === 'active' || (d.state === 'disabled' && s.show_disabled) || (d.state === 'unplugged' && s.show_unplugged)));
  const grid = $('.cards', root);
  const kids = () => [...grid.children].filter((el) => !el.classList.contains('leaving'));
  // Cards about to disappear are pinned where they are (out of the grid flow) and fade
  // in place, while the remaining cards FLIP into their new slots.
  const keep = new Set(list.map((d) => d.id));
  const gone = kids().filter((el) => !keep.has(el.dataset.key));
  const gr = grid.getBoundingClientRect();
  const pins = gone.map((el) => [el, el.getBoundingClientRect()]);
  flip(kids, () => {
    for (const [el, r] of pins) {
      Object.assign(el.style, {
        position: 'absolute', margin: '0', zIndex: '0',
        left: r.left - gr.left + 'px', top: r.top - gr.top + 'px', width: r.width + 'px', height: r.height + 'px',
      });
      leave(el);
    }
    const existing = new Map(kids().map((el) => [el.dataset.key, el]));
    list.forEach((d, i) => {
      let el = existing.get(d.id);
      if (!el) {
        el = makeCard(d.id);
        el.classList.add('entering');
        el.style.setProperty('--i', fresh ? i : 0);
        el.addEventListener('animationend', () => el.classList.remove('entering'), { once: true });
      }
      existing.delete(d.id);
      updateCard(el, d);
      // Only move nodes that are actually out of order.
      const at = kids()[i];
      if (at !== el) grid.insertBefore(el, at || null);
    });
  });

  const slot = $('.empty-slot', root);
  if (!list.length) {
    if (!slot.firstElementChild) {
      slot.innerHTML = `<div class="empty"><div><div class="art" style="margin:0 auto 16px">${ic(flow === 'recording' ? 'microphone' : 'speakers')}</div>
        <h3>No ${flow === 'recording' ? 'inputs' : 'outputs'} connected</h3><p>Plug something in and it will show up here instantly.</p></div></div>`;
    }
  } else slot.innerHTML = '';
  paintLevels();
}

function makeCard(id) {
  const el = document.createElement('article');
  el.className = 'card';
  el.dataset.key = id;
  el.innerHTML = `
    ${gripBtn()}
    <div class="card-top">
      <div class="dev-icon"><span class="pulse"></span><span class="gi"></span></div>
      <div class="dev-text"><div class="dev-name"></div><div class="dev-sub"></div></div>
      <div class="card-actions no-hit">
        <button class="ibtn star" data-tip="Favourite: pinned in the tray menu and used by cycle hotkeys">${ic('star')}</button>
        <button class="ibtn more" data-tip="More options">${ic('more')}</button>
      </div>
    </div>
    <div class="badges">
      <span class="badge b-default hide">${ic('check')}Default</span>
      <span class="badge b-comms hide">${ic('phone')}Communications</span>
      <span class="badge b-state hide"></span>
    </div>
    <div class="vol no-hit">
      <button class="ibtn mute" data-tip="Mute"><span class="ico"></span></button>
      <div class="slider"><div class="track"><div class="fill"></div><div class="meter"></div></div>
        <input type="range" min="0" max="100" step="1" aria-label="Volume"></div>
      <span class="vol-num"></span>
    </div>
    <div class="inactive-row no-hit"><span class="st-text"></span><button class="btn small enable">${ic('power')}Enable</button></div>`;

  const dev = () => devById(id);
  el.addEventListener('pointermove', (e) => {
    const r = el.getBoundingClientRect();
    el.style.setProperty('--mx', e.clientX - r.left + 'px');
    el.style.setProperty('--my', e.clientY - r.top + 'px');
  });
  el.addEventListener('click', (e) => {
    const d = dev();
    if (!d || e.target.closest('.no-hit') || d.state !== 'active') return;
    makeDefault(d, null);
  });
  el.addEventListener('contextmenu', (e) => { const d = dev(); if (d) { e.preventDefault(); deviceMenu(d, { x: e.clientX, y: e.clientY }); } });
  $('.star', el).addEventListener('click', (e) => {
    const b = e.currentTarget;
    b.classList.toggle('on');
    b.classList.remove('pop'); b.offsetWidth; b.classList.add('pop');
    touch('fav:' + id);
    call('toggle_favourite', { id });
  });
  $('.more', el).addEventListener('click', (e) => { const d = dev(); if (d) deviceMenu(d, e.currentTarget); });
  $('.enable', el).addEventListener('click', () => call('set_enabled', { id, enabled: true }, 'Device enabled'));

  const mute = $('.mute', el);
  mute.addEventListener('click', () => {
    const now = !mute.classList.contains('muted');
    mute.classList.toggle('muted', now);
    el.querySelector('.vol').classList.toggle('muted-row', now);
    touch('mute:' + id);
    const L = levels.get(id); if (L) L.muted = now;
    call('set_mute', { id, muted: now });
  });

  const slider = $('.slider', el), input = $('input', slider), num = $('.vol-num', el);
  let sendTimer = 0, lastSent = 0;
  const send = () => {
    lastSent = Date.now();
    invoke('set_volume', { id, volume: input.value / 100 }).catch(() => {});
  };
  const onInput = () => {
    touch('vol:' + id);
    slider.style.setProperty('--val', input.value + '%');
    num.textContent = input.value;
    const L = levels.get(id); if (L) L.vol = input.value / 100;
    clearTimeout(sendTimer);
    if (Date.now() - lastSent > 40) send(); else sendTimer = setTimeout(send, 40);
  };
  input.addEventListener('input', onInput);
  input.addEventListener('pointerdown', () => slider.classList.add('drag'));
  const end = () => slider.classList.remove('drag');
  input.addEventListener('pointerup', end);
  input.addEventListener('change', end);
  slider.addEventListener('wheel', (e) => {
    e.preventDefault();
    input.value = Math.max(0, Math.min(100, +input.value + (e.deltaY < 0 ? 2 : -2)));
    onInput();
  }, { passive: false });
  return el;
}

function updateCard(el, d) {
  const wasDefault = el.classList.contains('is-default');
  el.classList.toggle('is-default', d.default);
  el.classList.toggle('inactive', d.state !== 'active');
  el.classList.remove('pending');
  if (d.default && !wasDefault && !el.classList.contains('entering')) {
    el.classList.remove('pulse'); el.offsetWidth; el.classList.add('pulse');
    setTimeout(() => el.classList.remove('pulse'), 950);
  }
  const gi = $('.gi', el);
  if (gi.dataset.form !== d.form) { gi.dataset.form = d.form; gi.innerHTML = ic(formIcon(d.form)); }
  $('.dev-name', el).textContent = title(d);
  $('.dev-sub', el).textContent = sub(d);
  $('.dev-text', el).dataset.tip = d.name;
  $('.b-default', el).classList.toggle('hide', !d.default);
  $('.b-comms', el).classList.toggle('hide', !d.comms);
  const st = $('.b-state', el);
  const stText = { disabled: 'Disabled', unplugged: 'Unplugged' }[d.state] || '';
  st.classList.toggle('hide', !stText);
  if (stText) st.textContent = stText;
  if (!recently('fav:' + d.id, 1500)) $('.star', el).classList.toggle('on', isFav(d));

  const active = d.state === 'active';
  $('.vol', el).style.display = active ? '' : 'none';
  $('.inactive-row', el).style.display = active ? 'none' : '';
  $('.st-text', el).textContent = d.state === 'disabled' ? 'Turned off in Windows' : 'Nothing plugged in';
  $('.enable', el).style.display = d.state === 'disabled' ? '' : 'none';

  const mute = $('.mute', el);
  const ico = $('.ico', mute);
  if (ico.dataset.flow !== d.flow) {
    ico.dataset.flow = d.flow;
    ico.innerHTML = d.flow === 'recording' ? ic('microphone', 'm-on') + ic('micoff', 'm-off') : ic('speakers', 'm-on') + ic('muted', 'm-off');
  }
  if (!levels.has(d.id)) levels.set(d.id, { peak: 0, vol: d.volume, muted: d.muted, shown: 0 });
  const L = levels.get(d.id);
  if (!recently('mute:' + d.id)) L.muted = d.muted;
  if (!recently('vol:' + d.id)) L.vol = d.volume;
}

async function makeDefault(d, roles) {
  // Optimistic: light the card up immediately, the backend event confirms.
  const grid = $('.cards');
  const el = grid && $$('.card', grid).find((c) => c.dataset.key === d.id);
  const both = roles === 'both' || (roles == null && settings().dual_switch);
  if (el && roles !== 'comms') {
    $$('.card', grid).forEach((c) => c !== el && c.classList.contains('is-default') && (c.classList.remove('is-default'), $('.b-default', c).classList.add('hide')));
    if (!el.classList.contains('is-default')) {
      el.classList.add('is-default', 'pending', 'pulse');
      setTimeout(() => el.classList.remove('pulse'), 950);
    }
    $('.b-default', el).classList.remove('hide');
  }
  if (el && (both || roles === 'comms')) {
    $$('.card', grid).forEach((c) => $('.b-comms', c).classList.toggle('hide', c !== el));
  }
  try {
    await invoke('set_default', { id: d.id, roles });
  } catch (e) {
    toast(`Couldn't switch to ${title(d)}: ${e}`, 'err');
    renderView(false);
  }
}

function deviceMenu(d, anchor) {
  const active = d.state === 'active';
  const inPrio = S.config[`priority_${d.flow}`].devices.some((r) => r.id === d.id);
  openMenu(anchor, [
    { header: title(d) },
    { label: 'Make default', icon: 'check', disabled: !active, run: () => makeDefault(d, 'default') },
    { label: 'Make default for calls', icon: 'phone', disabled: !active, run: () => makeDefault(d, 'comms') },
    { label: 'Make default for both', icon: 'sparkle', disabled: !active, run: () => makeDefault(d, 'both') },
    '-',
    { label: 'Add hotkey…', icon: 'keyboard', run: () => hotkeyEditor({ action: { type: 'switch', device: refOf(d), roles: settings().dual_switch ? 'both' : 'default' } }) },
    {
      label: inPrio ? 'In auto-switch list' : 'Add to auto-switch list', icon: 'auto', disabled: inPrio,
      run: () => {
        const p = S.config[`priority_${d.flow}`];
        call('set_priority', { flow: d.flow, enabled: p.enabled, devices: [...p.devices, refOf(d)] }, `Added to ${flowName(d.flow).toLowerCase()} auto-switch`);
      },
    },
    '-',
    d.state === 'disabled'
      ? { label: 'Enable device', icon: 'power', run: () => call('set_enabled', { id: d.id, enabled: true }, 'Device enabled') }
      : { label: 'Disable device', icon: 'power', danger: true, run: () => call('set_enabled', { id: d.id, enabled: false }, `${title(d)} disabled`) },
    { label: 'Windows sound panel', icon: 'external', run: () => invoke('open_sound_panel', { recording: d.flow === 'recording' }) },
  ]);
}

/* meters: smoothed with a peak-decay so they glide instead of flicker */
let rafQueued = false;
const setVar = (el, k, v) => { if (el.dataset[k] !== v) { el.dataset[k] = v; el.style.setProperty('--' + k, v); } };
function paintLevels() {
  rafQueued = false;
  if (page !== 'playback' && page !== 'recording') return;
  let falling = false;
  for (const el of $$('.card')) {
    const id = el.dataset.key;
    const L = levels.get(id);
    if (!L) continue;
    L.shown = Math.max(L.peak, (L.shown || 0) * 0.82);
    if (L.shown < 0.002) L.shown = 0;
    if (L.shown > L.peak) falling = true;
    const slider = $('.slider', el), input = $('input', slider);
    if (!recently('vol:' + id)) {
      const v = Math.round(L.vol * 100);
      if (+input.value !== v) input.value = v;
      const num = $('.vol-num', el);
      if (num.textContent !== String(v)) num.textContent = v;
      setVar(slider, 'val', v + '%');
    }
    const lvl = L.muted ? 0 : Math.sqrt(L.shown) * input.value;
    setVar(slider, 'lvl', lvl.toFixed(1) + '%');
    if (!recently('mute:' + id)) {
      const m = $('.mute', el);
      if (m.classList.contains('muted') !== !!L.muted) {
        m.classList.toggle('muted', !!L.muted);
        $('.vol', el).classList.toggle('muted-row', !!L.muted);
      }
      m.dataset.tip = L.muted ? 'Unmute' : 'Mute';
    }
  }
  // Levels only arrive when they change; keep animating the peak decay until it settles.
  if (falling && !rafQueued) { rafQueued = true; requestAnimationFrame(paintLevels); }
}

/* ------------------------------------------------------------------ hotkeys page */
function hkTitle(h) {
  const a = h.action;
  if (a.type === 'switch') return `Switch to ${a.device.desc || a.device.name}`;
  if (a.type === 'cycle') return `Cycle ${a.flow === 'recording' ? 'inputs' : 'outputs'}`;
  return `Mute / unmute default ${a.flow === 'recording' ? 'input' : 'output'}`;
}
function hkSub(h) {
  const a = h.action;
  if (a.type === 'switch') return [a.device.iface, rolesLabel(a.roles, a.device.flow)].filter(Boolean).join(' · ');
  if (a.type === 'cycle') {
    const favs = S.config.favourites.filter((f) => f.flow === a.flow).length;
    return `${favs ? `Through your ${favs} favourite${favs > 1 ? 's' : ''}` : 'Through all connected devices'} · ${rolesLabel(a.roles, a.flow)}`;
  }
  return 'Toggles mute on whatever is default right now';
}

function hkPill(enabled, inf) {
  if (!enabled) return '<span class="pill idle">Off</span>';
  if (inf.error) return `<span class="pill err" data-tip="${esc(inf.error)}">Conflict</span>`;
  if (!inf.connected) return '<span class="pill idle" data-tip="Will work again as soon as this device is connected">Not connected</span>';
  return '<span class="pill ok">Ready</span>';
}

function renderHotkeys(fresh) {
  const v = $('#view');
  const hk = S.config.hotkeys;
  const info = new Map(S.hotkeys.map((x) => [x.id, x]));
  // a refresh rebuilds the rows: only rows that were not on screen before play key-in
  const shown = new Set($$('.list .row', v).map((r) => r.dataset.id));
  const rows = hk.map((h, i) => {
    const inf = info.get(h.id) || {};
    const known = !fresh && shown.has(String(h.id));
    const pill = hkPill(h.enabled, inf);
    return `<div class="row ${h.enabled ? '' : 'off'} ${fresh ? 'rise' : ''} ${known ? 'known' : ''}" style="--i:${i}" data-key="${h.id}" data-id="${h.id}">
      ${gripBtn()}
      <div class="keys">${kbds(comboParts(h.mods, h.vk))}${h.mods ? '' : `<span class="kwarn" data-tip="No modifier key: while Switchboard runs, ${esc(vkName(h.vk))} only switches audio and no longer reaches other apps">${ic('alert')}</span>`}</div>
      <div class="rt"><b>${esc(hkTitle(h))}</b><span>${esc(hkSub(h))}</span></div>
      ${pill}
      <div class="tools">
        ${sw(h.enabled, 'data-act="toggle" data-tip="Enable or disable"')}
        <button class="ibtn" data-act="edit" data-tip="Edit">${ic('edit')}</button>
        <button class="ibtn danger" data-act="del" data-tip="Delete">${ic('trash')}</button>
      </div></div>`;
  }).join('');

  v.innerHTML = `<section class="page">
    <div class="page-head ${fresh ? 'rise' : ''}">
      <div><h1>Hotkeys</h1><p class="lead">Shortcuts work everywhere, even with Switchboard closed to the tray. Devices are matched by name, so replugging or power-cycling never breaks them.</p></div>
      <button class="btn primary" id="add-hk">${ic('plus')}Add hotkey</button>
    </div>
    ${hk.length ? `<div class="list">${rows}</div>` : `<div class="empty"><div><div class="art" style="margin:0 auto 16px">${ic('keyboard')}</div>
      <h3>No hotkeys yet</h3><p>Bind a key to jump straight to a device, cycle through your favourites, or mute your mic.</p>
      <button class="btn primary" id="add-hk2">${ic('plus')}Add your first hotkey</button></div></div>`}
  </section>`;
  $('#add-hk').onclick = () => hotkeyEditor(null);
  $('#add-hk2')?.addEventListener('click', () => hotkeyEditor(null));
  const listEl = $('.list', v);
  // touch: the refresh that follows the save waits until the drop's spring has settled
  if (listEl) sortable(listEl, '.row', { onDrop: (ids) => { touch('hk'); call('reorder_hotkeys', { ids: ids.map(Number) }); } });
  $$('.row', v).forEach((row) => {
    const h = hk.find((x) => x.id === +row.dataset.id);
    row.addEventListener('click', async (e) => {
      if (e.target.closest('.grip')) return;
      const act = e.target.closest('[data-act]')?.dataset.act;
      if (act === 'toggle') {
        const b = e.target.closest('.switch');
        const on = b.getAttribute('aria-checked') !== 'true';
        b.setAttribute('aria-checked', on);
        row.classList.toggle('off', !on);
        // the pill follows the switch now, not when the saved state comes back
        $('.pill', row).outerHTML = hkPill(on, S.hotkeys.find((x) => x.id === h.id) || {});
        touch('hk');
        call('save_hotkey', { hotkey: { ...h, enabled: on } });
      } else if (act === 'del') {
        touch('hk');
        await leave(row);
        call('delete_hotkey', { id: h.id }, 'Hotkey deleted');
      } else if (act === 'edit' || !e.target.closest('.tools, .pill')) {
        hotkeyEditor(h);
      }
    });
  });
}

function hotkeyEditor(h) {
  const dual = settings().dual_switch;
  const isNew = !h?.id;
  const st = {
    id: h?.id || 0,
    enabled: h?.enabled ?? true,
    mods: h?.mods || 0,
    vk: h?.vk || 0,
    type: h?.action?.type || 'switch',
    device: h?.action?.device || null,
    flow: h?.action?.flow || h?.action?.device?.flow || 'playback',
    roles: h?.action?.roles || (dual ? 'both' : 'default'),
  };
  let listening = false;

  const m = openModal(`
    <h2>${isNew ? 'New hotkey' : 'Edit hotkey'}</h2>
    <div class="field"><label>When I press</label>
      <div class="recorder" tabindex="0"><div class="keys"></div><span class="ph"></span></div>
      <div class="mods-row"><button class="chip" data-win><span class="ck"><svg viewBox="0 0 12 12"><path d="M2.5 6.2 5 8.5l4.5-5"/></svg></span>Include Windows key</button></div>
      <p class="hint" id="hk-hint"></p>
    </div>
    <div class="field"><label>Do this</label>${segHtml('type', [['switch', 'Switch to a device'], ['cycle', 'Cycle devices'], ['toggle_mute', 'Toggle mute']], st.type)}</div>
    <div class="field collapse" data-for="switch"><div class="inner"><label>Device</label><div class="picker"></div></div></div>
    <div class="field collapse" data-for="cycle toggle_mute"><div class="inner"><label>Which devices</label>${segHtml('flow', [['playback', 'Outputs'], ['recording', 'Inputs']], st.flow)}<p class="hint" id="flow-hint"></p></div></div>
    <div class="field collapse" data-for="switch cycle"><div class="inner"><label>Make it the</label>${segHtml('roles', [['both', 'Default + calls'], ['default', 'Default only'], ['comms', 'Calls only']], st.roles)}</div></div>
    <div class="modal-foot">
      <button class="btn ghost" id="hk-test" data-tip="Run this action once, right now">${ic('play')}Test</button>
      <span class="spacer"></span>
      <button class="btn" id="hk-cancel">Cancel</button>
      <button class="btn primary" id="hk-save">${isNew ? 'Add hotkey' : 'Save'}</button>
    </div>`, { onClose: () => { if (listening) invoke('suspend_hotkeys', { on: false }); } });
  const el = m.el;
  const rec = $('.recorder', el), hint = $('#hk-hint', el), winChip = $('[data-win]', el);

  const renderKeys = (mods = st.mods, vk = st.vk) => {
    const parts = comboParts(mods, vk);
    $('.keys', rec).innerHTML = kbds(parts);
    $('.ph', rec).textContent = listening ? (parts.length ? '' : 'Press a key combination…') : parts.length ? '' : 'Click here, then press keys';
    $('.rec-dot', rec)?.remove();
    if (listening) rec.insertAdjacentHTML('beforeend', '<span class="rec-dot"></span>');
    winChip.classList.toggle('on', !!(st.mods & 8));
  };
  const conflict = () => S.config.hotkeys.find((x) => x.id !== st.id && x.vk === st.vk && x.mods === st.mods && st.vk);
  const validate = () => {
    hint.className = 'hint';
    const c = conflict();
    if (c) { hint.classList.add('err'); hint.textContent = `Already used by "${hkTitle(c)}".`; }
    else if (st.vk && !st.mods) { hint.classList.add('warn'); hint.textContent = `No modifier key: ${vkName(st.vk)} will be taken over everywhere and stop doing its normal job in other apps.`; }
    else hint.textContent = '';
    $('#hk-save', el).disabled = !!c;
  };
  const startListen = () => {
    if (listening) return;
    listening = true;
    rec.classList.add('listening');
    invoke('suspend_hotkeys', { on: true });
    renderKeys(0, 0);
  };
  const stopListen = () => {
    if (!listening) return;
    listening = false;
    rec.classList.remove('listening');
    invoke('suspend_hotkeys', { on: false });
    renderKeys();
    validate();
  };
  const modsOf = (e) => (e.altKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.shiftKey ? 4 : 0) | (e.metaKey ? 8 : 0) | (st.mods & 8);
  rec.addEventListener('click', () => { rec.focus(); startListen(); });
  rec.addEventListener('focus', startListen);
  rec.addEventListener('blur', stopListen);
  const capture = (e) => {
    const vk = CODE_VK[e.code] ?? e.keyCode ?? 0;
    if (!vk || [16, 17, 18, 91, 92, 229].includes(vk)) return; // 229 = IME composition
    st.vk = vk;
    st.mods = modsOf(e);
    rec.blur();
  };
  rec.addEventListener('keydown', (e) => {
    if (!listening) return;
    e.preventDefault();
    e.stopPropagation();
    if (isModifier(e)) { renderKeys(modsOf(e), 0); return; }
    if (e.code === 'Escape' && !modsOf(e)) { rec.blur(); return; }
    if (e.code === 'PrintScreen') return; // only arrives on keyup
    capture(e);
  });
  rec.addEventListener('keyup', (e) => {
    if (!listening) return;
    e.preventDefault();
    if (e.code === 'PrintScreen') capture(e);
    else if (isModifier(e)) renderKeys(modsOf(e), 0);
  });
  winChip.addEventListener('click', () => { st.mods ^= 8; renderKeys(); validate(); });

  // device picker
  const picker = $('.picker', el);
  const renderPicker = () => {
    const groups = ['playback', 'recording'].map((f) => {
      const ds = S.devices.filter((d) => d.flow === f && d.state === 'active');
      const missing = st.device && st.device.flow === f && !ds.some((d) => d.id === st.device.id) ? [st.device] : [];
      const items = [...missing.map((d) => ({ ...d, missing: true, form: f === 'recording' ? 'microphone' : 'speakers' })), ...ds];
      if (!items.length) return '';
      return `<div class="ph">${flowName(f)}s</div>` + items.map((d) => `
        <button class="pick ${st.device?.id === d.id ? 'on' : ''}" data-id="${esc(d.id)}">
          <span class="pi">${ic(formIcon(d.form))}</span>
          <span class="pt"><b>${esc(d.desc || d.name)}</b><span>${esc(d.missing ? 'Not connected right now' : d.iface)}</span></span>
          <span class="radio"></span></button>`).join('');
    }).join('');
    picker.innerHTML = groups || '<p class="hint" style="padding:8px">No devices connected.</p>';
    $$('.pick', picker).forEach((b) => b.addEventListener('click', () => {
      const d = devById(b.dataset.id);
      if (d) st.device = refOf(d);
      $$('.pick', picker).forEach((x) => x.classList.toggle('on', x === b));
    }));
  };
  renderPicker();

  const flowHint = () => {
    const favs = S.config.favourites.filter((f) => f.flow === st.flow).length;
    $('#flow-hint', el).textContent = st.type === 'cycle'
      ? (favs ? `Cycles through your ${favs} favourite ${st.flow === 'recording' ? 'input' : 'output'}${favs > 1 ? 's' : ''} (★ on a device).` : 'No favourites yet, so it cycles through every connected device. Star devices to narrow it down.')
      : 'Mutes or unmutes whatever device is the default at that moment.';
  };
  const showFields = (animate = true) => {
    $$('.collapse', el).forEach((f) => {
      const open = f.dataset.for.split(' ').includes(st.type);
      if (!animate) f.style.transition = 'none';
      f.classList.toggle('closed', !open);
      if (!animate) { f.offsetWidth; f.style.transition = ''; }
    });
    flowHint();
    requestAnimationFrame(() => $$('.seg', el).forEach((s) => placeSeg(s, false)));
  };
  wireSeg($('[data-seg="type"]', el), (v) => { st.type = v; showFields(); });
  wireSeg($('[data-seg="flow"]', el), (v) => { st.flow = v; flowHint(); });
  wireSeg($('[data-seg="roles"]', el), (v) => { st.roles = v; });
  showFields(false);
  renderKeys();
  validate();

  const build = () => {
    const action = st.type === 'switch' ? { type: 'switch', device: st.device, roles: st.roles }
      : st.type === 'cycle' ? { type: 'cycle', flow: st.flow, roles: st.roles }
      : { type: 'toggle_mute', flow: st.flow };
    return { id: st.id, mods: st.mods, vk: st.vk, enabled: st.enabled, action };
  };
  const shake = () => { hint.classList.remove('shake'); hint.offsetWidth; hint.classList.add('shake'); };
  $('#hk-cancel', el).onclick = () => m.close();
  $('#hk-test', el).onclick = () => {
    if (st.type === 'switch' && !st.device) { hint.className = 'hint err'; hint.textContent = 'Pick a device first.'; return shake(); }
    invoke('test_hotkey', { hotkey: build() });
  };
  $('#hk-save', el).onclick = async () => {
    if (!st.vk) { hint.className = 'hint err'; hint.textContent = 'Click the box above and press the keys you want.'; rec.focus(); return shake(); }
    if (st.type === 'switch' && !st.device) { hint.className = 'hint err'; hint.textContent = 'Pick a device to switch to.'; return shake(); }
    try {
      const id = await call('save_hotkey', { hotkey: build() });
      m.close();
      if (page !== 'hotkeys') toast(`Hotkey ${comboParts(st.mods, st.vk).join(' + ')} added`, 'ok');
      setTimeout(() => {
        const err = S.hotkeys.find((x) => x.id === id)?.error;
        if (err) toast(`${comboParts(st.mods, st.vk).join(' + ')}: ${err}`, 'err');
      }, 300);
    } catch {}
  };
  if (isNew) setTimeout(() => rec.focus(), 350);
}

/* ------------------------------------------------------------------ auto-switch page */
function renderAuto(fresh) {
  const v = $('#view');
  const panel = (flow, i) => {
    const p = S.config[`priority_${flow}`];
    const rows = p.devices.map((r, k) => {
      const live = S.devices.some((d) => d.id === r.id && d.state === 'active');
      return `<div class="prow ${live ? 'live' : ''}" data-key="${esc(r.id)}">
        ${gripBtn()}
        <span class="rank">${k + 1}</span>
        <span class="pt"><b>${esc(r.desc || r.name)}</b><span>${esc(live ? 'Connected' : 'Not connected')} · ${esc(r.iface)}</span></span>
        <button class="ibtn danger" data-act="rm" data-k="${k}" data-tip="Remove">${ic('x')}</button>
      </div>`;
    }).join('');
    return `<div class="panel ${p.enabled ? 'on' : ''} ${fresh ? 'rise' : ''}" style="--i:${i + 1}" data-flow="${flow}">
      <div class="panel-head"><div class="pi">${ic(flow === 'recording' ? 'microphone' : 'speakers')}</div><h3>${flowName(flow)} priority</h3>${sw(p.enabled, 'data-act="enable" data-tip="Turn auto-switching on or off"')}</div>
      <p>When a device higher on this list connects, Switchboard switches to it. When the current one disconnects, it falls back to the next one that's connected.</p>
      <div class="prio">${rows || '<p class="hint" style="margin:0 0 4px">No devices yet. Add the ones you care about, best first.</p>'}</div>
      <button class="btn small" data-act="add">${ic('plus')}Add device</button>
    </div>`;
  };
  v.innerHTML = `<section class="page">
    <div class="page-head ${fresh ? 'rise' : ''}"><div><h1>Auto-switch</h1><p class="lead">Stop babysitting your audio. Rank your devices and Switchboard keeps the best connected one as the default, even when Windows picks something else.</p></div></div>
    <div class="cols">${panel('playback', 0)}${panel('recording', 1)}</div></section>`;

  $$('.panel', v).forEach((pn) => {
    const flow = pn.dataset.flow;
    const prio = () => S.config[`priority_${flow}`];
    const save = (enabled, devices) => {
      touch('prio');
      S.config[`priority_${flow}`] = { enabled, devices };
      call('set_priority', { flow, enabled, devices });
    };
    sortable($('.prio', pn), '.prow', {
      onLive: (rows) => rows.forEach((r, i) => ($('.rank', r).textContent = i + 1)),
      onDrop: (ids) => {
        const cur = prio().devices;
        save(prio().enabled, ids.map((id) => cur.find((r) => r.id === id)).filter(Boolean));
        clearTimeout(renderTimer);
        renderTimer = setTimeout(() => renderAuto(false), 480); // refresh indices once the drop settles
      },
    });
    pn.addEventListener('click', async (e) => {
      const b = e.target.closest('[data-act]');
      if (!b) return;
      const p = prio();
      const k = +b.dataset.k;
      const list = [...p.devices];
      switch (b.dataset.act) {
        case 'enable': {
          const on = b.getAttribute('aria-checked') !== 'true';
          b.setAttribute('aria-checked', on);
          pn.classList.toggle('on', on);
          save(on, list);
          if (on && !list.length) toast('Add a device to the list to start auto-switching', 'ok');
          break;
        }
        case 'rm': {
          // keep the row until flip() has measured where the others were, so they slide up
          // into its place instead of jumping
          await leave(b.closest('.prow'), 'leaving', true);
          list.splice(k, 1);
          save(p.enabled, list);
          flip(() => $$(`.panel[data-flow="${flow}"] .prow`), () => { clearTimeout(renderTimer); renderAuto(false); });
          break;
        }
        case 'add': {
          const avail = S.devices.filter((d) => d.flow === flow && d.state === 'active' && !list.some((r) => r.id === d.id));
          openMenu(b, avail.length
            ? [{ header: `Connected ${flowName(flow).toLowerCase()}s` }, ...avail.map((d) => ({
                label: title(d), hint: d.iface, icon: formIcon(d.form),
                run: () => { save(p.enabled, [...list, refOf(d)]); clearTimeout(renderTimer); renderAuto(false); },
              }))]
            : [{ label: 'Every connected device is already listed', icon: 'check', disabled: true, run() {} }]);
          break;
        }
      }
    });
  });
}

/* ------------------------------------------------------------------ settings page */
const SETTINGS = [
  ['Startup', [
    { k: 'start_with_windows', icon: 'rocket', t: 'Start with Windows', d: 'Runs quietly in the tray so your hotkeys always work.' },
    { k: 'show_on_login', icon: 'window', t: 'Open the window at sign-in', d: 'Otherwise it starts hidden in the tray.', dep: 'start_with_windows' },
  ]],
  ['Behaviour', [
    { k: 'dual_switch', icon: 'phone', t: 'Switch the calls device too', d: 'Clicking a device also makes it the default for Discord, Teams, Zoom and other communication apps.' },
    { k: 'close_to_tray', icon: 'tray', t: 'Keep running when the window closes', d: 'The close button sends Switchboard to the tray instead of quitting.' },
    { k: 'tray_click', icon: 'cycle', t: 'Clicking the tray icon', d: 'Right-click always opens the quick menu.', seg: [['window', 'Opens window'], ['cycle', 'Next output']] },
    { k: 'tray_middle_click', icon: 'cycle', t: 'Middle-click the tray icon to switch output', d: 'Steps through your favourite outputs, like the cycle hotkey.' },
    { k: 'tray_scroll_volume', icon: 'speakers', t: 'Scroll over the tray icon to change volume', d: 'Adjusts the default output in 2% steps. Only while the pointer is over the icon.' },
  ]],
  ['On-screen display', [
    { k: 'osd', icon: 'osd', t: 'Show a popup when switching', d: 'A small overlay when a hotkey or auto-switch changes devices. Stays hidden during fullscreen games.' },
    { k: 'osd_position', icon: 'osd', t: 'Popup position', d: 'On the monitor your mouse is on.', seg: [['bottom', 'Bottom'], ['top', 'Top']], dep: 'osd' },
  ]],
  ['Appearance', [
    { k: 'theme', icon: 'palette', t: 'Theme', d: 'Accent colour follows Windows.', seg: [['system', 'System'], ['dark', 'Dark'], ['light', 'Light']] },
    { k: 'window_mode', icon: 'window', t: 'Window', d: 'Compact is a narrow list for switching devices quickly.', seg: [['full', 'Full'], ['compact', 'Compact']] },
  ]],
];

function renderSettings(fresh) {
  const v = $('#view');
  if (fresh || !$('.settings-page', v)) {
    let gi = 0;
    v.innerHTML = `<section class="page settings-page">
      <div class="page-head rise"><div><h1>Settings</h1></div></div>
      ${SETTINGS.map(([g, items]) => `<div class="group rise" style="--i:${++gi}"><h3>${g}</h3>${items.map((it) => `
        <div class="set" data-k="${it.k}">
          <div class="si">${ic(it.icon)}</div>
          <div class="st"><b>${esc(it.t)}</b><span>${esc(it.d)}</span></div>
          ${it.seg ? segHtml(it.k, it.seg, settings()[it.k]) : sw(settings()[it.k])}
        </div>`).join('')}</div>`).join('')}
      <div class="group rise" style="--i:${++gi}"><h3>About</h3>
        <div class="set"><div class="si">${ic('info')}</div><div class="st"><b>Switchboard ${esc(S.version)}</b><span>Settings: ${esc(S.configPath)}</span></div>
          <button class="btn small" id="open-folder">${ic('folder')}Open folder</button>
          <button class="btn small danger" id="quit">${ic('power')}Quit</button></div>
      </div></section>`;
    $$('.set[data-k]', v).forEach((row) => {
      const k = row.dataset.k;
      const seg = $('.seg', row);
      const commit = (val) => {
        settings()[k] = val;
        touch('set');
        if (k === 'theme') applyTheme();
        syncSettings();
        invoke('save_settings', { settings: settings() });
      };
      if (seg) wireSeg(seg, commit);
      else $('.switch', row).addEventListener('click', (e) => {
        const b = e.currentTarget;
        const on = b.getAttribute('aria-checked') !== 'true';
        b.setAttribute('aria-checked', on);
        commit(on);
      });
    });
    $('#open-folder').onclick = () => invoke('open_data_folder');
    $('#quit').onclick = () => invoke('quit');
  }
  syncSettings();
}
function syncSettings() {
  for (const [, items] of SETTINGS) for (const it of items) {
    const row = $(`.set[data-k="${it.k}"]`);
    if (!row) continue;
    const val = settings()[it.k];
    if (it.seg) setSeg($('.seg', row), val);
    else $('.switch', row).setAttribute('aria-checked', !!val);
    if (it.dep) {
      const on = !!settings()[it.dep];
      row.style.opacity = on ? '' : '.45';
      row.style.pointerEvents = on ? '' : 'none';
    }
  }
}

/* ------------------------------------------------------------------ boot */
function onState() {
  if (drag) { stateDuringDrag = true; return; }
  applyTheme();
  renderChrome();
  if (page === 'playback' || page === 'recording') renderDevices(page, false);
  else if (page === 'settings') syncSettings();
  else scheduleRender();
}

async function boot() {
  $$('.ni').forEach((n) => (n.innerHTML = ic(n.dataset.icon)));
  $$('.nav-item[data-page]').forEach((b) => b.addEventListener('click', () => go(b.dataset.page)));
  $('#open-sound').onclick = () => invoke('open_sound_panel', { recording: page === 'recording' });
  $('#wmin').onclick = () => invoke('window_minimize');
  $('#wclose').onclick = () => invoke('window_close');

  document.addEventListener('contextmenu', (e) => e.preventDefault());
  document.addEventListener('keydown', (e) => {
    // App-like: no reload / find / print.
    if (e.key === 'F5' || (e.ctrlKey && ['r', 'f', 'p', 'g', 'u'].includes(e.key.toLowerCase()))) e.preventDefault();
    if (e.key === 'Escape') {
      if (openMenuEl) closeMenu();
      else if (modalStack.length && !$('.recorder.listening')) modalStack.at(-1).close();
    }
    if (e.ctrlKey && e.key >= '1' && e.key <= '5' && !modalStack.length) { e.preventDefault(); go(ORDER[+e.key - 1]); }
  });
  $('#view').addEventListener('scroll', closeMenu, { passive: true });

  for (let i = 0; i < 40 && !S; i++) {
    try { S = await invoke('get_state'); } catch { await sleep(100); }
  }
  applyTheme();
  moveIndicator(false);
  renderChrome();
  renderView(true);
  if (HASH === 'hotkeys-new') hotkeyEditor(null);

  await listen('state', (e) => { S = e.payload; onState(); });
  await listen('levels', (e) => {
    for (const [id, peak, vol, muted] of e.payload) {
      const L = levels.get(id) || { shown: 0 };
      L.peak = peak;
      if (!recently('vol:' + id)) L.vol = vol;
      if (!recently('mute:' + id)) L.muted = muted;
      levels.set(id, L);
    }
    if (!rafQueued) { rafQueued = true; requestAnimationFrame(paintLevels); }
  });
  const metering = () => invoke('set_metering', { on: !document.hidden });
  document.addEventListener('visibilitychange', metering);
  metering();

  requestAnimationFrame(() => requestAnimationFrame(async () => {
    await invoke('ui_ready');
    document.documentElement.classList.add('ready');
  }));
}
boot();
