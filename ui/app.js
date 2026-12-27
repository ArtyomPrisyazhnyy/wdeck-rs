/* Wdeck-rs front-end. Talks to the Rust side through Tauri commands. */
(() => {
  'use strict';

  const tauri = window.__TAURI__;
  const invoke = tauri ? tauri.core.invoke : async () => { throw new Error('Tauri IPC unavailable'); };
  const listen = tauri && tauri.event ? tauri.event.listen : async () => () => {};

  const ICON_NAMES = new Set(['folder','back','multi','keyboard','rocket','globe','volup','voldown','mute','moon','power','speaker','toggle','film','record','stream','mic','home','eye','tempup','tempdown','headphones','phoneoff','prev','play','next','appvol','pointer','music','chat','plug','script','bulb']);
  const icon = (name) => '<img class="glyph" src="icons/' + (ICON_NAMES.has(name) ? name : 'keyboard') + '.svg" alt="" draggable="false" />';

  const CATEGORIES = [
    { name: 'Global Control', icon: 'pointer', items: [
      { type: 'folder', label: 'Folder', title: 'FOLDER', color: '#1e1e24', icon: 'folder' },
      { type: 'back', label: 'Back', title: 'BACK', color: '#64748b', icon: 'back' },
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
      { type: 'script', label: 'Script', title: 'SCRIPT', color: '#a78bfa', icon: 'script', value: 'Path to .py / .sh / .exe' },
    ] },
    { name: 'OBS Studio', icon: 'film', items: [
      { type: 'obs_scene', label: 'Scene', title: '', color: '#7fa3bb', icon: 'film', value: 'Scene name' },
      { type: 'obs_record', label: 'Record', title: '', color: '#ef4444', icon: 'record' },
      { type: 'obs_stream', label: 'Stream', title: '', color: '#ef4444', icon: 'stream' },
      { type: 'obs_mute', label: 'Mute Source', title: '', color: '#7fa3bb', icon: 'mic', value: 'Source name' },
    ] },
    { name: 'Home Assistant', icon: 'home', items: [
      { type: 'ha_toggle', label: 'Switch', title: '', color: '#7fa3bb', icon: 'bulb', value: 'entity_id' },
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
  const VALUE_TYPES = new Set(['hotkey', 'open', 'url', 'obs_scene', 'obs_mute', 'ha_toggle', 'ha_state', 'ha_temp_up', 'ha_temp_down', 'app_vol_up', 'app_vol_down', 'app_vol_mute', 'app_vol_status', 'multi', 'folder', 'toggle', 'script']);

  const $ = (id) => document.getElementById(id);
  const state = {
    deck: null,
    info: null,
    ports: [],
    pickedPort: null,
    connectedPort: null,
    probing: false,
    snapshot: null,
    recordingHotkey: false,
    suppressClick: false,
  };
  const drag = { payload: null, moved: false, startX: 0, startY: 0, pointerId: null };

  let toastTimer = 0;
  function toast(text) {
    const el = $('toast');
    el.textContent = text;
    el.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => { el.hidden = true; }, 2600);
  }

  function keyAtPoint(x, y) {
    const el = document.elementFromPoint(x, y);
    const key = el && el.closest('#grid .key');
    return key ? Number(key.dataset.index) : null;
  }

  function clearDragOver() {
    document.querySelectorAll('#grid .key.drag-over').forEach((el) => el.classList.remove('drag-over'));
  }

  function showGhost(payload, x, y) {
    const ghost = $('drag-ghost');
    ghost.hidden = false;
    ghost.innerHTML = icon(payload.icon || 'keyboard');
    ghost.style.left = (x - 36) + 'px';
    ghost.style.top = (y - 36) + 'px';
  }

  function hideGhost() {
    const ghost = $('drag-ghost');
    ghost.hidden = true;
    ghost.innerHTML = '';
  }

  function clearTextSelection() {
    const sel = window.getSelection && window.getSelection();
    if (sel && sel.removeAllRanges) sel.removeAllRanges();
  }

  function beginDrag(e, payload) {
    if (e.button !== 0) return;
    e.preventDefault();
    clearTextSelection();
    drag.payload = payload;
    drag.moved = false;
    drag.startX = e.clientX;
    drag.startY = e.clientY;
    drag.pointerId = e.pointerId;
    try { payload.source.setPointerCapture(e.pointerId); } catch (err) {}
  }

  async function finishDrag(e) {
    if (!drag.payload || (drag.pointerId !== null && e.pointerId !== drag.pointerId)) return;
    const payload = drag.payload;
    const moved = drag.moved;
    drag.payload = null;
    drag.pointerId = null;
    hideGhost();
    clearDragOver();
    clearTextSelection();
    if (payload.source) payload.source.classList.remove('dragging');
    if (!moved) {
      if (payload.kind === 'action' && state.deck && state.deck.selected_key !== null && state.deck.selected_key !== undefined) {
        assignAction(state.deck.selected_key, payload.type);
      }
      return;
    }
    state.suppressClick = true;
    setTimeout(() => { state.suppressClick = false; }, 0);
    const target = keyAtPoint(e.clientX, e.clientY);
    if (target === null) return;
    if (payload.kind === 'action') assignAction(target, payload.type);
    else if (payload.kind === 'key' && payload.index !== target) swapKeys(payload.index, target);
  }

  function onDragMove(e) {
    if (!drag.payload) return;
    const dist = Math.hypot(e.clientX - drag.startX, e.clientY - drag.startY);
    if (!drag.moved && dist < 6) return;
    drag.moved = true;
    clearTextSelection();
    if (drag.payload.source) drag.payload.source.classList.add('dragging');
    showGhost(drag.payload, e.clientX, e.clientY);
    clearDragOver();
    const target = keyAtPoint(e.clientX, e.clientY);
    if (target !== null) $('grid').children[target].classList.add('drag-over');
  }

  async function swapKeys(from, to) {
    const page = currentPage();
    if (!page) return;
    const a = page.keys[from];
    const b = page.keys[to];
    try {
      state.deck = await invoke('update_key', { index: from, key: b, page: page.id });
      state.deck = await invoke('update_key', { index: to, key: a, page: page.id });
      state.deck = await invoke('select_key', { index: to });
      renderAll();
    } catch (err) { toast(String(err)); }
  }

  function currentPage() {
    if (!state.deck) return null;
    return state.deck.pages.find((p) => p.id === state.deck.current_page) || state.deck.pages[0];
  }

  function selectedKey() {
    const page = currentPage();
    const idx = state.deck && state.deck.selected_key;
    return page && idx !== null && idx !== undefined ? page.keys[idx] : null;
  }

  function applyDeck(deck) {
    if (deck && deck.pages) state.deck = deck;
    else if (deck && deck.ui) {
      state.deck = deck.ui;
      state.snapshot = deck;
    }
    renderAll();
    applyLive();
    applyDevice(state.snapshot && state.snapshot.device);
  }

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
        el.dataset.type = a.type;
        el.title = a.label;
        el.innerHTML = '<span class="action-icon" style="--tile-color:' + a.color + '">' + icon(a.icon) + '</span><span></span>';
        el.lastElementChild.textContent = a.label;
        el.addEventListener('pointerdown', (e) => beginDrag(e, { kind: 'action', type: a.type, icon: a.icon, source: el }));
        el.addEventListener('dblclick', () => assignAction(state.deck && state.deck.selected_key, a.type));
        grid.appendChild(el);
      }
      list.appendChild(wrap);
    }
    $('actions-empty').hidden = shown > 0;
  }

  function liveFor(index) {
    const live = state.snapshot && state.snapshot.live;
    return live && live[index] ? live[index] : null;
  }

  function keyInner(key, live) {
    if (!key) return '<span class="key-plus">+</span>';
    const a = ACTIONS.get(key.type);
    const title = ((live && live.label) || key.title || '').replace(/\|/g, '\n');
    const art = live && live.artwork && key.type === 'spot_play'
      ? '<img class="art" src="' + live.artwork + '" alt="" draggable="false" />'
      : icon(a ? a.icon : 'keyboard');
    return '<div class="key-content"><span class="key-icon">' + art + '</span>' +
      (title ? '<span class="key-title"></span>' : '') + '</div>';
  }

  function paintKey(el, key, index) {
    const live = liveFor(index);
    el.innerHTML = keyInner(key, live);
    el.classList.toggle('empty', !key);
    el.classList.toggle('has-art', !!(key && key.type === 'spot_play' && live && live.artwork));
    if (key) {
      el.style.setProperty('--cell-color', key.color || 'var(--border)');
      const t = el.querySelector('.key-title');
      if (t) t.textContent = ((live && live.label) || key.title || '').replace(/\|/g, '\n');
      el.dataset.art = (live && live.artwork) || '';
      el.dataset.label = ((live && live.label) || key.title || '');
    } else {
      el.style.removeProperty('--cell-color');
      el.dataset.art = '';
      el.dataset.label = '';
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
        el.addEventListener('click', () => { if (!state.suppressClick) selectKey(i); });
        el.addEventListener('dblclick', async (e) => {
          e.preventDefault();
          try { applyDeck(await invoke('trigger_key', { index: i })); } catch (err) { toast(String(err)); }
        });
        el.addEventListener('pointerdown', (e) => {
          const page = currentPage();
          if (!page || !page.keys[i]) return;
          const a = ACTIONS.get(page.keys[i].type);
          beginDrag(e, { kind: 'key', index: i, icon: a ? a.icon : 'keyboard', source: el });
        });
        grid.appendChild(el);
      }
    }
    Array.from(grid.children).forEach((el, i) => {
      paintKey(el, page ? page.keys[i] : null, i);
      el.classList.toggle('active', state.deck && state.deck.selected_key === i);
    });
  }

  function applyLive() {
    const live = state.snapshot && state.snapshot.live;
    const grid = $('grid');
    if (!live || !grid.children.length) return;
    const page = currentPage();
    Array.from(grid.children).forEach((el, i) => {
      el.classList.toggle('pressed', !!(live[i] && live[i].pressed));
      const key = page ? page.keys[i] : null;
      if (key && key.type === 'spot_play') {
        const art = (live[i] && live[i].artwork) || '';
        const label = ((live[i] && live[i].label) || key.title || '');
        if (el.dataset.art !== art || el.dataset.label !== label) paintKey(el, key, i);
      } else if (live[i] && live[i].label) {
        const t = el.querySelector('.key-title');
        if (t) t.textContent = live[i].label;
      }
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
    const key = Object.assign({}, prev, {
      type,
      color: a.color,
      title: a.title,
      value: prev.type === type ? (prev.value || '') : (type === 'folder' ? ('folder_' + (page.id === 'main' ? 'apps' : page.id)) : ''),
    });
    if (type === 'multi' && !key.steps) key.steps = [];
    if (type === 'toggle') {
      key.title_b = key.title_b || 'ON';
      key.color_b = key.color_b || '#22c55e';
      key.type_a = key.type_a || 'hotkey';
      key.type_b = key.type_b || 'hotkey';
      key.value_b = key.value_b || '';
    }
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

  function fillTypeSelect(sel) {
    sel.innerHTML = '';
    const none = document.createElement('option');
    none.value = '';
    none.textContent = 'None';
    sel.appendChild(none);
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

  function renderSteps(key) {
    const box = $('steps-editor');
    box.innerHTML = '';
    const steps = key.steps || [];
    steps.forEach((step, i) => {
      const row = document.createElement('div');
      row.className = 'step-row';
      row.innerHTML = '<select class="input"></select><input class="input" /><input class="input" type="number" min="0" /><button class="btn" type="button">×</button>';
      fillTypeSelect(row.children[0]);
      row.children[0].value = step.type || 'hotkey';
      row.children[1].value = step.value || '';
      row.children[2].value = step.delay_ms || 0;
      const save = () => {
        const next = (selectedKey().steps || []).slice();
        next[i] = { type: row.children[0].value, value: row.children[1].value, delay_ms: Number(row.children[2].value) || 0 };
        patchSelected({ steps: next });
      };
      row.children[0].addEventListener('change', save);
      row.children[1].addEventListener('change', save);
      row.children[2].addEventListener('change', save);
      row.children[3].addEventListener('click', () => {
        const next = (selectedKey().steps || []).filter((_, j) => j !== i);
        patchSelected({ steps: next });
      });
      box.appendChild(row);
    });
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
    $('btn-record-hotkey').hidden = !(key && key.type === 'hotkey');
    $('field-args').hidden = !(key && (key.type === 'open' || key.type === 'script'));
    $('field-cwd').hidden = !(key && key.type === 'open');
    $('field-method').hidden = !(key && key.type === 'url');
    $('field-body').hidden = !(key && key.type === 'url');
    $('field-steps').hidden = !(key && key.type === 'multi');
    $('field-toggle').hidden = !(key && key.type === 'toggle');
    $('field-long').hidden = !key;
    if (key) {
      $('f-args').value = key.args || '';
      $('f-cwd').value = key.cwd || '';
      $('f-method').value = key.method || '';
      $('f-body').value = key.body || '';
      $('f-title-b').value = key.title_b || '';
      $('f-value-b').value = key.value_b || '';
      $('f-color-b').value = /^#[0-9a-f]{6}$/i.test(key.color_b || '') ? key.color_b : '#22c55e';
      const lp = key.long_press || {};
      $('f-long-type').value = lp.type || '';
      $('f-long-value').value = lp.value || '';
      if (key.type === 'multi') renderSteps(key);
    }
    for (const id of ['f-type', 'f-color', 'f-color-picker', 'f-title', 'f-value', 'f-args', 'f-cwd', 'f-method', 'f-body', 'f-title-b', 'f-value-b', 'f-color-b', 'f-long-type', 'f-long-value']) {
      if ($(id)) $(id).disabled = !key;
    }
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

  function setConn(kind, text) {
    for (const el of [$('conn-dot'), $('device-dot')]) {
      el.classList.remove('connected', 'busy', 'failed');
      if (kind) el.classList.add(kind);
    }
    $('conn-dot').title = text;
  }

  function applyDevice(device) {
    if (!device) return;
    if (device.connected) {
      state.connectedPort = device.port;
      setConn('connected', 'Connected on ' + device.port);
      $('device-label').textContent = device.port + ' · ' + (device.model || 'Wdeck') + (device.calibrating ? ' · calibrating' : '');
    } else if (device.last_error) {
      setConn('failed', device.last_error);
      $('device-label').textContent = (device.port || 'No device') + ' · ' + device.last_error;
    }
    const log = $('probe-log');
    if (state.snapshot && state.snapshot.logs && log) {
      log.hidden = false;
      log.textContent = state.snapshot.logs.slice(-40).join('\n');
    }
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
      state.pickedPort = (manual && state.ports.some((p) => p.name === manual)) ? manual : (usb ? usb.name : null);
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
      const meta = [p.adapter, p.product, p.vid_pid, p.usb ? null : p.kind].filter(Boolean).join(' · ');
      b.innerHTML = '<span class="pick"></span><span></span><span class="meta"></span>';
      b.children[1].textContent = p.name;
      b.children[2].textContent = meta;
      b.addEventListener('click', () => { state.pickedPort = p.name; renderPorts(); });
      list.appendChild(b);
    }
    $('btn-connect').disabled = !state.pickedPort || state.probing;
    $('btn-connect').textContent = state.connectedPort ? 'Disconnect' : 'Connect';
  }

  async function connect() {
    if (state.connectedPort) {
      try { applyDeck(await invoke('disconnect_device')); state.connectedPort = null; renderPorts(); } catch (e) { toast(String(e)); }
      return;
    }
    if (!state.pickedPort || state.probing) return;
    state.probing = true;
    renderPorts();
    setConn('busy', 'Connecting ' + state.pickedPort + '…');
    $('device-label').textContent = state.pickedPort + ' · connecting';
    const log = $('probe-log');
    log.hidden = false;
    log.textContent = 'Opening ' + state.pickedPort + ' at 250000 baud…';
    try {
      applyDeck(await invoke('connect_device', { port: state.pickedPort }));
    } catch (e) {
      log.textContent = 'Error: ' + e;
      setConn('failed', String(e));
    } finally {
      state.probing = false;
      renderPorts();
    }
  }

  function field(label, id, value, type) {
    return '<label for="' + id + '">' + label + '</label><input class="input" id="' + id + '" type="' + (type || 'text') + '" value="' + String(value || '').replace(/"/g, '&quot;') + '" />';
  }

  function firmwareFlasherHtml(prefix) {
    const ports = (state.ports || []).map((p) => '<option value="' + p.name + '"' + (p.name === state.pickedPort ? ' selected' : '') + '>' + p.name + (p.adapter ? ' · ' + p.adapter : '') + '</option>').join('');
    return '<h2 class="section-title">Firmware</h2>' +
      '<div class="fw-card">' +
      '<dl class="fw-meta" id="' + prefix + '-fw-meta"><dt>Bundled</dt><dd>Loading firmware info…</dd></dl>' +
      '<div class="form-grid">' +
      '<label for="' + prefix + '-fw-port">Serial port</label><select class="input" id="' + prefix + '-fw-port">' + (ports || '<option value="">No serial ports found</option>') + '</select>' +
      '<label for="' + prefix + '-fw-file">Custom .bin</label><input type="file" id="' + prefix + '-fw-file" accept=".bin,application/octet-stream" />' +
      '<label>Erase entire flash</label><input type="checkbox" id="' + prefix + '-fw-erase" />' +
      '<label>Reconnect after flash</label><input type="checkbox" id="' + prefix + '-fw-reconnect" checked />' +
      '<label for="' + prefix + '-fw-baud">Flash speed</label><select class="input" id="' + prefix + '-fw-baud"><option value="115200" selected>115200 (Safe)</option><option value="460800">460800 (Fast)</option></select>' +
      '</div>' +
      '<p class="fw-hint">Leave erase off to keep key pictures and touch calibration. If the board does not enter the bootloader, hold BOOT on the ESP32 and press Flash ESP32 again. After flashing, save Wi-Fi credentials in Devices → Wi-Fi.</p>' +
      '<div class="dropdown-actions" style="justify-content:flex-start;margin-top:16px">' +
      '<button class="btn" id="' + prefix + '-fw-refresh">Refresh ports</button>' +
      '<button class="btn primary" id="' + prefix + '-fw-flash">Flash ESP32</button>' +
      '</div>' +
      '<div class="fw-progress"><div class="fw-progress-bar"><span id="' + prefix + '-fw-bar"></span></div>' +
      '<div class="fw-stage" id="' + prefix + '-fw-stage">Idle</div></div>' +
      '<details class="fw-log"><summary>Flash log</summary><div class="serial-log" id="' + prefix + '-fw-log"></div></details>' +
      '</div>';
  }

  async function bindFirmwareFlasher(root, prefix) {
    const meta = root.querySelector('#' + prefix + '-fw-meta');
    try {
      const info = await invoke('firmware_info');
      const m = info.manifest || {};
      meta.innerHTML = '<dt>Firmware</dt><dd></dd><dt>Display</dt><dd></dd><dt>Size</dt><dd></dd><dt>MD5</dt><dd></dd><dt>Built</dt><dd></dd>';
      meta.children[1].textContent = m.firmware || 'Wdeck Wi-Fi + USB v2';
      meta.children[3].textContent = m.display || 'ILI9488 3.5" TFT';
      meta.children[5].textContent = ((m.size || 0) / 1024).toFixed(0) + ' KB · ' + (m.file || '');
      meta.children[7].textContent = m.md5 || '';
      meta.children[9].textContent = m.built || '';
    } catch (e) {
      meta.innerHTML = '<dt>Bundled</dt><dd></dd>';
      meta.children[1].textContent = String(e);
    }
    root.querySelector('#' + prefix + '-fw-refresh').onclick = async () => {
      await refreshPorts();
      const select = root.querySelector('#' + prefix + '-fw-port');
      select.innerHTML = (state.ports || []).map((p) => '<option value="' + p.name + '"' + (p.name === state.pickedPort ? ' selected' : '') + '>' + p.name + '</option>').join('') || '<option value="">No serial ports found</option>';
    };
    root.querySelector('#' + prefix + '-fw-flash').onclick = async () => {
      const port = root.querySelector('#' + prefix + '-fw-port').value.trim();
      if (!port) { toast('Pick a serial port before flashing.'); return; }
      const file = root.querySelector('#' + prefix + '-fw-file').files[0];
      const button = root.querySelector('#' + prefix + '-fw-flash');
      button.disabled = true;
      state.flashLog = [];
      updateFlashUi(prefix, { stage: 'disconnecting', percent: 1, message: 'Starting flash…', log: 'Starting flash on ' + port });
      try {
        const custom = file ? await readFileAsBase64(file) : null;
        applyDeck(await invoke('flash_firmware', {
          port,
          eraseAll: root.querySelector('#' + prefix + '-fw-erase').checked,
          reconnect: root.querySelector('#' + prefix + '-fw-reconnect').checked,
          customBinBase64: custom,
          flashBaud: Number(root.querySelector('#' + prefix + '-fw-baud').value) || 115200,
        }));
        toast('Firmware flashed');
      } catch (e) {
        const message = String(e);
        const alreadyLogged = (state.flashLog || []).some((line) => String(line).includes(message));
        updateFlashUi(prefix, { stage: 'error', percent: state.lastFlashPercent || 0, message, log: alreadyLogged ? null : message });
        toast(message);
      } finally {
        button.disabled = false;
      }
    };
  }

  function updateFlashUi(prefix, progress) {
    const bar = $(prefix + '-fw-bar');
    const stage = $(prefix + '-fw-stage');
    const log = $(prefix + '-fw-log');
    if (!bar || !stage) return;
    if (typeof progress.percent === 'number') state.lastFlashPercent = progress.percent;
    bar.style.width = Math.max(0, Math.min(100, progress.percent || 0)) + '%';
    stage.textContent = (progress.stage || 'idle') + ' · ' + (progress.percent || 0) + '% · ' + (progress.message || '');
    if (progress.log) {
      state.flashLog = (state.flashLog || []).concat(progress.log);
      if (log) log.textContent = state.flashLog.join('\n');
    }
  }

  function showView(view) {
    document.querySelectorAll('.nav-btn').forEach((b) => b.classList.toggle('active', b.dataset.view === view));
    const editor = view === 'editor';
    document.querySelector('.workspace').hidden = !editor;
    $('view-panel').hidden = editor;
    if (editor) return;
    const extra = $('view-extra');
    extra.innerHTML = '';
    document.querySelector('.view-inner').classList.toggle('wide', view === 'firmware' || view === 'devices');
    const settings = (state.deck && state.deck.settings) || {};
    const integ = (state.deck && state.deck.integrations) || {};
    if (view === 'devices') {
      $('view-title').textContent = 'Devices';
      $('view-text').textContent = 'Connect over USB Serial or Wi-Fi, provision the deck onto your LAN, and control brightness, baud and calibration.';
      const wifiTarget = (settings.wifi_host || 'wdeck.local') + ':' + (settings.wifi_port || 8765);
      extra.innerHTML = '<h2 class="section-title">USB Serial</h2><div class="form-grid">' +
        field('Serial port', 'dev-port', state.pickedPort || settings.manual_port || '') +
        field('Baud rate', 'dev-baud', settings.baud || 250000, 'number') +
        field('Brightness', 'dev-bright', settings.brightness == null ? 255 : settings.brightness, 'number') +
        '<label>Auto-connect</label><input type="checkbox" id="dev-auto"' + (settings.auto_connect !== false ? ' checked' : '') + ' />' +
        '<label>Cancel calibration on connect</label><input type="checkbox" id="dev-calib"' + (settings.cancel_calib !== false ? ' checked' : '') + ' />' +
        '</div><div class="dropdown-actions" style="justify-content:flex-start;margin-top:16px">' +
        '<button class="btn" id="dev-refresh">Refresh ports</button>' +
        '<button class="btn primary" id="dev-connect">Connect USB</button>' +
        '<button class="btn" id="dev-disconnect">Disconnect</button>' +
        '<button class="btn" id="dev-calib-cancel">CALIB_CANCEL</button>' +
        '<button class="btn" id="dev-calib-start">Calibrate</button>' +
        '<button class="btn" id="dev-resend">Send pictures again</button>' +
        '</div>' +
        '<h2 class="section-title">Wi-Fi</h2><div class="form-grid">' +
        field('Host:port', 'dev-wifi-target', wifiTarget) +
        field('SSID', 'dev-wifi-ssid', '') +
        '<label for="dev-wifi-pass">Password</label><input class="input" id="dev-wifi-pass" type="password" autocomplete="off" />' +
        '</div><p class="wifi-status" id="dev-wifi-status">Wi-Fi status: not queried</p>' +
        '<div class="dropdown-actions" style="justify-content:flex-start;margin-top:16px">' +
        '<button class="btn primary" id="dev-wifi-connect">Connect Wi-Fi</button>' +
        '<button class="btn" id="dev-wifi-disconnect">Disconnect</button>' +
        '<button class="btn" id="dev-wifi-status-btn">Refresh status</button>' +
        '<button class="btn" id="dev-wifi-save">Save / Provision</button>' +
        '<button class="btn" id="dev-wifi-clear">Clear Wi-Fi</button>' +
        '</div>' + firmwareFlasherHtml('dev') +
        '<div class="serial-log" id="dev-log"></div>';
      extra.querySelector('#dev-refresh').onclick = refreshPorts;
      extra.querySelector('#dev-connect').onclick = async () => {
        state.pickedPort = extra.querySelector('#dev-port').value.trim();
        await saveDeviceSettings(extra);
        await connect();
      };
      extra.querySelector('#dev-disconnect').onclick = async () => applyDeck(await invoke('disconnect_device'));
      extra.querySelector('#dev-calib-cancel').onclick = () => invoke('cancel_calibration').catch((e) => toast(String(e)));
      extra.querySelector('#dev-calib-start').onclick = () => invoke('start_calibration').catch((e) => toast(String(e)));
      extra.querySelector('#dev-resend').onclick = async () => applyDeck(await invoke('resend_images'));
      extra.querySelector('#dev-bright').onchange = async (e) => applyDeck(await invoke('set_brightness', { value: Number(e.target.value) }));
      extra.querySelector('#dev-wifi-connect').onclick = async () => {
        const target = extra.querySelector('#dev-wifi-target').value.trim() || 'wdeck.local:8765';
        await saveDeviceSettings(extra);
        try {
          applyDeck(await invoke('connect_wifi', { target }));
          const deadline = Date.now() + 6000;
          let snap = state.snapshot;
          while (Date.now() < deadline) {
            snap = await invoke('get_snapshot');
            applyDeck(snap);
            const device = snap && snap.device;
            if (device && (device.connected || device.last_error)) break;
            await new Promise((resolve) => setTimeout(resolve, 150));
          }
          if (snap && snap.device && snap.device.last_error) toast(snap.device.last_error);
        } catch (e) { toast(String(e)); }
      };
      extra.querySelector('#dev-wifi-disconnect').onclick = async () => applyDeck(await invoke('disconnect_device'));
      extra.querySelector('#dev-wifi-status-btn').onclick = async () => {
        try {
          const line = await invoke('wifi_status');
          extra.querySelector('#dev-wifi-status').textContent = line;
        } catch (e) { toast(String(e)); }
      };
      extra.querySelector('#dev-wifi-save').onclick = async () => {
        const ssid = extra.querySelector('#dev-wifi-ssid').value.trim();
        const password = extra.querySelector('#dev-wifi-pass').value;
        try {
          const line = await invoke('wifi_set', { ssid, password });
          extra.querySelector('#dev-wifi-status').textContent = line;
          const ok = /^WIFI_OK:([^:]+):(\d+)/.exec(line);
          if (ok) extra.querySelector('#dev-wifi-target').value = ok[1] + ':' + ok[2];
          toast(line);
        } catch (e) { toast(String(e)); }
      };
      extra.querySelector('#dev-wifi-clear').onclick = async () => {
        try {
          const line = await invoke('wifi_clear');
          extra.querySelector('#dev-wifi-status').textContent = line;
          toast(line);
        } catch (e) { toast(String(e)); }
      };
      bindFirmwareFlasher(extra, 'dev');
      if (state.snapshot) extra.querySelector('#dev-log').textContent = (state.snapshot.logs || []).join('\n');
    } else if (view === 'layouts') {
      $('view-title').textContent = 'Layouts';
      $('view-text').textContent = 'Rename pages, export or import a layout, including official Wdeck config.json files.';
      const wrap = document.createElement('div');
      const auto = document.createElement('label');
      auto.className = 'page-row';
      auto.innerHTML = '<input type="checkbox" id="auto-switch" /> Switch page from the focused app';
      auto.querySelector('#auto-switch').checked = state.deck.auto_switch !== false;
      auto.querySelector('#auto-switch').onchange = async (e) => {
        state.deck = await invoke('set_auto_switch', { enabled: e.target.checked });
      };
      wrap.appendChild(auto);
      (state.deck.pages || []).forEach((p) => {
        const row = document.createElement('div');
        row.className = 'page-row';
        row.innerHTML = '<input class="input" /><input class="input" placeholder="App name for auto-switch" /><button class="btn">Open</button><button class="btn">Delete</button>';
        row.children[0].value = p.name;
        row.children[1].value = (state.deck.auto_profiles && state.deck.auto_profiles[p.id]) || '';
        row.children[0].onchange = async () => { state.deck = await invoke('rename_page', { page: p.id, name: row.children[0].value }); renderAll(); };
        row.children[1].onchange = async () => { state.deck = await invoke('set_auto_profile', { page: p.id, app: row.children[1].value }); };
        row.children[2].onclick = async () => { state.deck = await invoke('select_page', { page: p.id }); showView('editor'); renderAll(); };
        row.children[3].onclick = async () => { try { state.deck = await invoke('delete_page', { page: p.id }); showView('layouts'); } catch (e) { toast(String(e)); } };
        wrap.appendChild(row);
      });
      const actions = document.createElement('div');
      actions.className = 'dropdown-actions';
      actions.style.justifyContent = 'flex-start';
      actions.innerHTML = '<button class="btn" id="lay-export">Export layout</button><label class="btn">Import<input type="file" id="lay-import" accept="application/json" hidden /></label>';
      wrap.appendChild(actions);
      extra.appendChild(wrap);
      extra.querySelector('#lay-export').onclick = async () => {
        const text = await invoke('export_layout');
        const blob = new Blob([text], { type: 'application/json' });
        const a = document.createElement('a');
        a.href = URL.createObjectURL(blob);
        a.download = 'wdeck-layout.json';
        a.click();
      };
      extra.querySelector('#lay-import').onchange = async (e) => {
        const file = e.target.files[0];
        if (!file) return;
        const text = await file.text();
        try { state.deck = await invoke('import_layout', { text }); toast('Layout imported'); renderAll(); } catch (err) { toast(String(err)); }
      };
    } else if (view === 'settings') {
      $('view-title').textContent = 'Settings';
      $('view-text').textContent = 'OBS Studio, Home Assistant, scripts and appearance.';
      extra.innerHTML = '<div class="form-grid">' +
        field('OBS host', 'obs-host', integ.obs_host || '127.0.0.1') +
        field('OBS port', 'obs-port', integ.obs_port || 4455, 'number') +
        field('OBS password', 'obs-pass', integ.obs_password || '', 'password') +
        field('Home Assistant URL', 'ha-url', integ.ha_url || '') +
        field('Home Assistant token', 'ha-token', integ.ha_token || '', 'password') +
        field('Script name', 'script-name', '') +
        field('Script path', 'script-path', '') +
        field('Script args', 'script-args', '') +
        '</div><div class="dropdown-actions" style="justify-content:flex-start;margin-top:16px">' +
        '<button class="btn primary" id="int-save">Save & connect</button>' +
        '<button class="btn" id="script-add">Add script</button>' +
        '<button class="btn" id="theme-toggle">Toggle theme</button>' +
        '</div><p id="int-status"></p><div id="script-list"></div>';
      extra.querySelector('#int-save').onclick = async () => {
        const integrations = {
          obs_host: extra.querySelector('#obs-host').value,
          obs_port: Number(extra.querySelector('#obs-port').value) || 4455,
          obs_password: extra.querySelector('#obs-pass').value,
          ha_url: extra.querySelector('#ha-url').value,
          ha_token: extra.querySelector('#ha-token').value,
          discord_client_id: integ.discord_client_id || '',
          discord_client_secret: integ.discord_client_secret || '',
          discord_token: integ.discord_token || '',
        };
        try {
          applyDeck(await invoke('save_integrations', { integrations }));
          try { applyDeck(await invoke('connect_obs')); } catch (e) { toast('OBS: ' + e); }
          try { applyDeck(await invoke('connect_ha')); } catch (e) { toast('Home Assistant: ' + e); }
        } catch (e) { toast(String(e)); }
      };
      extra.querySelector('#script-add').onclick = async () => {
        const scripts = (state.deck.scripts || []).slice();
        scripts.push({
          id: 'script_' + Date.now(),
          name: extra.querySelector('#script-name').value || 'Script',
          path: extra.querySelector('#script-path').value,
          args: extra.querySelector('#script-args').value,
        });
        state.deck = await invoke('save_scripts', { scripts });
        showView('settings');
      };
      extra.querySelector('#theme-toggle').onclick = () => {
        const light = document.documentElement.dataset.theme !== 'light';
        if (light) document.documentElement.dataset.theme = 'light'; else delete document.documentElement.dataset.theme;
        try { localStorage.setItem('wdeck_theme', light ? 'light' : 'dark'); } catch (e) {}
      };
      const list = extra.querySelector('#script-list');
      (state.deck.scripts || []).forEach((s) => {
        const p = document.createElement('p');
        p.textContent = s.name + ' · ' + s.path;
        list.appendChild(p);
      });
      if (state.snapshot) extra.querySelector('#int-status').textContent =
        'OBS: ' + state.snapshot.integrations.obs + ' · HA: ' + state.snapshot.integrations.home_assistant;
    } else if (view === 'discord') {
      $('view-title').textContent = 'Discord';
      $('view-text').textContent = 'Create a Discord application, add redirect http://127.0.0.1, then paste the Client ID and Secret. Without them the keys send Discord’s default mute/deafen shortcuts.';
      extra.innerHTML = '<div class="form-grid">' +
        field('Client ID', 'dc-id', integ.discord_client_id || '') +
        field('Client secret', 'dc-secret', integ.discord_client_secret || '', 'password') +
        field('Access token (optional)', 'dc-token', integ.discord_token || '', 'password') +
        '</div><button class="btn primary" id="dc-save" style="margin-top:16px">Save</button>';
      extra.querySelector('#dc-save').onclick = async () => {
        const integrations = Object.assign({}, integ, {
          discord_client_id: extra.querySelector('#dc-id').value,
          discord_client_secret: extra.querySelector('#dc-secret').value,
          discord_token: extra.querySelector('#dc-token').value,
        });
        applyDeck(await invoke('save_integrations', { integrations }));
        toast('Discord settings saved');
      };
    } else if (view === 'firmware') {
      $('view-title').textContent = 'Firmware and serial console';
      $('view-text').textContent = 'Flash the bundled Wi-Fi firmware, then use the live Serial v2 log.';
      extra.innerHTML = firmwareFlasherHtml('fw') +
        '<h2 class="section-title">Serial console</h2><div class="dropdown-actions" style="justify-content:flex-start;margin-top:12px">' +
        '<button class="btn" data-cmd="PING">Ping</button>' +
        '<button class="btn" data-cmd="CAPS">CAPS</button>' +
        '<button class="btn" data-cmd="HW_INFO">HW_INFO</button>' +
        '<button class="btn" data-cmd="TEST">Screen test</button>' +
        '<button class="btn" data-cmd="CALIB">Calibrate</button>' +
        '<button class="btn" data-cmd="CALIB_CANCEL">CALIB_CANCEL</button>' +
        '<button class="btn" data-cmd="RESET">Restart</button>' +
        '</div><div class="file-row" style="margin-top:12px"><input class="input" id="console-line" placeholder="Serial command" /><button class="btn" id="console-send">Send</button></div>' +
        '<div class="serial-log" id="console-log"></div>';
      extra.querySelectorAll('[data-cmd]').forEach((b) => b.onclick = () => invoke('send_serial', { line: b.dataset.cmd }).catch((e) => toast(String(e))));
      extra.querySelector('#console-send').onclick = () => invoke('send_serial', { line: extra.querySelector('#console-line').value }).catch((e) => toast(String(e)));
      bindFirmwareFlasher(extra, 'fw');
      if (state.snapshot) extra.querySelector('#console-log').textContent = (state.snapshot.logs || []).join('\n');
    } else {
      $('view-title').textContent = 'About';
      $('view-text').textContent = 'Wdeck-rs — a Rust + Tauri port of the Wdeck host app.';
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
    }
  }

  async function saveDeviceSettings(root) {
    const settings = Object.assign({}, (state.deck && state.deck.settings) || {}, {
      manual_port: root.querySelector('#dev-port').value.trim(),
      baud: Number(root.querySelector('#dev-baud').value) || 250000,
      brightness: Number(root.querySelector('#dev-bright').value) || 255,
      auto_connect: root.querySelector('#dev-auto').checked,
      cancel_calib: root.querySelector('#dev-calib').checked,
      wifi_host: ((root.querySelector('#dev-wifi-target') || {}).value || 'wdeck.local:8765').split(':')[0],
      wifi_port: Number((((root.querySelector('#dev-wifi-target') || {}).value || '').split(':')[1])) || 8765,
    });
    applyDeck(await invoke('save_settings', { settings }));
  }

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

  function readFileAsBase64(file) {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => {
        const text = String(reader.result || '');
        resolve(text.split(',')[1] || '');
      };
      reader.onerror = reject;
      reader.readAsDataURL(file);
    });
  }

  async function init() {
    renderActions();
    fillTypeSelect($('f-type'));
    fillTypeSelect($('f-long-type'));

    $('action-search').addEventListener('input', (e) => renderActions(e.target.value));
    document.addEventListener('keydown', (e) => {
      if (state.recordingHotkey) {
        e.preventDefault();
        const parts = [];
        if (e.ctrlKey) parts.push('ctrl');
        if (e.shiftKey) parts.push('shift');
        if (e.altKey) parts.push('alt');
        if (e.metaKey) parts.push(navigator.platform.includes('Mac') ? 'cmd' : 'win');
        const key = e.key.length === 1 ? e.key.toLowerCase() : e.key.toLowerCase();
        if (!['control', 'shift', 'alt', 'meta'].includes(key)) {
          parts.push(key === ' ' ? 'space' : key);
          state.recordingHotkey = false;
          $('btn-record-hotkey').textContent = 'Record shortcut';
          patchSelected({ value: parts.join('+') });
        }
        return;
      }
      const typing = /input|textarea|select/i.test(document.activeElement.tagName);
      if (e.key === '/' && !typing) { e.preventDefault(); $('action-search').focus(); }
      if (e.key === 'Escape') { closeDropdowns(); }
      if ((e.key === 'Delete') && !typing && state.deck && state.deck.selected_key !== null) clearKey(state.deck.selected_key);
    });
    document.addEventListener('click', (e) => {
      if (!e.target.closest('.chip')) closeDropdowns();
    });
    document.addEventListener('pointermove', onDragMove);
    document.addEventListener('pointerup', finishDrag);
    document.addEventListener('pointercancel', finishDrag);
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
    $('f-args').addEventListener('change', (e) => patchSelected({ args: e.target.value }));
    $('f-cwd').addEventListener('change', (e) => patchSelected({ cwd: e.target.value }));
    $('f-method').addEventListener('change', (e) => patchSelected({ method: e.target.value }));
    $('f-body').addEventListener('change', (e) => patchSelected({ body: e.target.value }));
    $('f-title-b').addEventListener('change', (e) => patchSelected({ title_b: e.target.value }));
    $('f-value-b').addEventListener('change', (e) => patchSelected({ value_b: e.target.value }));
    $('f-color-b').addEventListener('input', (e) => patchSelected({ color_b: e.target.value }));
    $('f-long-type').addEventListener('change', (e) => {
      const key = selectedKey();
      patchSelected({ long_press: { type: e.target.value, value: (key && key.long_press && key.long_press.value) || $('f-long-value').value } });
    });
    $('f-long-value').addEventListener('change', (e) => {
      patchSelected({ long_press: { type: $('f-long-type').value, value: e.target.value } });
    });
    $('btn-add-step').addEventListener('click', () => {
      const key = selectedKey();
      if (!key) return;
      patchSelected({ steps: (key.steps || []).concat([{ type: 'hotkey', value: '', delay_ms: 0 }]) });
    });
    $('btn-record-hotkey').addEventListener('click', () => {
      state.recordingHotkey = true;
      $('btn-record-hotkey').textContent = 'Press the shortcut…';
    });
    $('btn-reset-image').addEventListener('click', () => patchSelected({ image: '' }));
    $('f-image').addEventListener('change', async (e) => {
      const file = e.target.files[0];
      if (!file || state.deck.selected_key === null) return;
      try {
        const data_base64 = await readFileAsBase64(file);
        state.deck = await invoke('save_key_image', { index: state.deck.selected_key, filename: file.name, data_base64, slot: 'a' });
        renderAll();
      } catch (err) { toast(String(err)); }
    });
    $('f-image-b').addEventListener('change', async (e) => {
      const file = e.target.files[0];
      if (!file || state.deck.selected_key === null) return;
      try {
        const data_base64 = await readFileAsBase64(file);
        state.deck = await invoke('save_key_image', { index: state.deck.selected_key, filename: file.name, data_base64, slot: 'b' });
        renderAll();
      } catch (err) { toast(String(err)); }
    });

    document.querySelectorAll('.nav-btn').forEach((b) => b.addEventListener('click', () => showView(b.dataset.view)));

    await listen('firmware-flash-progress', (ev) => {
      const progress = ev.payload || {};
      updateFlashUi('dev', progress);
      updateFlashUi('fw', progress);
    });

    await listen('host-snapshot', (ev) => {
      state.snapshot = ev.payload;
      if (ev.payload && ev.payload.ui) state.deck = ev.payload.ui;
      applyLive();
      applyDevice(ev.payload && ev.payload.device);
      const clog = $('console-log');
      if (clog && ev.payload && ev.payload.logs) clog.textContent = ev.payload.logs.join('\n');
      const dlog = $('dev-log');
      if (dlog && ev.payload && ev.payload.logs) dlog.textContent = ev.payload.logs.join('\n');
    });

    try {
      state.info = await invoke('app_info');
      state.deck = await invoke('get_state');
      applyDeck(await invoke('get_snapshot'));
    } catch (e) {
      toast('Backend unavailable: ' + e);
      state.deck = { pages: [{ id: 'main', name: 'Main page', keys: Array(15).fill(null) }], current_page: 'main', selected_key: null, platform: '', config_path: '', imported_from_wdeck: false };
    }
    renderAll();
    await refreshPorts();
    const usb = state.ports.find((p) => p.usb);
    if (!(state.snapshot && state.snapshot.device && state.snapshot.device.connected)) {
      $('device-label').textContent = state.pickedPort ? state.pickedPort + ' · not checked' : (usb ? usb.name : 'No device');
    }
  }

  init();
})();
