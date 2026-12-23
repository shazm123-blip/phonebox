import { D, LOCALE, ago, h, t } from '../main.js';
import { W } from '../registry.js';
import { lines } from './helpers.js';

// ---------------------------------------------------------------- Hermes Office
// The agent reads Hermes' own stores (profile state and the kanban board) read-only while Settings › Hermes ›
// "Show the Hermes Office" is on, and puts the result in the "work" frame as `hermes`: null while the switch is
// off. Task titles travel only while the title switch is on; the counts always do. Nothing here writes anything.
// Layout adapts to the widget's width and height, and to the options below.

const STATUS_COLOR = { busy: '#4ade80', idle: '#fbbf24', offline: '#6b7280' };
const STATUS_KEY = { busy: 'w.hermes.working', idle: 'w.hermes.idle', offline: 'w.hermes.offlineAgent' };
const GLYPH = { blocked: '!', triage: '○', todo: '○', scheduled: '○', ready: '◇', review: '◇', doing: '◌', running: '◌', in_progress: '◌', done: '✓', completed: '✓', archived: '✓' };
// The board's own statuses fold into the four groups the widget shows, in that order. A board with custom states
// still lands somewhere: anything unrecognised counts as backlog work, never as done.
const BUCKETS = [
  { key: 'backlog', cls: 'backlog', label: 'w.hermes.backlog', statuses: ['triage', 'todo', 'scheduled', 'ready', 'review', 'open', 'new', 'backlog'] },
  { key: 'blocked', cls: 'blocked', label: 'w.hermes.blocked', statuses: ['blocked'] },
  { key: 'running', cls: 'running', label: 'w.hermes.running', statuses: ['running', 'doing', 'in_progress', 'active'] },
  { key: 'done', cls: 'done', label: 'w.hermes.done', statuses: ['done', 'completed', 'archived'] },
];
const bucketOf = (status) => {
  const s = String(status || 'todo').trim().toLowerCase();
  for (const b of BUCKETS) if (b.statuses.includes(s)) return b.key;
  return 'backlog';
};
const compact = (n) => n == null ? '—' : n >= 1e6 ? (n / 1e6).toFixed(1) + 'M' : n >= 1e3 ? (n / 1e3).toFixed(1) + 'k' : String(n);
const cost = (c) => c == null || c === 0 ? '—' : '$' + c.toFixed(2);
const count = (n) => (n ?? 0).toLocaleString(LOCALE);

// the boards option as a list: an array, or the lines of a string (a hand-edited or imported config)
const boardList = (o) => (Array.isArray(o.boards) ? o.boards : (o.boards ? String(o.boards).split(/\n/) : []))
  .map((x) => String(x).trim().toLowerCase()).filter(Boolean);

function wantedBoards(o, boards) {
  const wanted = boardList(o);
  if (!wanted.length) return boards;
  const out = [];
  for (const b of boards) {
    const id = String(b.slug || '').toLowerCase();
    const nm = String(b.name || '').toLowerCase();
    if (wanted.some((w) => w === id || w === nm || id.includes(w))) out.push(b);
  }
  return out;
}

W['hermes-office'] = {
  needs: ['work', 'tick'],
  create(box, { o }) {
    box.style.setProperty('--c', '#a78bfa');
    let lastKey = '';

    const head = h('div', 'w-head', h('span', 's-label', t('w.hermes.title')), h('span', 'w-sum'));
    const sum = head.querySelector('.w-sum');
    const body = h('div', 'hm-body');

    const viewOf = (w, hg, hasAgents) => {
      if (o.view && o.view !== 'auto') return o.view;
      if (!hasAgents) return 'list';
      if (w < 400 || hg < 220) return 'list';
      return (w >= 640 && hg >= 340) ? 'office' : 'cards';
    };
    const wantsTitles = (frame) => {
      // Both the setting and the phone-side switch have to allow titles: the setting alone would promise text the
      // agent never sends, and the board would then draw empty rows.
      if (o.tasks === 'titles') return !!frame?.titles;
      if (o.tasks === 'counts') return false;
      // auto
      return !!frame?.titles;
    };

    const agentCard = (a, view) => {
      const dot = h('span', 'hm-dot ' + a.status);
      const name = h('span', 'hm-name', a.name);
      const status = h('span', 'hm-status', t(STATUS_KEY[a.status] || 'w.hermes.offline'));
      const meta = h('span', 'hm-meta', compact(a.tokens) + ' ' + t('w.hermes.tokens'), ' · ', cost(a.cost));
      const extra = h('span', 'hm-extra', (a.sessions ? t('w.hermes.sessionsCount', { n: a.sessions }) : ''), a.model ? ' · ' + a.model : '');
      const tile = h('div', 'hm-agent ' + a.status + ' hm-' + view, dot, name, status, meta, extra);
      const age = h('span', 'hm-age', a.lastActive ? ago(a.lastActive) : '');
      tile.append(age);
      return tile;
    };

    const agentRow = (a) => {
      const dot = h('span', 'hm-dot ' + a.status);
      const age = h('span', 'hm-age', a.lastActive ? ago(a.lastActive) : '');
      return h('div', 'hm-row ' + a.status,
        dot,
        h('span', 'hm-row-name', a.name),
        h('span', 'hm-row-status', t(STATUS_KEY[a.status] || 'w.hermes.offline')),
        h('span', 'hm-row-meta', compact(a.tokens) + ' tok · ' + cost(a.cost) + (a.sessions ? ' · ' + a.sessions : '')),
        age);
    };

    const statusChip = (label, n, cls) => h('span', 'hm-chip ' + cls, h('b', null, count(n)), ' ' + label);

    const boardCard = (b, view, titles) => {
      const byBucket = { backlog: 0, blocked: 0, running: 0, done: 0 };
      for (const [status, n] of Object.entries(b.counts || {})) byBucket[bucketOf(status)] += n || 0;
      const total = BUCKETS.reduce((n, g) => n + byBucket[g.key], 0);
      const done = byBucket.done;
      const head = h('div', 'hm-board-head',
        h('span', 'hm-board-name', (b.icon ? b.icon + ' ' : '') + (b.name || b.slug)),
        h('span', 'hm-board-progress', (total ? t('w.hermes.tasksDone', { done, total }) : '')));
      const bar = h('div', 'hm-bar');
      for (const g of BUCKETS) {
        if (!byBucket[g.key]) continue;
        const seg = h('i', g.cls);
        seg.style.width = (byBucket[g.key] / Math.max(1, total) * 100).toFixed(1) + '%';
        bar.append(seg);
      }
      const chips = h('div', 'hm-chips');
      for (const g of BUCKETS) chips.append(statusChip(t(g.label), byBucket[g.key], g.cls));
      const parts = [head, bar, chips];
      if (titles) {
        const cols = h('div', 'hm-columns');
        for (const g of BUCKETS) {
          const tasks = (b.tasks || []).filter((tk) => bucketOf(tk.status) === g.key);
          if (!byBucket[g.key] && !tasks.length) continue;
          const col = h('div', 'hm-column hm-' + g.cls);
          col.append(h('div', 'hm-column-head',
            h('span', 'hm-column-name', t(g.label)),
            h('span', 'hm-column-count', count(byBucket[g.key] || tasks.length))));
          for (const tk of tasks) {
            col.append(h('div', 'hm-task ' + (tk.status || 'todo'),
              h('span', 'hm-task-mark', GLYPH[String(tk.status || '').toLowerCase()] || '○'),
              h('span', 'hm-task-title', tk.title || ('#' + tk.id)),
              tk.assignee ? h('span', 'hm-task-who', tk.assignee) : null));
          }
          const hidden = (byBucket[g.key] || 0) - tasks.length;
          if (hidden > 0) col.append(h('div', 'hm-more', t('w.hermes.more', { n: hidden })));
          cols.append(col);
        }
        parts.push(cols.children.length ? cols : h('div', 'hm-empty', t('w.hermes.noTasks')));
      } else if (o.tasks === 'titles') {
        parts.push(h('div', 'hm-empty', t('w.hermes.titlesOff')));
      }
      return h('div', 'hm-board hm-' + view, ...parts);
    };

    const render = () => {
      const w = box.clientWidth || 0;
      const hg = box.clientHeight || 0;
      const f = D.work?.hermes || null;
      const hasFrame = D.work != null;
      // The minute is part of the key so the relative ages ("3 min ago") refresh on the tick even when nothing else
      // changed, and `hasFrame` so "Loading" gives way once the first frame lands.
      const minute = Math.floor(Date.now() / 60000);
      const key = JSON.stringify([hasFrame, f, w, hg, o.show, o.view, o.tasks, o.rows, boardList(o).join(','), minute]);
      if (key === lastKey) return;
      lastKey = key;

      sum.textContent = '';

      if (!hasFrame) { box.replaceChildren(h('div', 'empty', t('w.loading'))); return; }
      // the office switch is off: say so rather than show an empty card
      if (!f) { box.replaceChildren(h('div', 'empty', t('w.hermes.officeOff'))); return; }

      box.replaceChildren(head, body);
      body.replaceChildren();

      const agentsAll = f.agents || [];
      const boardsAll = wantedBoards(o, f.boards || []);
      const hasAgents = agentsAll.length > 0;
      const hasBoards = boardsAll.length > 0;
      const view = viewOf(w, hg, hasAgents);
      body.className = 'hm-body hm-' + view;

      if (!hasAgents && !hasBoards) { body.append(h('div', 'empty', t('w.hermes.none'))); return; }

      // summary
      const busy = agentsAll.filter((a) => a.status === 'busy').length;
      sum.textContent = [
        f.online ? t('w.hermes.online') : t('w.hermes.offline'),
        t('w.hermes.agentsCount', { n: agentsAll.length }),
        busy ? t('w.hermes.busyCount', { n: busy }) : '',
      ].filter(Boolean).join(' · ');

      const showAgents = o.show !== 'kanban';
      const showKanban = o.show !== 'agents';

      // agent cap by rows
      let agentList = agentsAll;
      if (o.rows > 0 && showAgents) {
        let cols = 1;
        if (view === 'cards' || view === 'office') cols = Math.max(1, Math.floor((w - 24) / (view === 'office' ? 86 : 170)));
        const cap = o.rows * cols;
        agentList = agentsAll.slice(0, cap);
      }

      // agents section
      if (showAgents && agentList.length) {
        const sec = h('div', 'hm-section hm-agents hm-' + view);
        if (view === 'office') {
          const floor = h('div', 'hm-floor');
          for (const a of agentList) floor.append(agentCard(a, 'office'));
          sec.append(floor);
        } else if (view === 'cards') {
          const grid = h('div', 'hm-grid');
          for (const a of agentList) grid.append(agentCard(a, 'cards'));
          sec.append(grid);
        } else {
          const listEl = h('div', 'hm-list');
          for (const a of agentList) listEl.append(agentRow(a));
          sec.append(listEl);
        }
        if (agentList.length < agentsAll.length) {
          sec.append(h('div', 'hm-more', t('w.hermes.more', { n: agentsAll.length - agentList.length })));
        }
        body.append(sec);
      }

      // kanban section
      if (showKanban && hasBoards) {
        const titles = wantsTitles(f);
        const sec = h('div', 'hm-section hm-kanban hm-' + view);
        for (const b of boardsAll) sec.append(boardCard(b, view, titles));
        body.append(sec);
      }
    };
    const ro = typeof ResizeObserver === 'function' ? new ResizeObserver(() => { lastKey = ''; render(); }) : null;
    ro?.observe(box);

    const update = () => { render(); };
    return { update, destroy() { ro?.disconnect(); } };
  },
};