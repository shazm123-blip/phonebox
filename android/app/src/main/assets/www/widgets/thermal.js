import { LOCALE, api, h, haptic, t } from '../main.js';
import { W } from '../registry.js';
import { every } from './helpers.js';

// ---------------------------------------------------------------- Thermal: rootless fans, temps, power & hardware HUD
// Reads /api/thermal from the desktop agent and renders the frosted-glass thermal telemetry HUD.

const WINDOWS = ['10m', '30m', '1h'];
const MODES = ['auto', 'quiet', 'balanced', 'strongCooling', 'manual'];

function svgEl(tag, attrs = {}, children = []) {
  const el = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v));
  for (const c of children) el.appendChild(c);
  return el;
}

function fmtRpm(v) { return String(Math.round(Number(v) || 0)); }
function fmtTemp(v, unit = '°') { return typeof v === 'number' && Number.isFinite(v) ? `${Math.round(v)}${unit}` : '—'; }
function fmtWatts(v) { return `${Math.round(Number(v) || 0)} W`; }

function fmtCompactRate(bps) {
  const v = Math.max(0, Number(bps) || 0);
  if (v >= 1e9) return `${(v / 1e9).toFixed(1)} GB`;
  if (v >= 1e6) return `${(v / 1e6).toFixed(v >= 1e7 ? 0 : 1)} MB`;
  if (v >= 1e3) return `${Math.round(v / 1e3)} KB`;
  return `${Math.round(v)} B`;
}

function fmtStorage(usedGb, totalGb) {
  const fmt = (gb, intPref) => {
    if (gb >= 1000) {
      const tb = gb / 1000;
      return intPref && Math.abs(Math.round(tb) - tb) < 0.06 ? `${Math.round(tb)} TB` : `${tb.toFixed(2)} TB`;
    }
    return `${Math.round(gb)} GB`;
  };
  return `${fmt(usedGb || 0, false)} / ${fmt(totalGb || 0, true)}`;
}

function fmtMem(usedGb, totalGb) {
  const tot = Math.abs(Math.round(totalGb) - totalGb) < 0.05 ? `${Math.round(totalGb)} GB` : `${totalGb.toFixed(1)} GB`;
  return `${(usedGb || 0).toFixed(1)} GB / ${tot}`;
}

function fmtClock(ts) {
  if (!ts) return '—';
  const d = new Date(ts * 1000);
  return `${d.getHours()}:${String(d.getMinutes()).padStart(2, '0')}`;
}

function fanRotorSvg(spinning) {
  const blades = [];
  for (let i = 0; i < 7; i++) {
    const deg = (i * 360) / 7;
    blades.push(svgEl('path', {
      d: 'M16 12 C18.5 7.5 23.5 7 25 11.5 C22 12.2 19.5 13 17.8 14.8 Z',
      fill: 'currentColor',
      transform: `rotate(${deg} 16 16)`,
      opacity: spinning ? '0.88' : '0.45',
    }));
  }
  return svgEl('svg', { viewBox: '0 0 32 32', class: `th-rotor${spinning ? ' spin' : ''}`, 'aria-hidden': 'true' }, [
    svgEl('circle', { cx: 16, cy: 16, r: 14.5, fill: 'none', stroke: 'currentColor', 'stroke-width': '1.2', opacity: '0.35' }),
    ...blades,
    svgEl('circle', { cx: 16, cy: 16, r: 4, fill: 'currentColor', opacity: '0.28' }),
    svgEl('circle', { cx: 16, cy: 16, r: 4, fill: 'none', stroke: 'currentColor', 'stroke-width': '1', opacity: '0.6' }),
  ]);
}

function renderTempSvg(points) {
  const w = 320, h = 92, axisW = 28, pw = w - axisW;
  const vals = points.flatMap((p) => [p.cpu, p.gpu, p.ssd, p.battery]).filter((v) => typeof v === 'number');
  const lo = vals.length ? Math.max(10, Math.floor((Math.min(...vals) - 4) / 10) * 10) : 20;
  let hi = vals.length ? Math.ceil((Math.max(...vals) + 4) / 10) * 10 : 60;
  if (hi - lo < 30) hi = lo + 30;
  const step = hi - lo > 60 ? 20 : 10;
  const yOf = (v) => 8 + (h - 14) * (1 - Math.max(0, Math.min(1, (v - lo) / (hi - lo))));
  const xOf = (i) => points.length <= 1 ? pw : (i / (points.length - 1)) * pw;

  const kids = [];
  for (let tick = lo; tick <= hi + 0.1; tick += step) {
    const y = yOf(tick);
    kids.push(svgEl('line', { x1: 0, y1: y, x2: pw, y2: y, class: 'th-grid' }));
    const lbl = svgEl('text', { x: w - 1, y: y + 3, 'text-anchor': 'end', class: 'th-axis' });
    lbl.textContent = `${Math.round(tick)}°`;
    kids.push(lbl);
  }

  const line = (key, cls, dot) => {
    let d = '', last = null;
    points.forEach((p, i) => {
      const v = p[key];
      if (typeof v !== 'number') return;
      const x = xOf(i), y = yOf(v);
      d += `${last ? 'L' : 'M'}${x.toFixed(1)} ${y.toFixed(1)}`;
      last = [x, y];
    });
    if (points.length === 1 && last) d = `M0 ${last[1].toFixed(1)}L${last[0].toFixed(1)} ${last[1].toFixed(1)}`;
    if (d) kids.push(svgEl('path', { d, fill: 'none', class: cls }));
    if (dot && last) {
      kids.push(svgEl('circle', { cx: last[0], cy: last[1], r: 5.5, class: 'th-head-glow' }));
      kids.push(svgEl('circle', { cx: last[0], cy: last[1], r: 2.8, class: 'th-head-dot' }));
    }
  };
  line('battery', 'th-line th-line-bat', false);
  line('ssd', 'th-line th-line-ssd', false);
  line('gpu', 'th-line th-line-gpu', false);
  line('cpu', 'th-line th-line-cpu', true);
  return svgEl('svg', { viewBox: `0 0 ${w} ${h}`, class: 'th-chart-svg', preserveAspectRatio: 'none' }, kids);
}

function renderGpuSpark(history) {
  const pts = history.length > 1 ? history : [history[0] || 0, history[0] || 0];
  const w = 140, h = 28;
  const coords = pts.map((v, i) => [
    (i / Math.max(1, pts.length - 1)) * w,
    2 + (h - 4) * (1 - Math.max(0, Math.min(1, v / 100))),
  ]);
  const d = coords.map(([x, y], i) => `${i === 0 ? 'M' : 'L'}${x.toFixed(1)} ${y.toFixed(1)}`).join('');
  return svgEl('svg', { viewBox: `0 0 ${w} ${h}`, class: 'th-spark-svg', preserveAspectRatio: 'none' }, [
    svgEl('line', { x1: 0, y1: h - 2, x2: w, y2: h - 2, class: 'th-grid' }),
    svgEl('path', { d, fill: 'none', class: 'th-spark-line' }),
  ]);
}

W.thermal = {
  needs: ['tick'],
  create(box, { o }) {
    box.classList.add('w-thermal');
    let data = null, problem = '', lastKey = '', appsOpen = false;
    let win = WINDOWS.includes(o.defaultWindow) ? o.defaultWindow : '10m';

    const shell = h('div', 'th-shell');
    box.append(shell);

    const load = () => api(`/thermal?window=${encodeURIComponent(win)}`, 'GET', 8000).then(
      (r) => { data = r; problem = ''; },
      (e) => { problem = e?.status === 404 ? 'w.thermal.notHere' : 'w.unavailable'; return false; },
    );

    const render = () => {
      const key = JSON.stringify([data?.updatedAt, problem, win, appsOpen, LOCALE]);
      if (key === lastKey) return;
      lastKey = key;
      shell.replaceChildren();

      const why = problem || (!data ? 'w.loading' : '');
      if (why) {
        shell.append(h('div', 'empty', t(why)));
        return;
      }

      // Header
      const header = h('div', 'th-head',
        h('div', 'th-brand',
          h('span', 'th-badge', '✳'),
          h('span', 'th-title', t('w.thermal.title')),
          data.host?.readOnly ? h('span', 'th-ro', t('w.thermal.readOnly')) : null,
        ),
        h('span', 'th-chip', data.host?.chip || 'Mac'),
      );

      // Fans
      const fans = Array.isArray(data.fans) ? data.fans : [];
      const fanRow = h('div', 'th-fans');
      if (fans.length === 0) {
        fanRow.append(h('div', 'th-passive', t('w.thermal.passive')));
      } else {
        fans.slice(0, 2).forEach((f, idx) => {
          const span = Math.max(1, (f.maxRpm || 0) - (f.minRpm || 0));
          const frac = f.rpm > 0 ? Math.max(0.06, Math.min(1, (f.rpm - f.minRpm) / span)) : 0;
          const tFrac = f.targetRpm > 0 ? Math.max(0.06, Math.min(1, (f.targetRpm - f.minRpm) / span)) : frac;
          const fill = h('div', 'th-slider-fill');
          fill.style.width = `${(frac * 100).toFixed(1)}%`;
          const thumb = h('div', 'th-slider-thumb');
          thumb.style.left = `${(tFrac * 100).toFixed(1)}%`;
          const meta = h('div', 'th-fan-head',
            idx === 0 ? fanRotorSvg(f.rpm > 60) : null,
            h('div', `th-fan-nums${idx === 1 ? ' right' : ''}`,
              h('div', 'th-fan-name', f.name || `Fan ${idx + 1}`),
              h('div', 'th-fan-rpm', h('b', '', fmtRpm(f.rpm)), h('small', '', ' rpm')),
            ),
            idx === 1 ? fanRotorSvg(f.rpm > 60) : null,
          );
          fanRow.append(h('div', 'th-fan',
            meta,
            h('div', 'th-slider', fill, thumb),
            h('div', 'th-fan-range',
              h('span', '', `Min ${fmtRpm(f.minRpm)}`),
              h('span', '', `Target ${fmtRpm(f.targetRpm)}`),
              h('span', '', `Max ${fmtRpm(f.maxRpm)}`),
            ),
          ));
        });
      }

      const activeMode = String(data.fanMode || 'auto').toLowerCase() === 'manual' ? 'manual' : 'auto';
      const modeBar = h('div', 'th-modes', ...MODES.map((m) =>
        h('span', `th-mode${m === activeMode ? ' on' : ''}`, t(`w.thermal.mode.${m}`)),
      ));
      const domTemp = fmtTemp(data.temps?.dominantTemp ?? data.temps?.cpu ?? data.temps?.gpu, '°C');
      const ruleNote = h('div', 'th-rule', t('w.thermal.ruleCaption', { temp: domTemp }));

      // Temperature + Fans chart
      const pts = Array.isArray(data.series?.[win]) ? data.series[win] : [];
      const peakVals = [
        ...pts.flatMap((p) => [p.cpu, p.gpu, p.ssd, p.battery]),
        data.temps?.cpu, data.temps?.gpu, data.temps?.ssd, data.temps?.battery, data.temps?.peak,
      ].filter((v) => typeof v === 'number' && Number.isFinite(v));
      const peakTemp = peakVals.length ? Math.max(...peakVals) : data.temps?.peak;
      const winBtns = h('div', 'th-wins', ...WINDOWS.map((wKey) => {
        const btn = h('button', `th-win${wKey === win ? ' on' : ''}`, wKey);
        btn.type = 'button';
        btn.onclick = () => {
          win = wKey;
          haptic();
          lastKey = '';
          render();
          if (!Array.isArray(data?.series?.[wKey]) || !data.series[wKey].length) {
            load().then(() => render());
          }
        };
        return btn;
      }));
      const tempHead = h('div', 'th-sec-head',
        h('div', 'th-sec-left',
          h('b', '', t('w.thermal.temperature')),
          h('span', 'th-peak', `${t('w.thermal.peak')} ${fmtTemp(peakTemp, '°C')}`),
          h('span', 'th-status', `• ${t(`w.thermal.status.${data.temps?.status || 'normal'}`)}`),
        ),
        winBtns,
      );
      const legend = h('div', 'th-legend',
        h('span', '', h('i', 'th-sw cpu'), 'CPU ', h('b', '', fmtTemp(data.temps?.cpu))),
        h('span', '', h('i', 'th-sw gpu'), 'GPU ', h('b', '', fmtTemp(data.temps?.gpu))),
        h('span', '', h('i', 'th-sw ssd'), 'SSD ', h('b', '', fmtTemp(data.temps?.ssd))),
        h('span', '', h('i', 'th-sw bat'), t('w.thermal.battery'), ' ', h('b', '', fmtTemp(data.temps?.battery))),
      );
      const fanSlots = Math.max(24, Math.min(48, pts.length || 24));
      const fanMaxPct = Math.max(35, Math.min(100, Math.max(0, ...pts.map((p) => p.fanPct || 0)) * 1.18));
      const fanBars = h('div', 'th-fan-bars');
      for (let i = 0; i < fanSlots; i++) {
        const pi = i - (fanSlots - pts.length);
        const pct = pi >= 0 && pts[pi] ? (pts[pi].fanPct || 0) : 0;
        const bar = h('i', pct > 0 ? 'on' : '');
        bar.style.height = `${pct > 0 ? Math.max(24, Math.min(100, (pct / fanMaxPct) * 100)) : 14}%`;
        fanBars.append(bar);
      }
      const startTime = pts.length ? fmtClock(pts[0].t) : '—';
      const midTime = pts.length ? fmtClock(pts[Math.floor(pts.length / 2)].t) : '—';
      const timeAxis = h('div', 'th-times',
        h('span', '', startTime),
        pts.length >= 4 && midTime !== startTime ? h('span', '', midTime) : h('span', '', ''),
        h('span', '', t('w.thermal.now')),
      );

      // 2x3 Hardware Grid
      const cpuCores = Array.isArray(data.cpu?.cores) ? data.cpu.cores : [];
      const coreBars = h('div', 'th-cores', ...cpuCores.map((c) => {
        const fill = h('i', c.kind === 'p' ? 'p' : 'e');
        fill.style.height = `${Math.max(8, Math.min(100, c.load || 0))}%`;
        return h('span', 'th-core', fill);
      }));
      const cpuLabel = `${Math.round(data.cpu?.pct || 0)}%${data.cpu?.freqGhz ? ` · ${data.cpu.freqGhz.toFixed(2)} GHz` : ''}`;

      const mem = data.memory || {};
      const memTot = Math.max(1, mem.totalGb || 1);
      const activeC = Math.round(((mem.activeGb || 0) + (mem.wiredGb || 0)) / memTot * 32);
      const compC = Math.round((mem.compressedGb || 0) / memTot * 32);
      const memCells = h('div', 'th-mem-grid');
      for (let i = 0; i < 32; i++) {
        const cls = i < activeC ? 'a' : i < activeC + compC ? 'c' : 'f';
        memCells.append(h('i', cls));
      }

      const netDownH = Array.isArray(data.network?.historyDown) ? data.network.historyDown : [];
      const netUpH = Array.isArray(data.network?.historyUp) ? data.network.historyUp : [];
      const makeDots = (arr) => {
        const tail = arr.slice(-18);
        const pad = Array(Math.max(0, 18 - tail.length)).fill(0).concat(tail);
        const mx = Math.max(2048, ...pad);
        return h('div', 'th-dot-row', ...pad.map((v) => {
          const d = h('i');
          d.style.opacity = v > 1 ? String((0.28 + 0.72 * Math.min(1, Math.log10(v + 1) / Math.log10(mx + 1))).toFixed(2)) : '0.14';
          return d;
        }));
      };

      const rH = (data.storage?.historyRead || []).slice(-22);
      const wH = (data.storage?.historyWrite || []).slice(-22);
      const diskMax = Math.max(262144, ...rH, ...wH);
      const diskBars = h('div', 'th-disk-wave');
      for (let i = 0; i < 22; i++) {
        const rv = rH[i - (22 - rH.length)] || 0;
        const wv = wH[i - (22 - wH.length)] || 0;
        const rPct = rv > 128 ? Math.max(10, Math.min(100, Math.pow(rv / diskMax, 0.45) * 100)) : 0;
        const wPct = wv > 128 ? Math.max(10, Math.min(100, Math.pow(wv / diskMax, 0.45) * 100)) : 0;
        const rEl = h('i', 'r'); rEl.style.height = `${rPct}%`;
        const wEl = h('i', 'w'); wEl.style.height = `${wPct}%`;
        diskBars.append(h('span', 'th-disk-col', h('span', 'top', rEl), h('span', 'bot', wEl)));
      }

      const pwr = data.power || {};
      const powerCell = h('div', 'th-power-flow',
        h('div', 'th-pf-side', h('span', '', '🔌'), h('b', '', fmtWatts(pwr.adapterWatts))),
        h('div', 'th-pf-orb', h('span', 'orb'), h('b', '', fmtWatts(pwr.systemWatts))),
        h('div', 'th-pf-side', h('span', '', '🔋'), h('b', '', fmtWatts(Math.abs(pwr.batteryWatts || 0)))),
      );

      const grid = h('div', 'th-grid-2x3',
        h('div', 'th-tile', h('div', 'th-tile-head', h('span', '', 'CPU'), h('b', '', cpuLabel)), coreBars),
        h('div', 'th-tile', h('div', 'th-tile-head', h('span', '', t('w.thermal.memory')), h('b', '', fmtMem(mem.usedGb, mem.totalGb))), memCells),
        h('div', 'th-tile', h('div', 'th-tile-head', h('span', '', t('w.thermal.network')), h('b', '', `↓${fmtCompactRate(data.network?.downBps)} ↑${fmtCompactRate(data.network?.upBps)}`)), h('div', 'th-dots', makeDots(netDownH), makeDots(netUpH))),
        h('div', 'th-tile', h('div', 'th-tile-head', h('span', '', 'GPU'), h('b', '', `${Math.round(data.gpu?.pct || 0)}%`)), renderGpuSpark(data.gpu?.history || [])),
        h('div', 'th-tile', h('div', 'th-tile-head', h('span', '', t('w.thermal.storage')), h('b', '', fmtStorage(data.storage?.usedGb, data.storage?.totalGb))), diskBars),
        h('div', 'th-tile', h('div', 'th-tile-head', h('span', '', t('w.thermal.power')), h('b', '', pwr.batteryPct != null ? `⚡ ${Math.round(pwr.batteryPct)}%` : 'AC')), powerCell),
      );

      // Top CPU Apps
      const top = data.topApps || { appCount: 0, totalCpuPct: 0, apps: [] };
      const topBtn = h('button', 'th-apps-head',
        h('b', '', t('w.thermal.topApps')),
        h('span', 'th-apps-meta', `${top.appCount} · ${Math.round(top.totalCpuPct || 0)}% ${appsOpen ? '⌃' : '⌄'}`),
      );
      topBtn.type = 'button';
      topBtn.onclick = () => { appsOpen = !appsOpen; haptic(); lastKey = ''; render(); };

      const segBar = h('div', 'th-apps-bar');
      const denom = Math.max(100, top.totalCpuPct || 0);
      (top.apps || []).slice(0, 5).forEach((a, i) => {
        const s = h('i', `s${i}`);
        s.style.width = `${Math.max(a.cpu > 0.3 ? 2 : 0, Math.min(100, (a.cpu / denom) * 100)).toFixed(1)}%`;
        segBar.append(s);
      });
      const chips = h('div', 'th-apps-chips', ...(top.apps || []).slice(0, 3).map((a, i) =>
        h('span', 'th-app-chip', h('i', `s${i}`), `${a.title || a.name} `, h('b', '', `${Math.round(a.cpu || 0)}%`)),
      ));
      const topSec = h('div', 'th-apps', topBtn, segBar, chips);
      if (appsOpen && top.apps?.length) {
        topSec.append(h('div', 'th-apps-list', ...top.apps.slice(0, 8).map((a) =>
          h('div', 'th-app-row', h('span', '', a.title || a.name), h('b', '', `${(a.cpu || 0).toFixed(1)}%`)),
        )));
      }

      // Footer Uptime
      const sec = Math.max(0, Math.floor(data.uptimeSec || 0));
      const d = Math.floor(sec / 86400), hr = Math.floor((sec % 86400) / 3600), mn = Math.floor((sec % 3600) / 60), s = sec % 60;
      const footer = h('div', 'th-foot',
        h('span', 'th-up', `Up ${d > 0 ? `${d}d ` : ''}${hr}h ${mn}m ${s}s`),
      );

      const leftCol = h('div', 'th-col', fanRow, modeBar, ruleNote, tempHead, legend, renderTempSvg(pts), h('div', 'th-fans-strip', fanBars, h('span', 'th-axis', 'Fans')), timeAxis);
      const rightCol = h('div', 'th-col', grid, topSec);
      shell.append(header, h('div', 'th-cols', leftCol, rightCol), footer);
    };

    const poll = every(2000, () => load().then(() => render()));
    return {
      update() { poll(); render(); },
    };
  },
};
