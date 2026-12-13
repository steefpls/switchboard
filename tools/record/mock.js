/* Recording harness: a stateful stand-in for the Rust backend, so the real UI can run in a
 * headless browser with believable devices, live meters and instant responses. Injected by
 * compare.py before any page script runs. Not shipped in the app. */
(() => {
  'use strict';
  const MOD = { alt: 1, ctrl: 2, shift: 4, win: 8 };
  const guid = (n) => `{0.0.${n < 100 ? 0 : 1}.00000000}.{${(0x3f2a6b10 + n * 7919).toString(16)}-6c1e-4f6a-9d3b-${(0x5e7a00000000 + n * 104729).toString(16).padStart(12, '0')}}`;
  const dev = (n, flow, desc, iface, form, extra = {}) => ({
    id: guid(n), flow, name: `${desc} (${iface})`, desc, iface, state: 'active', form,
    default: false, comms: false, volume: 0.72, muted: false, ...extra,
  });
  const devices = [
    dev(1, 'playback', 'Headphones', 'Scarlett 2i2 USB', 'headphones', { default: true, volume: 0.64 }),
    dev(2, 'playback', 'Speakers', 'Realtek(R) Audio', 'speakers', { volume: 0.38 }),
    dev(3, 'playback', 'Headset Earphone', 'Arctis Nova 7', 'headset', { comms: true, volume: 0.81 }),
    dev(4, 'playback', 'LG ULTRAGEAR', 'NVIDIA High Definition Audio', 'display', { volume: 1 }),
    dev(5, 'playback', 'Digital Output', 'Realtek(R) Audio', 'digital', { state: 'disabled', volume: 1 }),
    dev(6, 'playback', 'Line Out', 'Realtek(R) Audio', 'line', { state: 'unplugged', volume: 0.5 }),
    dev(11, 'recording', 'Microphone', 'Scarlett 2i2 USB', 'microphone', { default: true, volume: 0.7 }),
    dev(12, 'recording', 'Headset Microphone', 'Arctis Nova 7', 'headset', { comms: true, volume: 0.9 }),
    dev(13, 'recording', 'Microphone Array', 'Realtek(R) Audio', 'microphone', { volume: 0.55 }),
    dev(14, 'recording', 'Stereo Mix', 'Realtek(R) Audio', 'line', { state: 'disabled', volume: 0.5 }),
  ];
  const D = (desc, iface) => devices.find((d) => d.desc === desc && d.iface === iface);
  const ref = (d) => ({ id: d.id, flow: d.flow, name: d.name, desc: d.desc, iface: d.iface });

  const cfg = {
    version: 1,
    settings: {
      start_with_windows: true, show_on_login: false, close_to_tray: true, dual_switch: true, osd: true,
      osd_position: 'bottom', tray_click: 'window', tray_middle_click: true, tray_scroll_volume: true, window_mode: 'full', show_disabled: false, show_unplugged: false, theme: 'dark',
    },
    hotkeys: [
      { id: 1, mods: MOD.ctrl | MOD.alt, vk: 0x31, enabled: true, action: { type: 'switch', device: ref(D('Headphones', 'Scarlett 2i2 USB')), roles: 'both' } },
      { id: 2, mods: MOD.ctrl | MOD.alt, vk: 0x32, enabled: true, action: { type: 'switch', device: ref(D('Speakers', 'Realtek(R) Audio')), roles: 'both' } },
      { id: 3, mods: MOD.ctrl | MOD.alt, vk: 0x4d, enabled: true, action: { type: 'toggle_mute', flow: 'recording' } },
      { id: 4, mods: MOD.ctrl | MOD.alt, vk: 0xc0, enabled: true, action: { type: 'cycle', flow: 'playback', roles: 'both' } },
    ],
    favourites: [ref(D('Headphones', 'Scarlett 2i2 USB')), ref(D('Speakers', 'Realtek(R) Audio')), ref(D('Headset Earphone', 'Arctis Nova 7'))],
    device_order: [],
    priority_playback: { enabled: true, devices: [ref(D('Headset Earphone', 'Arctis Nova 7')), ref(D('Headphones', 'Scarlett 2i2 USB')), ref(D('Speakers', 'Realtek(R) Audio'))] },
    priority_recording: { enabled: false, devices: [ref(D('Microphone', 'Scarlett 2i2 USB')), ref(D('Headset Microphone', 'Arctis Nova 7'))] },
  };

  const listeners = new Map();
  const emit = (name, payload) => (listeners.get(name) || []).forEach((cb) => cb({ event: name, payload }));
  const state = () => JSON.parse(JSON.stringify({
    devices, config: cfg, notice: window.__notice || null, mica: false, accent: '#7c6cff', version: '1.0.0',
    configPath: 'C:\\Users\\you\\AppData\\Roaming\\Switchboard\\config.json',
    hotkeys: cfg.hotkeys.map((h) => {
      const t = h.action.type === 'switch' ? devices.find((d) => d.id === h.action.device.id && d.state === 'active') : null;
      return { id: h.id, error: null, connected: h.action.type !== 'switch' || !!t, target: t ? t.name : null };
    }),
  }));
  let pushT = 0;
  const push = () => { clearTimeout(pushT); pushT = setTimeout(() => emit('state', state()), 35); };

  // Meters: music on the default output, speech bursts on the default input.
  let metering = false;
  const t0 = performance.now();
  setInterval(() => {
    if (!metering) return;
    const t = (performance.now() - t0) / 1000;
    const beat = Math.pow(Math.max(0, Math.sin(t * Math.PI * 2.1)), 6);
    const music = Math.min(1, 0.34 + 0.22 * Math.abs(Math.sin(t * 3.7)) + 0.28 * beat + 0.08 * Math.random());
    const talk = Math.sin(t * 0.9) > 0.1 ? Math.min(1, 0.12 + 0.45 * Math.abs(Math.sin(t * 9.3) * Math.sin(t * 2.2)) + 0.1 * Math.random()) : 0.02 * Math.random();
    emit('levels', devices.filter((d) => d.state === 'active').map((d) => {
      const p = d.muted ? 0 : d.default ? (d.flow === 'playback' ? music : talk) : d.comms && d.flow === 'playback' ? music * 0.15 : 0;
      return [d.id, p * d.volume ** 0.35, d.volume, d.muted];
    }));
  }, 50);

  const roleSel = (r) => r || (cfg.settings.dual_switch ? 'both' : 'default');
  const cmds = {
    get_state: () => state(),
    ui_ready: () => null,
    set_metering: ({ on }) => { metering = on; },
    set_default: ({ id, roles }) => {
      const d = devices.find((x) => x.id === id);
      const r = roleSel(roles);
      for (const x of devices.filter((x) => x.flow === d.flow)) {
        if (r !== 'comms') x.default = x === d;
        if (r !== 'default') x.comms = x === d;
      }
      push();
    },
    set_volume: ({ id, volume }) => { devices.find((x) => x.id === id).volume = volume; },
    set_mute: ({ id, muted }) => { devices.find((x) => x.id === id).muted = muted; push(); },
    set_enabled: ({ id, enabled }) => { devices.find((x) => x.id === id).state = enabled ? 'active' : 'disabled'; push(); },
    save_settings: ({ settings }) => { cfg.settings = settings; push(); },
    save_hotkey: ({ hotkey }) => {
      if (!hotkey.id) { hotkey.id = Math.max(0, ...cfg.hotkeys.map((h) => h.id)) + 1; cfg.hotkeys.push(hotkey); }
      else cfg.hotkeys[cfg.hotkeys.findIndex((h) => h.id === hotkey.id)] = hotkey;
      push();
      return hotkey.id;
    },
    delete_hotkey: ({ id }) => { cfg.hotkeys = cfg.hotkeys.filter((h) => h.id !== id); push(); },
    reorder_hotkeys: ({ ids }) => { cfg.hotkeys.sort((a, b) => ids.indexOf(a.id) - ids.indexOf(b.id)); push(); },
    set_device_order: ({ flow, ids }) => {
      const mine = ids.map((id) => devices.find((d) => d.id === id && d.flow === flow)).filter(Boolean);
      const others = devices.filter((d) => d.flow === flow && !mine.includes(d));
      const byFlow = (f) => (f === flow ? [...mine, ...others] : devices.filter((d) => d.flow === f));
      devices.splice(0, devices.length, ...byFlow('playback'), ...byFlow('recording'));
      push();
    },
    toggle_favourite: ({ id }) => {
      const i = cfg.favourites.findIndex((f) => f.id === id);
      if (i >= 0) cfg.favourites.splice(i, 1); else cfg.favourites.push(ref(devices.find((d) => d.id === id)));
      push();
    },
    set_priority: ({ flow, enabled, devices: list }) => { cfg[`priority_${flow}`] = { enabled, devices: list }; push(); },
    suspend_hotkeys: () => null,
    test_hotkey: () => null,
    dismiss_notice: () => null,
    osd_payload: () => window.__osdPayload || null,
  };
  window.__TAURI__ = {
    core: {
      invoke: async (cmd, args = {}) => {
        await new Promise((r) => setTimeout(r, 8));
        return cmds[cmd] ? cmds[cmd](args) : null;
      },
    },
    event: {
      listen: async (name, cb) => {
        if (!listeners.has(name)) listeners.set(name, []);
        listeners.get(name).push(cb);
        return () => listeners.set(name, listeners.get(name).filter((x) => x !== cb));
      },
    },
  };
  window.__mock = { emit, devices, cfg, push };

  /* ---------------------------------------------------------------- cursor + keycast overlays */
  const SVG = (inner, w = 32) => `<svg width="${w}" height="${w}" viewBox="0 0 32 32">${inner}</svg>`;
  const handPaths = (closed) => closed
    ? '<path d="M10 14v-2a2 2 0 0 1 4 0v1m0-1v-1a2 2 0 0 1 4 0v2m0-1a2 2 0 0 1 4 0v2m0 0a2 2 0 0 1 4 0v5a8 8 0 0 1-8 8h-2.2a7 7 0 0 1-5.2-2.3L7.2 20.4a2 2 0 0 1 2.9-2.8L12 19.5V15"/>'
    : '<path d="M14 15V6a2 2 0 0 1 4 0v8m0-1V9a2 2 0 0 1 4 0v6m0-3a2 2 0 0 1 4 0v6a8 8 0 0 1-8 8h-2.2a7 7 0 0 1-5.2-2.3l-4.4-4.9a2 2 0 0 1 2.9-2.8L14 20V10a2 2 0 0 0-4 0"/>';
  const hand = (closed) => SVG(`<g fill="#fff" stroke="#111" stroke-width="1.6" stroke-linejoin="round" stroke-linecap="round" transform="translate(-2 -1)">${handPaths(closed)}</g>`);
  const CURSORS = {
    default: { svg: SVG('<path d="M5 3.5v20.2l5.1-4.8 3.3 7.6 3.6-1.6-3.2-7.4H21z" fill="#fff" stroke="#111" stroke-width="1.5" stroke-linejoin="round"/>'), hx: 5, hy: 3.5 },
    grab: { svg: hand(false), hx: 14, hy: 10 },
    grabbing: { svg: hand(true), hx: 14, hy: 12 },
  };
  const css = `
    #__cur { position: fixed; left: 0; top: 0; z-index: 2147483647; pointer-events: none; will-change: transform;
      filter: drop-shadow(0 2px 3px rgba(0,0,0,.35)); }
    #__cur > div { transition: transform .12s cubic-bezier(.34,1.56,.64,1); transform-origin: 6px 4px; }
    #__cur.down > div { transform: scale(.86); }
    .__ring { position: fixed; z-index: 2147483646; pointer-events: none; width: 34px; height: 34px; margin: -17px 0 0 -17px;
      border-radius: 50%; border: 2px solid rgba(156,145,255,.9); background: rgba(124,108,255,.16);
      animation: __ring .55s cubic-bezier(.16,1,.3,1) forwards; }
    @keyframes __ring { from { transform: scale(.3); opacity: 1; } to { transform: scale(1.25); opacity: 0; } }
    #__keys { position: fixed; left: 50%; bottom: 22px; z-index: 2147483645; pointer-events: none; display: flex; gap: 6px;
      align-items: center; padding: 8px 10px; border-radius: 14px; background: rgba(18,18,24,.82);
      box-shadow: 0 0 0 1px rgba(255,255,255,.1), 0 12px 32px rgba(0,0,0,.45); backdrop-filter: blur(12px);
      font: 600 13px "Segoe UI Variable Text", "Segoe UI", sans-serif; color: #fff;
      transform: translate(-50%, 14px) scale(.94); opacity: 0; transition: transform .35s cubic-bezier(.34,1.56,.64,1), opacity .25s; }
    #__keys.show { transform: translate(-50%, 0) scale(1); opacity: 1; }
    #__keys kbd { font: inherit; min-width: 14px; text-align: center; padding: 4px 9px; border-radius: 7px;
      background: linear-gradient(#3a3a46, #2c2c36); box-shadow: inset 0 -2px 0 rgba(0,0,0,.35), 0 0 0 1px rgba(255,255,255,.08); }
    #__keys i { font-style: normal; opacity: .45; }`;
  const NAMES = { Control: 'Ctrl', Meta: 'Win', ' ': 'Space', Escape: 'Esc', ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→' };
  const install = () => {
    if (document.getElementById('__cur') || !window.__recording) return;
    const st = document.createElement('style'); st.textContent = css; document.head.appendChild(st);
    const cur = document.createElement('div'); cur.id = '__cur'; cur.innerHTML = '<div></div>'; cur.style.display = 'none';
    document.body.appendChild(cur);
    let kind = '';
    const setKind = (k) => {
      const c = CURSORS[k] || CURSORS.default;
      if (k === kind) return;
      kind = k;
      cur.firstElementChild.innerHTML = c.svg;
      cur.firstElementChild.style.margin = `${-c.hy}px 0 0 ${-c.hx}px`;
    };
    setKind('default');
    const move = (e) => {
      cur.style.display = '';
      cur.style.transform = `translate(${e.clientX}px, ${e.clientY}px)`;
      const c = getComputedStyle(e.target instanceof Element ? e.target : document.body).cursor;
      setKind(c === 'grab' || c === 'grabbing' ? c : 'default');
    };
    addEventListener('pointermove', move, true);
    addEventListener('pointerdown', (e) => {
      move(e);
      cur.classList.add('down');
      const r = document.createElement('i'); r.className = '__ring';
      r.style.left = e.clientX + 'px'; r.style.top = e.clientY + 'px';
      document.body.appendChild(r); setTimeout(() => r.remove(), 700);
    }, true);
    addEventListener('pointerup', (e) => { cur.classList.remove('down'); move(e); }, true);

    const keys = document.createElement('div'); keys.id = '__keys'; document.body.appendChild(keys);
    let hideT = 0;
    addEventListener('keydown', (e) => {
      if (!window.__keycast || e.repeat) return;
      const parts = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Win'].filter(Boolean);
      if (!['Control', 'Alt', 'Shift', 'Meta'].includes(e.key)) parts.push(NAMES[e.key] || (e.key.length === 1 ? e.key.toUpperCase() : e.key));
      keys.innerHTML = parts.map((p) => `<kbd>${p}</kbd>`).join('<i>+</i>');
      keys.classList.add('show');
      clearTimeout(hideT);
    }, true);
    addEventListener('keyup', () => { clearTimeout(hideT); hideT = setTimeout(() => keys.classList.remove('show'), 900); }, true);
  };
  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', install); else install();
})();
