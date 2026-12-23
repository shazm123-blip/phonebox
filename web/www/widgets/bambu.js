import { API, LOCALE, PANEL_HEADERS, agentClock, ago, api, curPage, fmtDur, fmtHM, h, pages, t } from '../main.js';
import { W } from '../registry.js';
import { every } from './helpers.js';

// ---------------------------------------------------------------- Bambu Lab printers: the print's progress and time left
// The agent holds the connection to each printer (Settings › General › Bambu Lab printers) and keeps its last report; the
// widget reads /api/bambu: the printers' names, the connections' states and the reports, never an address or a code. The
// time left counts down here between reports, from when the printer last sent it, and the finish time follows from it.
//
// A printer's camera (the X1, H2, P2S and X2D series) is a second view of the same printer: the agent pulls the picture
// from the printer's own stream on the local network and sends it as a picture. The phone asks for it now and then
// ("snapshot") or a few times a second ("live"). The address and the access code stay on the computer: the phone gets the
// picture and a kind of state, never the address, the code or the stream.

const STATUS = { RUNNING: 'printing', PREPARE: 'preparing', SLICING: 'preparing', INIT: 'preparing', PAUSE: 'paused', FINISH: 'finished', FAILED: 'failed' };
const ERR = (kind) => 'w.bambu.err.' + (['dns', 'refused', 'timeout'].includes(kind) ? 'network' : ['tls', 'pinChanged', 'auth', 'config', 'notLocal'].includes(kind) ? kind : 'other');
const temp = (v, target) => (v == null ? null : Math.round(v) + (target ? '/' + Math.round(target) : '') + '°');

// The states the agent answers with instead of a picture, as the text the phone shows.
const CAM_STATE = {
  starting: 'w.camera.starting',
  'no-ffmpeg': 'w.camera.noFfmpeg',
  unreachable: 'w.camera.unreachable',
  auth: 'w.bambu.cameraAuth',
  liveview: 'w.bambu.cameraLiveview',
  'no-picture': 'w.camera.noPicture',
  busy: 'w.camera.busy',
  config: 'w.bambu.err.config',
  notFound: 'w.bambu.notFound',
  dns: 'w.bambu.err.network',
  notLocal: 'w.bambu.err.notLocal',
};

/** The finish time: the clock time, with the weekday when it is not today. */
function finishAt(ms) {
  const d = new Date(Date.now() + ms);
  const day = d.toDateString() === new Date().toDateString() ? '' : d.toLocaleDateString(LOCALE, { weekday: 'short' }) + ' ';
  return day + fmtHM(d);
}

function card(p, o, cam) {
  const job = p.job || {};
  const kind = p.state !== 'connected' ? null : STATUS[job.status] || 'idle';
  const active = kind === 'printing' || kind === 'paused' || kind === 'preparing';
  const head = h('div', 'bb-head', h('span', 'mq-dot'), h('b', 'bb-name', p.name),
    h('span', 'bb-status', kind ? t('w.bambu.' + kind) + (active && job.percent != null ? ' · ' + job.percent + '%' : '')
      : p.state === 'error' ? t('w.offline') : p.state === 'connecting' ? t('panel.connecting') : t('w.bambu.off')));
  head.classList.add(p.state === 'connected' ? 'connected' : p.state);
  const rows = [head];
  // the camera's picture takes the room the card has left, between the printer's name and its progress
  if (cam) rows.push(cam);
  if (p.state === 'error') rows.push(h('div', 'st-error', t(ERR(p.errorKind))));
  if (kind) {
    const fill = h('i');
    fill.style.width = (kind === 'finished' ? 100 : active ? job.percent || 0 : 0) + '%';
    const bar = h('div', 'bb-bar', fill);
    bar.classList.add(kind);
    rows.push(bar);
    if (active && job.remainingMin != null) {
      // counted from when the printer sent it, on the agent's clock: a report a minute old shows a minute less. A paused
      // print does not count down: its time left is what the printer said
      const since = kind === 'printing' ? Math.max(0, agentClock() - (job.remainingAt || agentClock())) : 0;
      const left = Math.max(0, job.remainingMin * 60000 - since);
      rows.push(h('div', 'bb-time', h('b', null, t('w.bambu.left', { dur: fmtDur(left) })),
        kind === 'paused' ? null : h('span', null, t('w.bambu.done', { time: finishAt(left) }))));
    } else if (kind === 'failed' && job.errorCode) rows.push(h('div', 'st-error', t('w.bambu.error', { code: job.errorCode.toString(16).toUpperCase() })));
    const info = [];
    if (active && job.layers) info.push(t('w.bambu.layer', { n: job.layer || 0, total: job.layers }));
    if (o.file !== false && job.file && (active || kind === 'finished' || kind === 'failed')) info.push(job.file);
    if (info.length) { const line = h('div', 'bb-info', info.join(' · ')); line.dir = 'auto'; rows.push(line); }
    if (o.temps !== false) {
      const temps = [[t('w.bambu.nozzle'), temp(job.nozzle, job.nozzleTarget)], [t('w.bambu.bed'), temp(job.bed, job.bedTarget)], [t('w.bambu.chamber'), temp(job.chamber)]]
        .filter(([, v]) => v).map(([label, v]) => h('span', null, label + ' ', h('b', null, v)));
      if (temps.length) rows.push(h('div', 'bb-temps', ...temps));
    }
  }
  return h('div', 'bb-card', ...rows);
}

W.bambu = {
  needs: ['tick'],
  create(box, { o, page, w }) {
    let data = null, failed = false, lastKey = '';
    // the camera's mode: off (no camera), snapshot (a picture now and then) or live (a few pictures a second)
    const mode = String(o.camera || 'off').trim().toLowerCase(); // as the agent reads it
    // the camera belongs to the printer the widget names: a widget that shows every printer shows no camera
    const named = String(o.printer || '').trim();
    const on = (mode === 'snapshot' || mode === 'live') && named.length > 0;
    const gap = mode === 'live' ? 600 : 10000;
    const wkey = encodeURIComponent(`${page.id}/${w.id}`);
    const cams = new Map(); // each printer's camera: the picture, its note and the picture's address
    let alive = true, running = false;

    // the camera of one printer: its picture and the line under it (why there is no picture)
    const camOf = (name) => {
      let c = cams.get(name);
      if (!c) {
        const img = h('img', 'bb-cam-img');
        img.alt = '';
        const note = h('div', 'bb-cam-note');
        note.hidden = true;
        c = { img, note, url: null, rev: 0, el: h('div', 'bb-cam', img, note) };
        cams.set(name, c);
      }
      return c;
    };

    // the widget is on screen and the phone is awake: only then is a camera worth pulling
    const visible = () => alive && box.isConnected && !document.hidden && !document.body.classList.contains('night')
      && pages[curPage] === page && !box.closest('.stack-item:not(.active)');

    // the answer to one request, the picture read whole: both within the deadline, as a body that stalls after an abort
    // must not hold the loop either
    const ask = (name, fresh) => {
      const ctrl = new AbortController();
      let timer;
      const late = new Promise((_, fail) => { timer = setTimeout(() => { ctrl.abort(); fail(new Error('timeout')); }, 15000); });
      const work = (async () => {
        const r = await fetch(`${API}/bambu/camera?widget=${wkey}&printer=${encodeURIComponent(name)}&fresh=${fresh ? '1' : '0'}`,
          { cache: 'no-store', headers: PANEL_HEADERS, signal: ctrl.signal });
        if (r.status === 204) return { status: 204 };
        if (r.ok) return { status: r.status, blob: await r.blob() };
        return { status: r.status, body: await r.json().catch(() => ({})) };
      })();
      return Promise.race([work, late]).finally(() => clearTimeout(timer));
    };

    const pull = async (name, c) => {
      try {
        // a widget that shows no picture (it was hidden, or a download failed) asks for the latest one again
        const r = await ask(name, !c.img.classList.contains('on'));
        if (r.status === 204) return; // the agent has nothing newer than the picture on the screen
        if (r.blob) {
          const url = URL.createObjectURL(r.blob);
          // only the newest answer is shown: a decode that ends after a newer one, or after the camera is gone, is dropped
          const rev = ++c.rev;
          // the picture is decoded before it is shown, so the one on the screen never goes blank
          const probe = new Image();
          probe.onload = () => {
            if (!alive || cams.get(name) !== c || rev !== c.rev) { URL.revokeObjectURL(url); return; }
            if (c.url) URL.revokeObjectURL(c.url);
            c.url = url;
            c.img.src = url;
            c.img.classList.add('on');
            c.note.hidden = true;
          };
          probe.onerror = () => URL.revokeObjectURL(url);
          probe.src = url;
          return;
        }
        // a state instead of a picture: the phone is told why there is none
        c.rev++;
        c.img.classList.remove('on');
        c.note.textContent = t(CAM_STATE[r.body.state] || 'w.camera.noPicture');
        c.note.hidden = false;
      } catch (_) {
        c.rev++;
        c.img.classList.remove('on');
        c.note.textContent = t('w.offline');
        c.note.hidden = false;
      }
    };

    const loop = async () => {
      if (running) return;
      running = true;
      try {
        while (visible() && cams.size) {
          const started = Date.now();
          for (const [name, c] of cams) {
            if (!visible()) break;
            await pull(name, c);
          }
          if (!visible()) break;
          await new Promise((done) => setTimeout(done, Math.max(0, gap - (Date.now() - started))));
        }
        // off screen: the picture is old by the time it is back, so it is not shown as the live one
        if (!visible()) for (const c of cams.values()) c.img.classList.remove('on');
      } finally { running = false; }
    };

    // a printer that is no longer shown takes its camera with it, so nothing is pulled for it any more
    const keepCams = (printers) => {
      for (const [name, c] of cams) {
        if (printers.some((p) => p.name === name)) continue;
        c.rev++;
        if (c.url) URL.revokeObjectURL(c.url);
        cams.delete(name);
      }
    };

    const load = () => api('/bambu', 'GET', 5000).then((r) => { data = r; failed = false; }, () => { failed = true; });
    const render = () => {
      // the countdown is in minutes: draw again when the minute changes, not on every tick
      const key = JSON.stringify([data, failed, Math.floor(Date.now() / 60000)]);
      if (key === lastKey) return;
      lastKey = key;
      const want = String(o.printer || '').trim().toLowerCase();
      const printers = data && data.enabled ? (data.printers || []).filter((p) => !want || p.name.toLowerCase() === want) : [];
      keepCams(printers);
      if (!data) { box.replaceChildren(h('div', 'empty', t(failed ? 'w.unavailable' : 'w.loading'))); return; }
      if (!data.enabled) { box.replaceChildren(h('div', 'empty', t('w.bambu.turnOn'))); return; }
      if (!printers.length) { box.replaceChildren(h('div', 'empty', t(want ? 'w.bambu.notFound' : 'w.bambu.none'))); return; }
      // the camera of a printer keeps its picture while the card is drawn again, so it does not go blank
      const list = h('div', 'bb-list', ...printers.map((p) => card(p, o, on ? camOf(p.name).el : null)));
      // a request that failed keeps the last answer on screen, and says how old it is
      box.replaceChildren(...[failed && data.at ? h('div', 'st-error', t('w.bambu.stale', { age: ago(data.at) })) : null, list].filter(Boolean));
      if (on) loop();
    };
    const tick = every(10000, async () => { await load(); if (data && !failed) data.at = Date.now(); render(); });
    return {
      // back on screen (a page switch, the night screen's end, the app resumed): the camera is pulled again at once,
      // not only when the printer's data next changes
      update: () => { tick(); render(); if (on && cams.size && visible()) loop(); },
      destroy: () => {
        alive = false;
        for (const c of cams.values()) { if (c.url) URL.revokeObjectURL(c.url); c.img.removeAttribute('src'); }
        cams.clear();
      },
    };
  },
};
