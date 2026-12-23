import { LOCALE, api, h, haptic, t } from '../main.js';
import { W } from '../registry.js';
import { every } from './helpers.js';

// ---------------------------------------------------------------- AI usage: all-computer AI token consumption & burn rate
// Reads /api/ai-usage from the desktop agent and displays live burn rate, range totals, cache hit rate, trend bars and
// top tools. Tapping the range or source chips switches between Today / 7d / 30d and All / Cindy / External.

const RANGES = ['today', '7d', '30d'];
const ORIGINS = ['all', 'cindy', 'external'];

function fmtTokens(n) {
  const v = Number(n) || 0;
  if (v >= 1e9) return (v / 1e9).toFixed(v >= 1e10 ? 0 : 1) + 'B';
  if (v >= 1e6) return (v / 1e6).toFixed(v >= 1e7 ? 0 : 1) + 'M';
  if (v >= 1e3) return (v / 1e3).toFixed(v >= 1e4 ? 0 : 1) + 'K';
  return String(Math.round(v));
}

function entryTotal(e) {
  return (e.input || 0) + (e.output || 0) + (e.cacheRead || 0) + (e.cacheWrite || 0);
}

function matchesOrigin(entry, origin) {
  return origin === 'all' || entry.origin === origin;
}

function summarize(data, range, origin) {
  const daily = Array.isArray(data.daily) ? data.daily : [];
  const hourly = Array.isArray(data.hourlyToday) ? data.hourlyToday : [];
  const sliceDays = range === 'today' ? daily.slice(-1) : range === '7d' ? daily.slice(-7) : daily;
  const byTool = new Map();
  let total = 0;
  let subagents = 0;
  let recovered = 0;

  for (const d of sliceDays) {
    for (const e of d.entries || []) {
      if (!matchesOrigin(e, origin)) continue;
      const tok = entryTotal(e);
      if (tok <= 0) continue;
      total += tok;
      if (e.origin === 'cindy') {
        const children = Math.min(tok, Math.max(0, Number(e.subagentTokens) || 0));
        subagents += children;
        recovered += Math.min(children, Math.max(0, Number(e.subagentRecoveredTokens) || 0));
      }
      const key = e.toolId || e.toolName || 'other';
      const cur = byTool.get(key) || { name: e.toolName || key, total: 0 };
      cur.total += tok;
      byTool.set(key, cur);
    }
  }

  let bars;
  if (range === 'today') {
    bars = hourly.map((slot) => {
      let sum = 0;
      for (const e of slot.entries || []) {
        if (!matchesOrigin(e, origin)) continue;
        sum += typeof e.total === 'number' ? e.total : entryTotal(e);
      }
      return { label: String(slot.hour).padStart(2, '0'), value: sum };
    });
  } else {
    const days = range === '7d' ? daily.slice(-7) : daily.slice(-14);
    bars = days.map((d) => {
      let sum = 0;
      for (const e of d.entries || []) {
        if (!matchesOrigin(e, origin)) continue;
        sum += entryTotal(e);
      }
      return { label: String(d.day || '').slice(-2), value: sum };
    });
  }

  const tools = [...byTool.values()].sort((a, b) => b.total - a.total).slice(0, 6);
  const live = data.live || {};
  const burn = live.burnRatePerMin?.[origin] ?? 0;
  const cachePct = live.lastHourCacheHitPct?.[origin];
  const streak = origin === 'cindy'
    ? (data.streak?.currentCindy ?? 0)
    : origin === 'external'
      ? (data.streak?.currentExternal ?? 0)
      : (data.streak?.currentAll ?? 0);

  return { total, subagents, recovered, tools, bars, burn, cachePct, streak };
}

W['ai-usage'] = {
  needs: ['tick'],
  create(box, { o }) {
    let data = null, problem = '', lastKey = '';
    let range = RANGES.includes(o.defaultRange) ? o.defaultRange : '30d';
    let origin = ORIGINS.includes(o.defaultOrigin) ? o.defaultOrigin : 'all';

    const rangeBtn = h('button', 'aiu-chip');
    rangeBtn.type = 'button';
    const originBtn = h('button', 'aiu-chip');
    originBtn.type = 'button';
    const liveBadge = h('span', 'aiu-live');
    const controls = h('div', 'aiu-controls', liveBadge, originBtn, rangeBtn);
    const body = h('div', 'aiu-body');
    box.append(h('div', 'w-title', h('span', 'aiu-title', t('w.aiUsage.title')), controls), body);

    const load = () => api('/ai-usage', 'GET', 10000).then(
      (r) => { data = r; problem = ''; },
      (e) => { problem = e?.status === 404 ? 'w.aiUsage.notHere' : 'w.unavailable'; return false; },
    );

    const render = () => {
      const key = JSON.stringify([data?.updatedAt, data?.today, problem, range, origin, LOCALE]);
      if (key === lastKey) return;
      lastKey = key;

      const why = problem || (!data ? 'w.loading' : '');
      controls.hidden = !!why;
      body.hidden = !!why;
      box.querySelector('.empty')?.remove();
      if (why) {
        body.replaceChildren();
        box.append(h('div', 'empty', t(why)));
        return;
      }

      const s = summarize(data, range, origin);
      rangeBtn.textContent = t(`w.aiUsage.${range}`) + ' ⇄';
      originBtn.textContent = t(`w.aiUsage.${origin}`) + ' ⇄';
      liveBadge.textContent = t('w.aiUsage.burnRate', { rate: fmtTokens(s.burn) });

      const cacheStr = typeof s.cachePct === 'number' ? `${Math.round(s.cachePct)}%` : '—';
      const summary = h(
        'div',
        'aiu-summary',
        h('div', 'aiu-kpi', h('div', 'aiu-val', fmtTokens(s.total)), h('div', 'aiu-lbl', t('w.aiUsage.tokens'))),
        h('div', 'aiu-kpi', h('div', 'aiu-val', cacheStr), h('div', 'aiu-lbl', t('w.aiUsage.cacheHit'))),
        h('div', 'aiu-kpi', h('div', 'aiu-val', t('w.aiUsage.streak', { n: s.streak })), h('div', 'aiu-lbl', t(`w.aiUsage.${origin}`))),
      );

      if (s.total <= 0 && s.burn <= 0) {
        body.replaceChildren(summary, h('div', 'empty', t('w.aiUsage.nothing')));
        return;
      }

      const maxBar = Math.max(1, ...s.bars.map((b) => b.value));
      const chart = h(
        'div',
        'aiu-chart',
        ...s.bars.map((b, idx) => {
          const fill = h('i');
          fill.style.height = Math.round((b.value / maxBar) * 1000) / 10 + '%';
          const showLbl = s.bars.length <= 14 || idx % 4 === 0 || idx === s.bars.length - 1;
          return h('div', 'aiu-col' + (idx === s.bars.length - 1 ? ' now' : ''), h('div', 'aiu-bar-wrap', fill), h('span', 'aiu-lbl', showLbl ? b.label : ''));
        }),
      );

      const maxTool = Math.max(1, s.tools[0]?.total || 1);
      const list = h(
        'div',
        'aiu-list',
        ...s.tools.map((item) => {
          const fill = h('i');
          fill.style.width = Math.round((item.total / maxTool) * 1000) / 10 + '%';
          return h('div', 'aiu-row', h('span', 'aiu-name', item.name), h('span', 'aiu-num', fmtTokens(item.total)), h('div', 'aiu-track', fill));
        }),
      );

      if (s.subagents > 0) {
        list.prepend(h('div', 'aiu-kpi',
          h('div', 'aiu-row', h('span', 'aiu-name', t('w.aiUsage.subagents')), h('span', 'aiu-num', fmtTokens(s.subagents))),
          h('div', 'aiu-row', h('span', 'aiu-name', t('w.aiUsage.recovered')), h('span', 'aiu-num', fmtTokens(s.recovered))),
        ));
      }
      body.replaceChildren(summary, chart, list);
    };

    rangeBtn.addEventListener('click', () => {
      haptic();
      range = RANGES[(RANGES.indexOf(range) + 1) % RANGES.length];
      render();
    });
    originBtn.addEventListener('click', () => {
      haptic();
      origin = ORIGINS[(ORIGINS.indexOf(origin) + 1) % ORIGINS.length];
      render();
    });

    const tick = every(15_000, async () => { const ok = await load(); render(); return ok; }, 10_000);
    return { update: () => { tick(); render(); } };
  },
};
