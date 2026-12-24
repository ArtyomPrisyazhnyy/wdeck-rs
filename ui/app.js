/* Wdeck-rs front-end. Talks to the Rust side through Tauri commands. */
(() => {
  'use strict';

  const tauri = window.__TAURI__;
  const invoke = tauri ? tauri.core.invoke : async () => { throw new Error('Tauri IPC unavailable'); };
  const listen = tauri && tauri.event ? tauri.event.listen : async () => () => {};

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
    back: '<path d="M15 6l-6 6 6 6"/>',
    script: '<path d="M7 4.5h10v15H7z"/><path d="M9.5 8.5h5M9.5 12h5M9.5 15.5h3"/>',
  };
  const icon = (name) => '<svg viewBox="0 0 24 24" aria-hidden="true">' + (I[name] || I.keyboard) + '</svg>';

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

  function keyInner(key) {
    if (!key) return '<span class="key-plus">+</span>';
    const a = ACTIONS.get(key.type);
    const title = (key.title || '').replace(/\|/g, '\n');
    return '<div class="key-content"><span class="key-icon">' + icon(a ? a.icon : 'keyboard') + '</span>' +
      (title ? '<span class="key-title"></span>' : '') + '</div>';
  }

  function paintKey(el, key) {
    el.innerHTML = keyInner(key);
    el.classList.toggle('empty', !key);
    if (key) {
      el.style.setProperty('--cell-color', key.color || 'var(--border)');
      const t = el.querySelector('.key-title');
      if (t) t.textContent = (key.title || '').replace(/\|/g, '\n');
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
        el.addEventListener('dblclick', async (e) => {
          e.preventDefault();
          try { applyDeck(await invoke('trigger_key', { index: i })); } catch (err) { toast(String(err)); }
        });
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

  function applyLive() {
    const live = state.snapshot && state.snapshot.live;
    const grid = $('grid');
    if (!live || !grid.children.length) return;
    Array.from(grid.children).forEach((el, i) => {
      el.classList.toggle('pressed', !!(live[i] && live[i].pressed));
      if (live[i] && live[i].label) {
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

  function showView(view) {
    document.querySelectorAll('.nav-btn').forEach((b) => b.classList.toggle('active', b.dataset.view === view));
    const editor = view === 'editor';
    document.querySelector('.workspace').hidden = !editor;
    $('view-panel').hidden = editor;
    if (editor) return;
    const extra = $('view-extra');
    extra.innerHTML = '';
    const settings = (state.deck && state.deck.settings) || {};
    const integ = (state.deck && state.deck.integrations) || {};
    if (view === 'devices') {
      $('view-title').textContent = 'Devices';
      $('view-text').textContent = 'Pick a serial port, connect, and control brightness, baud and calibration.';
      extra.innerHTML = '<div class="form-grid">' +
        field('Serial port', 'dev-port', state.pickedPort || settings.manual_port || '') +
        field('Baud rate', 'dev-baud', settings.baud || 250000, 'number') +
        field('Brightness', 'dev-bright', settings.brightness == null ? 255 : settings.brightness, 'number') +
        '<label>Auto-connect</label><input type="checkbox" id="dev-auto"' + (settings.auto_connect !== false ? ' checked' : '') + ' />' +
        '<label>Cancel calibration on connect</label><input type="checkbox" id="dev-calib"' + (settings.cancel_calib !== false ? ' checked' : '') + ' />' +
        '</div><div class="dropdown-actions" style="justify-content:flex-start;margin-top:16px">' +
        '<button class="btn" id="dev-refresh">Refresh ports</button>' +
        '<button class="btn primary" id="dev-connect">Connect</button>' +
        '<button class="btn" id="dev-disconnect">Disconnect</button>' +
        '<button class="btn" id="dev-calib-cancel">CALIB_CANCEL</button>' +
        '<button class="btn" id="dev-calib-start">Calibrate</button>' +
        '<button class="btn" id="dev-resend">Send pictures again</button>' +
        '</div><div class="serial-log" id="dev-log"></div>';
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
      $('view-text').textContent = 'Live Serial v2 log. Quick commands talk to the connected deck.';
      extra.innerHTML = '<div class="dropdown-actions" style="justify-content:flex-start">' +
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
