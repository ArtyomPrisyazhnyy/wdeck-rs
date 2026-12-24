/* Wdeck-rs front-end. Talks to the Rust side through Tauri commands. */
(() => {
  'use strict';

  const tauri = window.__TAURI__;
  const invoke = tauri ? tauri.core.invoke : async () => { throw new Error('Tauri IPC unavailable'); };

  // Minimal stroke icons (24 grid), drawn inline.
  const I = {
    folder: '<path d="M3.5 7a2 2 0 0 1 2-2h3.6l2 2h7.4a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>',
    multi: '<rect x="3.5" y="3.5" width="7" height="7" rx="1.8"/><rect x="13.5" y="3.5" width="7" height="7" rx="1.8"/><rect x="3.5" y="13.5" width="7" height="7" rx="1.8"/><path d="M17 13.5v7M13.5 17h7"/>',
    keyboard: '<rect x="2.8" y="6" width="18.4" height="12" rx="2.2"/><path d="M6.5 9.5h.01M10 9.5h.01M13.5 9.5h.01M17 9.5h.01M6.5 12.5h.01M17 12.5h.01M9 15h6"/>',
    rocket: '<path d="M12 3c3 2 4.5 5.3 4.5 9l-2 2.5h-5L7.5 12C7.5 8.3 9 5 12 3z"/><circle cx="12" cy="9.5" r="1.6"/><path d="M7.5 13.5L5 16l.5 3 3-1.5M16.5 13.5L19 16l-.5 3-3-1.5"/>',
    globe: '<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.5 2.4 3.6 5.2 3.6 8.5s-1.1 6.1-3.6 8.5c-2.5-2.4-3.6-5.2-3.6-8.5S9.5 5.9 12 3.5z"/>',
    volup: '<path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4z"/><path d="M15 9a4 4 0 0 1 0 6M17.5 6.5a7.5 7.5 0 0 1 0 11"/>',
    voldown: '<path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4z"/><path d="M15.5 12h5"/>',
    mute: '<path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4z"/><path d="M15.5 9.5l5 5M20.5 9.5l-5 5"/>',
    moon: '<path d="M19.5 14.5A8 8 0 0 1 9.5 4.5a8 8 0 1 0 10 10z"/>',
    power: '<path d="M12 3.5v8"/><path d="M6.7 6.7a7.5 7.5 0 1 0 10.6 0"/>',
    speaker: '<rect x="6" y="3" width="12" height="18" rx="2.5"/><circle cx="12" cy="14" r="3.2"/><circle class="fill" cx="12" cy="6.8" r="1"/>',
    toggle: '<rect x="2.8" y="7" width="18.4" height="10" rx="5"/><circle cx="15.5" cy="12" r="2.8"/>',
    film: '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><path d="M8 4.5v15M16 4.5v15M3.5 9.5H8M3.5 14.5H8M16 9.5h4.5M16 14.5h4.5"/>',
    record: '<circle cx="12" cy="12" r="8.5"/><circle class="fill" cx="12" cy="12" r="4"/>',
    stream: '<circle cx="12" cy="12" r="2"/><path d="M8.2 8.2a5.4 5.4 0 0 0 0 7.6M15.8 8.2a5.4 5.4 0 0 1 0 7.6M5.4 5.4a9.3 9.3 0 0 0 0 13.2M18.6 5.4a9.3 9.3 0 0 1 0 13.2"/>',
    mic: '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11.5a6.5 6.5 0 0 0 13 0M12 18v3"/>',
    home: '<path d="M4 11l8-7 8 7v8.5a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 19.5z"/><path d="M9.5 21v-6h5v6"/>',
    eye: '<path d="M2.5 12S6 5.5 12 5.5 21.5 12 21.5 12 18 18.5 12 18.5 2.5 12 2.5 12z"/><circle cx="12" cy="12" r="3"/>',
    tempup: '<path d="M10 13.5V5.5a2 2 0 0 1 4 0v8a4 4 0 1 1-4 0z"/><path d="M17.5 6.5h4M19.5 4.5v4"/>',
    tempdown: '<path d="M10 13.5V5.5a2 2 0 0 1 4 0v8a4 4 0 1 1-4 0z"/><path d="M17.5 6.5h4"/>',
    headphones: '<path d="M4 14v-2a8 8 0 0 1 16 0v2"/><rect x="3" y="13.5" width="4.5" height="6.5" rx="1.8"/><rect x="16.5" y="13.5" width="4.5" height="6.5" rx="1.8"/>',
    phoneoff: '<path d="M4 15.5c5-4.3 11-4.3 16 0l-2.2 2.6-3.3-1.6.3-2.2a9 9 0 0 0-5.6 0l.3 2.2-3.3 1.6z"/><path d="M3.5 3.5l17 17"/>',
    prev: '<path d="M6 5.5v13"/><path d="M18 5.5l-9 6.5 9 6.5z"/>',
    play: '<path d="M8 5.5v13l10-6.5z"/>',
    next: '<path d="M18 5.5v13"/><path d="M6 5.5l9 6.5-9 6.5z"/>',
    appvol: '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><path d="M3.5 8.5h17"/><path d="M8 13.5h2l2.5-2v5l-2.5-2H8z"/>',
    pointer: '<path d="M9.5 11.5V5.2a1.7 1.7 0 0 1 3.4 0v5.6l4.4.9a2 2 0 0 1 1.6 2.2l-.6 4.6a2.4 2.4 0 0 1-2.4 2H11a2.4 2.4 0 0 1-1.9-.9l-3.4-4.4a1.6 1.6 0 0 1 2.4-2.1z"/>',
    music: '<path d="M9 17.5V6l10-2v11"/><circle cx="6.8" cy="17.5" r="2.3"/><circle cx="16.8" cy="15" r="2.3"/>',
    chat: '<path d="M4 5.5h16v10H9l-5 4z"/>',
    plug: '<path d="M9 3.5v5M15 3.5v5M7 8.5h10v2a5 5 0 0 1-10 0zM12 15.5v5"/>',
  };
  const icon = (name) => '<svg viewBox="0 0 24 24" aria-hidden="true">' + (I[name] || I.keyboard) + '</svg>';

  // Action catalogue mirrors the official toolbox (types are the config "type" values).
  const CATEGORIES = [
    { name: 'Global Control', icon: 'pointer', items: [
      { type: 'folder', label: 'Folder', title: 'FOLDER', color: '#1e1e24', icon: 'folder' },
      { type: 'multi', label: 'Multi-Action', title: 'MACRO', color: '#ec4899', icon: 'multi' },
      { type: 'hotkey', label: 'Hotkey', title: 'KEY', color: '#508aa8', icon: 'keyboard', value: 'Shortcut, e.g. ctrl+shift+m' },
      { type: 'open', label: 'Launch', title: 'APP', color: '#10b981', icon: 'rocket', value: 'Program or file path' },
      { type: 'url', label: 'Website', title: 'WEB', color: '#7fa3bb', icon: 'globe', value: 'https://' },
      { type: 'sys_vol_up', label: 'Vol Up', title: 'VOL+', color: '#f59e0b', icon: 'volup' },
      { type: 'sys_vol_down', label: 'Vol Down', title: 'VOL-', color: '#f59e0b', icon: 'voldown' },
      { type: 'sys_mute', label: 'Mute', title: 'MUTE', color: '#ef4444', icon: 'mute' },
      { type: 'sys_sleep', label: 'Sleep', title: 'SLEEP', color: '#64748b', icon: 'moon' },
      { type: 'sys_shutdown', label: 'Shutdown', title: 'SHUTDOWN', color: '#ef4444', icon: 'power' },
      { type: 'sys_audio_switch', label: 'Audio Output', title: '', color: '#0ea5e9', icon: 'speaker' },
      { type: 'toggle', label: 'Toggle', title: 'OFF', color: '#64748b', icon: 'toggle' },
    ] },
    { name: 'OBS Studio', icon: 'film', items: [
      { type: 'obs_scene', label: 'Scene', title: '', color: '#7fa3bb', icon: 'film', value: 'Scene name' },
      { type: 'obs_record', label: 'Record', title: '', color: '#ef4444', icon: 'record' },
      { type: 'obs_stream', label: 'Stream', title: '', color: '#ef4444', icon: 'stream' },
      { type: 'obs_mute', label: 'Mute Source', title: '', color: '#7fa3bb', icon: 'mic', value: 'Source name' },
    ] },
    { name: 'Home Assistant', icon: 'home', items: [
      { type: 'ha_toggle', label: 'Switch', title: '', color: '#7fa3bb', icon: 'toggle', value: 'entity_id' },
      { type: 'ha_state', label: 'Show state', title: '', color: '#7fa3bb', icon: 'eye', value: 'entity_id' },
      { type: 'ha_temp_up', label: 'Temp +', title: '', color: '#7fa3bb', icon: 'tempup', value: 'climate entity_id' },
      { type: 'ha_temp_down', label: 'Temp −', title: '', color: '#7fa3bb', icon: 'tempdown', value: 'climate entity_id' },
    ] },
    { name: 'Discord Control', icon: 'chat', items: [
      { type: 'sys_discord_mute', label: 'Mic Mute', title: 'MIC', color: '#508aa8', icon: 'mic' },
      { type: 'sys_discord_deaf', label: 'Deafen', title: 'DEAF', color: '#508aa8', icon: 'headphones' },
      { type: 'sys_discord_voice', label: 'Voice Chat', title: '', color: '#508aa8', icon: 'chat' },
      { type: 'sys_discord_leave', label: 'Leave', title: 'QUIT', color: '#ef4444', icon: 'phoneoff' },
    ] },
    { name: 'Media Control', icon: 'music', items: [
      { type: 'spot_prev', label: 'Back', title: 'PREV', color: '#1db954', icon: 'prev' },
      { type: 'spot_play', label: 'Play', title: 'PLAY', color: '#1db954', icon: 'play' },
      { type: 'spot_next', label: 'Next', title: 'NEXT', color: '#1db954', icon: 'next' },
    ] },
    { name: 'App Volume Mixer', icon: 'appvol', items: [
      { type: 'app_vol_up', label: 'App Vol Up', title: 'VOL +', color: '#3b82f6', icon: 'volup', value: 'Process name, e.g. spotify.exe' },
      { type: 'app_vol_down', label: 'App Vol Down', title: 'VOL -', color: '#3b82f6', icon: 'voldown', value: 'Process name, e.g. spotify.exe' },
      { type: 'app_vol_mute', label: 'App Mute', title: 'MUTE', color: '#ef4444', icon: 'mute', value: 'Process name, e.g. spotify.exe' },
      { type: 'app_vol_status', label: 'App Vol Status', title: 'STATUS', color: '#7fa3bb', icon: 'appvol', value: 'Process name, e.g. spotify.exe' },
    ] },
  ];
  const ACTIONS = new Map();
  CATEGORIES.forEach((c) => c.items.forEach((a) => ACTIONS.set(a.type, a)));
  const VALUE_TYPES = new Set(['hotkey', 'open', 'url', 'obs_scene', 'obs_mute', 'ha_toggle', 'ha_state', 'ha_temp_up', 'ha_temp_down', 'app_vol_up', 'app_vol_down', 'app_vol_mute', 'app_vol_status', 'multi', 'folder', 'toggle']);

  const $ = (id) => document.getElementById(id);
  const state = {
    deck: null,
    info: null,
    ports: [],
    pickedPort: null,
    connectedPort: null,
    probing: false,
  };

  let toastTimer = 0;
  function toast(text) {
    const el = $('toast');
    el.textContent = text;
    el.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { el.hidden = true; }, 2600);
  }

  function currentPage() {
    if (!state.deck) return null;
    return state.deck.pages.find((p) => p.id === state.deck.current_page) || state.deck.pages[0];
  }

  // ---------- actions library ----------
  function renderActions(filter = '') {
    const q = filter.trim().toLowerCase();
    const list = $('actions-list');
    list.innerHTML = '';
    let shown = 0;
    for (const cat of CATEGORIES) {
      const items = cat.items.filter((a) => !q || a.label.toLowerCase().includes(q) || a.type.includes(q) || cat.name.toLowerCase().includes(q));
      if (!items.length) continue;
      shown += items.length;
      const wrap = document.createElement('div');
      wrap.className = 'category';
      wrap.innerHTML = '<div class="category-title">' + icon(cat.icon) + '<span></span></div><div class="action-grid"></div>';
      wrap.querySelector('.category-title span').textContent = cat.name;
      const grid = wrap.querySelector('.action-grid');
      for (const a of items) {
        const el = document.createElement('div');
        el.className = 'action-item';
        el.draggable = true;
        el.dataset.type = a.type;
        el.title = a.label;
        el.innerHTML = '<span class="action-icon" style="--tile-color:' + a.color + '">' + icon(a.icon) + '</span><span></span>';
        el.lastElementChild.textContent = a.label;
        el.addEventListener('dragstart', (e) => {
          e.dataTransfer.setData('text/wdeck-action', a.type);
          e.dataTransfer.effectAllowed = 'copy';
        });
        el.addEventListener('dblclick', () => assignAction(state.deck && state.deck.selected_key, a.type));
        grid.appendChild(el);
      }
      list.appendChild(wrap);
    }
    $('actions-empty').hidden = shown > 0;
  }

  // ---------- deck ----------
  function keyInner(key) {
    if (!key) return '<span class="key-plus">+</span>';
    const a = ACTIONS.get(key.type);
    const title = key.title || '';
    return '<div class="key-content"><span class="key-icon">' + icon(a ? a.icon : 'keyboard') + '</span>' +
      (title ? '<span class="key-title"></span>' : '') + '</div>';
  }

  function paintKey(el, key) {
    el.innerHTML = keyInner(key);
    el.classList.toggle('empty', !key);
    if (key) {
      el.style.setProperty('--cell-color', key.color || 'var(--border)');
      const t = el.querySelector('.key-title');
      if (t) t.textContent = key.title || '';
    } else {
      el.style.removeProperty('--cell-color');
    }
  }

  function renderGrid() {
    const page = currentPage();
    const grid = $('grid');
    if (!grid.children.length) {
      for (let i = 0; i < 15; i++) {
        const el = document.createElement('div');
        el.className = 'key';
        el.dataset.index = String(i);
        el.addEventListener('click', () => selectKey(i));
        el.addEventListener('dragover', (e) => { e.preventDefault(); el.classList.add('drag-over'); });
        el.addEventListener('dragleave', () => el.classList.remove('drag-over'));
        el.addEventListener('drop', (e) => {
          e.preventDefault();
          el.classList.remove('drag-over');
          const type = e.dataTransfer.getData('text/wdeck-action');
          if (type) assignAction(i, type);
        });
        grid.appendChild(el);
      }
    }
    Array.from(grid.children).forEach((el, i) => {
      paintKey(el, page ? page.keys[i] : null);
      el.classList.toggle('active', state.deck && state.deck.selected_key === i);
    });
  }

  async function selectKey(i) {
    try {
      const next = state.deck.selected_key === i ? null : i;
      state.deck = await invoke('select_key', { index: next });
      renderAll();
    } catch (e) { toast(String(e)); }
  }

  async function assignAction(index, type) {
    if (index === null || index === undefined) { toast('Select a key first, or drag the action onto a key.'); return; }
    const a = ACTIONS.get(type);
    if (!a) return;
    const page = currentPage();
    const prev = page.keys[index] || {};
    const key = Object.assign({}, prev, { type, color: a.color, title: a.title, value: prev.type === type ? (prev.value || '') : '' });
    try {
      state.deck = await invoke('update_key', { index, key, page: page.id });
      if (state.deck.selected_key !== index) state.deck = await invoke('select_key', { index });
      renderAll();
    } catch (e) { toast(String(e)); }
  }

  async function clearKey(index) {
    const page = currentPage();
    try {
      state.deck = await invoke('update_key', { index, key: null, page: page.id });
      renderAll();
    } catch (e) { toast(String(e)); }
  }

  // ---------- pages ----------
  function renderPages() {
    if (!state.deck) return;
    const page = currentPage();
    $('page-name').textContent = page ? page.name : 'Main page';
    const dd = $('page-dropdown');
    dd.innerHTML = '';
    for (const p of state.deck.pages) {
      const b = document.createElement('button');
      b.className = 'dropdown-item' + (p.id === state.deck.current_page ? ' active' : '');
      b.textContent = p.name;
      b.addEventListener('click', async () => {
        closeDropdowns();
        try { state.deck = await invoke('select_page', { page: p.id }); renderAll(); } catch (e) { toast(String(e)); }
      });
      dd.appendChild(b);
    }
    const add = document.createElement('button');
    add.className = 'dropdown-item';
    add.textContent = '+ Add page';
    add.addEventListener('click', async () => {
      closeDropdowns();
      try { state.deck = await invoke('add_page'); renderAll(); } catch (e) { toast(String(e)); }
    });
    dd.appendChild(add);
  }

  // ---------- inspector ----------
  function fillTypeSelect() {
    const sel = $('f-type');
    sel.innerHTML = '';
    for (const cat of CATEGORIES) {
      const g = document.createElement('optgroup');
      g.label = cat.name;
      for (const a of cat.items) {
        const o = document.createElement('option');
        o.value = a.type;
        o.textContent = a.label;
        g.appendChild(o);
      }
      sel.appendChild(g);
    }
  }

  function renderInspector() {
    const page = currentPage();
    const idx = state.deck ? state.deck.selected_key : null;
    const show = idx !== null && idx !== undefined && page;
    $('insp-placeholder').hidden = !!show;
    $('insp-main').hidden = !show;
    if (!show) return;
    const key = page.keys[idx];
    const a = key ? ACTIONS.get(key.type) : null;
    $('ki-title').textContent = key ? (a ? a.label : key.type) : 'Empty key';
    $('ki-desc').textContent = page.name + ' · key ' + idx + ' · row ' + (Math.floor(idx / 5) + 1) + ', column ' + ((idx % 5) + 1);
    paintKey($('insp-preview'), key);
    $('insp-preview').classList.remove('active');
    const badge = $('ki-badge');
    badge.innerHTML = icon(key ? (a ? a.icon : 'keyboard') : 'keyboard');
    badge.style.setProperty('--cell-color', key && key.color ? key.color : 'var(--border)');

    const sel = $('f-type');
    if (key && !ACTIONS.has(key.type) && !sel.querySelector('option[value="' + CSS.escape(key.type) + '"]')) {
      const o = document.createElement('option');
      o.value = key.type;
      o.textContent = key.type;
      sel.appendChild(o);
    }
    sel.value = key ? key.type : '';
    const color = key && /^#[0-9a-f]{6}$/i.test(key.color) ? key.color : '#7fa3bb';
    $('f-color-picker').value = color;
    $('f-color').value = key ? key.color : '';
    $('f-title').value = key ? key.title : '';
    $('f-value').value = key ? key.value : '';
    $('field-value').hidden = !(key && VALUE_TYPES.has(key.type));
    $('f-value-label').textContent = a && a.value ? a.value : 'What it does';
    for (const id of ['f-type', 'f-color', 'f-color-picker', 'f-title', 'f-value']) $(id).disabled = !key;
    $('btn-clear').disabled = !key;
  }

  async function patchSelected(patch) {
    const idx = state.deck.selected_key;
    const page = currentPage();
    if (idx === null || idx === undefined || !page) return;
    const key = page.keys[idx];
    if (!key) return;
    try {
      state.deck = await invoke('update_key', { index: idx, key: Object.assign({}, key, patch), page: page.id });
      renderGrid();
      renderInspector();
    } catch (e) { toast(String(e)); }
  }

  // ---------- device ----------
  function setConn(kind, text) {
    for (const el of [$('conn-dot'), $('device-dot')]) {
      el.classList.remove('connected', 'busy', 'failed');
      if (kind) el.classList.add(kind);
    }
    $('conn-dot').title = text;
  }

  async function refreshPorts() {
    try {
      state.ports = await invoke('list_ports');
    } catch (e) {
      state.ports = [];
      toast('Cannot list serial ports: ' + e);
    }
    if (!state.pickedPort || !state.ports.some((p) => p.name === state.pickedPort)) {
      const manual = state.info && state.info.manual_port;
      const usb = state.ports.find((p) => p.usb);
      state.pickedPort = (manual && state.ports.some((p) => p.name === manual)) ? manual : (usb ? usb.name : (state.ports[0] ? state.ports[0].name : null));
    }
    renderPorts();
  }

  function renderPorts() {
    const list = $('port-list');
    list.innerHTML = '';
    if (!state.ports.length) {
      const p = document.createElement('div');
      p.className = 'dropdown-item';
      p.textContent = 'No serial ports found';
      list.appendChild(p);
    }
    for (const p of state.ports) {
      const b = document.createElement('button');
      b.className = 'dropdown-item' + (p.name === state.pickedPort ? ' picked' : '');
      const meta = [p.product, p.vid_pid, p.usb ? null : p.kind].filter(Boolean).join(' · ');
      b.innerHTML = '<span class="pick"></span><span></span><span class="meta"></span>';
      b.children[1].textContent = p.name;
      b.children[2].textContent = meta;
      b.addEventListener('click', () => { state.pickedPort = p.name; renderPorts(); });
      list.appendChild(b);
    }
    $('btn-connect').disabled = !state.pickedPort || state.probing;
  }

  async function connect() {
    if (!state.pickedPort || state.probing) return;
    state.probing = true;
    renderPorts();
    setConn('busy', 'Probing ' + state.pickedPort + '…');
    $('device-label').textContent = state.pickedPort + ' · probing';
    const log = $('probe-log');
    log.hidden = false;
    log.textContent = 'Opening ' + state.pickedPort + ' at 250000 baud, sending PING…';
    try {
      const r = await invoke('probe_port', { port: state.pickedPort });
      const lines = [];
      if (r.error) lines.push('Error: ' + r.error);
      lines.push(...r.lines);
      lines.push((r.wdeck ? 'Wdeck answered PONG_WDECK_DIY' : 'No PONG_WDECK_DIY received') + ' (' + r.elapsed_ms + ' ms)');
      log.textContent = lines.join('\n');
      if (r.wdeck) {
        state.connectedPort = r.port;
        setConn('connected', 'Connected on ' + r.port);
        $('device-label').textContent = r.port + ' · Wdeck';
      } else {
        state.connectedPort = null;
        setConn(r.error ? 'failed' : null, r.error || 'No Wdeck on ' + r.port);
        $('device-label').textContent = r.port + (r.error ? ' · busy/unavailable' : ' · no reply');
      }
    } catch (e) {
      log.textContent = 'Error: ' + e;
      setConn('failed', String(e));
    } finally {
      state.probing = false;
      renderPorts();
    }
  }

  // ---------- views ----------
  const VIEWS = {
    devices: ['Devices', 'Device list, flashing and the DIY setup guide will live here.'],
    layouts: ['Layouts', 'Page overview, smart profiles and preset library will live here.'],
    settings: ['Settings', 'General settings, audio devices, brightness and appearance.'],
    discord: ['Discord', 'Discord integration settings.'],
    firmware: ['Firmware and serial console', 'Flashing the stock Wdeck firmware and a serial console.'],
    about: ['About', 'Wdeck-rs — a Rust + Tauri port of the Wdeck host app.'],
  };

  function showView(view) {
    document.querySelectorAll('.nav-btn').forEach((b) => b.classList.toggle('active', b.dataset.view === view));
    const editor = view === 'editor';
    document.querySelector('.workspace').hidden = !editor;
    $('view-panel').hidden = editor;
    if (!editor) {
      const [title, text] = VIEWS[view] || [view, ''];
      $('view-title').textContent = title;
      $('view-text').textContent = text;
      const extra = $('view-extra');
      extra.innerHTML = '';
      if (view === 'about' || view === 'settings') {
        const dl = document.createElement('dl');
        dl.className = 'kv';
        const rows = [
          ['Platform', state.deck ? state.deck.platform : ''],
          ['Version', state.info ? state.info.version : ''],
          ['Profile file', state.deck ? state.deck.config_path : ''],
          ['Imported from Wdeck', state.deck && state.deck.imported_from_wdeck ? 'yes (first start)' : 'no'],
        ];
        for (const [k, v] of rows) {
          const dt = document.createElement('dt'); dt.textContent = k;
          const dd = document.createElement('dd'); dd.textContent = v;
          dl.append(dt, dd);
        }
        extra.appendChild(dl);
        if (view === 'settings') {
          const b = document.createElement('button');
          b.className = 'btn';
          b.style.marginTop = '18px';
          b.textContent = document.documentElement.dataset.theme === 'light' ? 'Switch to dark theme' : 'Switch to light theme';
          b.addEventListener('click', () => {
            const light = document.documentElement.dataset.theme !== 'light';
            if (light) document.documentElement.dataset.theme = 'light'; else delete document.documentElement.dataset.theme;
            try { localStorage.setItem('wdeck_theme', light ? 'light' : 'dark'); } catch (e) {}
            b.textContent = light ? 'Switch to dark theme' : 'Switch to light theme';
          });
          extra.appendChild(b);
        }
      }
    }
  }

  // ---------- dropdowns ----------
  function closeDropdowns() {
    for (const id of ['page-chip', 'device-chip']) $(id).classList.remove('open');
    $('page-dropdown').hidden = true;
    $('device-dropdown').hidden = true;
  }
  function toggleDropdown(chipId, ddId) {
    const open = $(ddId).hidden;
    closeDropdowns();
    if (open) { $(ddId).hidden = false; $(chipId).classList.add('open'); }
  }

  function renderAll() {
    renderGrid();
    renderPages();
    renderInspector();
  }

  async function init() {
    renderActions();
    fillTypeSelect();

    $('action-search').addEventListener('input', (e) => renderActions(e.target.value));
    document.addEventListener('keydown', (e) => {
      const typing = /input|textarea|select/i.test(document.activeElement.tagName);
      if (e.key === '/' && !typing) { e.preventDefault(); $('action-search').focus(); }
      if (e.key === 'Escape') { closeDropdowns(); }
      if ((e.key === 'Delete') && !typing && state.deck && state.deck.selected_key !== null) clearKey(state.deck.selected_key);
    });
    document.addEventListener('click', (e) => {
      if (!e.target.closest('.chip')) closeDropdowns();
    });
    $('page-chip-btn').addEventListener('click', () => toggleDropdown('page-chip', 'page-dropdown'));
    $('device-chip-btn').addEventListener('click', () => { toggleDropdown('device-chip', 'device-dropdown'); refreshPorts(); });
    $('btn-refresh-ports').addEventListener('click', refreshPorts);
    $('btn-connect').addEventListener('click', connect);

    $('btn-close').addEventListener('click', async () => { state.deck = await invoke('select_key', { index: null }); renderAll(); });
    $('btn-clear').addEventListener('click', () => { if (state.deck.selected_key !== null) clearKey(state.deck.selected_key); });
    $('f-type').addEventListener('change', (e) => {
      const a = ACTIONS.get(e.target.value);
      patchSelected(a ? { type: a.type } : { type: e.target.value });
    });
    $('f-color-picker').addEventListener('input', (e) => patchSelected({ color: e.target.value }));
    $('f-color').addEventListener('change', (e) => { if (/^#[0-9a-f]{6}$/i.test(e.target.value.trim())) patchSelected({ color: e.target.value.trim().toLowerCase() }); else renderInspector(); });
    $('f-title').addEventListener('change', (e) => patchSelected({ title: e.target.value }));
    $('f-value').addEventListener('change', (e) => patchSelected({ value: e.target.value }));

    document.querySelectorAll('.nav-btn').forEach((b) => b.addEventListener('click', () => showView(b.dataset.view)));

    try {
      state.info = await invoke('app_info');
      state.deck = await invoke('get_state');
    } catch (e) {
      toast('Backend unavailable: ' + e);
      state.deck = { pages: [{ id: 'main', name: 'Main page', keys: Array(15).fill(null) }], current_page: 'main', selected_key: null, platform: '', config_path: '', imported_from_wdeck: false };
    }
    renderAll();
    await refreshPorts();
    const usb = state.ports.find((p) => p.usb);
    $('device-label').textContent = state.pickedPort ? state.pickedPort + ' · not checked' : (usb ? usb.name : 'No device');
  }

  init();
})();
