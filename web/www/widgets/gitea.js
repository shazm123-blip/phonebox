import { api, h, rich, shortDur, t, tp } from '../main.js';
import { W } from '../registry.js';
import { every } from './helpers.js';

// ---------------------------------------------------------------- Gitea: review requests and my pull requests
// The agent reads the user's own Gitea server (Settings › General › Gitea, docs/GITEA.md), read-only, every five minutes
// while a Gitea widget is on an enabled page, so the widget reads /api/gitea: each pull request's repository, number,
// title, author and CI state. Never the server address, the token or a link: the phone cannot open a Gitea pull request.

// Gitea's own states, as the GitHub widget shows them
const CI_ICON = { SUCCESS: '✓', FAILURE: '✗', ERROR: '✗', PENDING: '●', EXPECTED: '●', WARNING: '!', SKIPPED: '–' };

/** A pull request row: its repository and number, its title and when it changed. */
function prRow(p, mine) {
  const row = h('div', 'gh-pr' + (p.draft ? ' draft' : ''));
  const state = mine ? (p.ci || 'none') : 'none';
  row.appendChild(h('span', 'ci ' + state, mine ? (CI_ICON[p.ci] || '–') : '◇'));
  const repo = String(p.repo || '');
  row.append(h('span', 'rp', (repo.split('/')[1] || repo) + '#' + p.number), h('span', 'tt', p.title));
  if (p.updated > 0) {
    const time = h('time', 'gh-ago', shortDur(Math.max(0, Date.now() - p.updated)));
    time.dateTime = new Date(p.updated).toISOString();
    row.appendChild(time);
  }
  return row;
}

/** An unread notification row: what it is about and when it changed. */
function noteRow(n) {
  const repo = String(n.repo || '');
  const row = h('div', 'gh-pr', h('span', 'ci none', '•'),
    h('span', 'rp', repo.split('/')[1] || repo), h('span', 'tt', n.title));
  if (n.updated > 0) {
    const time = h('time', 'gh-ago', shortDur(Math.max(0, Date.now() - n.updated)));
    time.dateTime = new Date(n.updated).toISOString();
    row.appendChild(time);
  }
  return row;
}

W.gitea = {
  needs: ['tick'],
  create(box, { o }) {
    box.style.setProperty('--c', '#609926'); // Gitea's own green
    const user = h('span', 'w-sum'), bell = h('span', 'gh-bell');
    const nc = h('b'), notes = h('div', 'gh-list'), noteSec = h('div', 'gh-sec', h('span', null, tp('Notifications')), nc);
    const rc = h('b'), mc = h('b'), rev = h('div', 'gh-list'), mine = h('div', 'gh-list'), err = h('div', 'gh-err');
    noteSec.style.display = notes.style.display = 'none'; // until an update has notification rows to show
    box.append(h('div', 'w-head', h('span', 's-label', t('w.gitea.title')), user, bell),
      noteSec, notes,
      h('div', 'gh-sec', h('span', null, tp('Review requests')), rc), rev,
      h('div', 'gh-sec', h('span', null, tp('My pull requests')), mc), mine, err);

    let data = null, failed = false;
    const load = () => api('/gitea', 'GET', 8000).then((r) => { data = r; failed = false; return true; },
      () => { failed = true; return false; });

    const render = () => {
      if (failed) { err.textContent = t('w.unavailable'); return; }
      if (!data) return;
      if (!data.enabled) {
        err.textContent = t('w.gitea.turnOn');
        // a turned-off Gitea leaves nothing behind: no rows and no notification titles
        user.textContent = '';
        bell.replaceChildren();
        nc.textContent = '';
        rc.textContent = '';
        mc.textContent = '';
        noteSec.style.display = notes.style.display = 'none';
        notes.replaceChildren();
        rev.replaceChildren();
        mine.replaceChildren();
        return;
      }
      const s = data.snapshot || {};
      if (s.error) { err.textContent = s.error; } else { err.textContent = ''; }
      const items = o?.notifications === true ? (s.notificationItems || []) : [];
      const count = s.notifications || 0;
      user.textContent = s.user ? '@' + s.user : '';
      bell.replaceChildren(rich('🔔 ' + (count >= 50 ? '50+' : count)));
      nc.textContent = count >= 50 ? '50+' : count;
      const reviews = s.reviewRequests || [];
      const myPrs = s.myPrs || [];
      rc.textContent = reviews.length;
      mc.textContent = myPrs.length;
      // the notifications get up to half the rows, and only the rows the two pull request lists leave over
      const withNotes = Math.floor((box.clientHeight - 118) / 25);
      const nNotes = items.length ? Math.max(0, Math.min(items.length, Math.floor(withNotes / 2), withNotes - 2)) : 0;
      noteSec.style.display = notes.style.display = nNotes ? '' : 'none';
      const rows = nNotes ? withNotes - nNotes : Math.max(1, Math.floor((box.clientHeight - 90) / 25));
      notes.replaceChildren(...items.slice(0, nNotes).map(noteRow));
      const nRev = Math.min(reviews.length || 1, Math.max(1, Math.floor(rows / 2)));
      rev.replaceChildren(...(reviews.length ? reviews.slice(0, nRev).map((p) => prRow(p, false)) : [h('div', 'gh-pr', t('w.noReviews'))]));
      mine.replaceChildren(...(myPrs.length ? myPrs.slice(0, Math.max(1, rows - nRev)).map((p) => prRow(p, true)) : [h('div', 'gh-pr', t('w.noPrs'))]));
    };

    const tick = every(60_000, async () => { const ok = await load(); render(); return ok; }, 15_000);
    return { update: () => { tick(); render(); } };
  },
};
