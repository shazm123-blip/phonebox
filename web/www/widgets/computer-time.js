import { LOCALE, api, h, haptic, t } from '../main.js';
import { W } from '../registry.js';
import { every } from './helpers.js';

// ---------------------------------------------------------------- Computer time: how long each app was in front
// The agent records it (ComputerTime.cs) only while Settings › General › Computer time is on, and answers this widget
// with the totals and the top apps it shows, nothing else. Nothing here can turn the recording on. Tapping the period
// switches between today and the last 7 days.

const pad = (n) => String(n).padStart(2, '0');
/** "3 h 20 min", and "< 1 min" for a few seconds; hours go past 24, since a week's total is read in hours. */
export function duration(sec) {
  const m = Math.floor(sec / 60);
  return m < 60 ? t('time.min', { m: m || sec <= 0 ? m : '< 1' }) : t('time.hMin', { h: Math.floor(m / 60), m: m % 60 });
}
const clock = (sec) => { const m = Math.floor(sec / 60); return `${Math.floor(m / 60)}:${pad(m % 60)}`; };
const share = (sec, max) => Math.round((max > 0 ? sec / max : 0) * 1000) / 10 + '%';

function appRow(a, max) {
  const bar = h('i');
  bar.style.width = share(a.sec, max);
  return h('div', 'cpt-row', h('span', 'cpt-name', a.name), h('span', 'cpt-time', duration(a.sec)), h('div', 'cpt-bar', bar));
}

function chart(days) {
  const max = Math.max(...days.map((d) => d.sec));
  const short = new Intl.DateTimeFormat(LOCALE, { weekday: 'short' });
  const names = days.map((d) => { const [y, m, day] = d.date.split('-').map(Number); return short.format(new Date(y, m - 1, day)); });
  const el = h('div', 'cpt-chart', ...days.map((d, i) => {
    const col = h('i');
    col.style.height = share(d.sec, max);
    return h('div', 'cpt-day' + (i === days.length - 1 ? ' today' : ''), h('span', 'cpt-n', d.sec >= 60 ? clock(d.sec) : ''), h('div', 'cpt-col', col), h('span', null, names[i]));
  }));
  el.setAttribute('role', 'img');
  el.setAttribute('aria-label', days.map((d, i) => `${names[i]} ${duration(d.sec)}`).join(', '));
  return el;
}

W['computer-time'] = {
  needs: ['tick'],
  create(box, { page, w, o }) {
    const path = '/computer-time?widget=' + encodeURIComponent(`${page.id}/${w.id}`);
    let data = null, problem = '', period = o.period === 'week' ? 'week' : 'today', lastKey = '';
    const toggle = h('button', 'cpt-period');
    toggle.type = 'button';
    const body = h('div', 'cpt-body');
    box.append(h('div', 'w-title', h('span', 'cpt-title', t('w.computerTime.title')), toggle), body);
    const load = () => api(path, 'GET', 8000).then((r) => { data = r; problem = ''; },
      // 404: a widget not saved yet (the settings' preview), or an agent from before this widget
      (e) => { problem = e?.status === 404 ? 'w.computerTime.notHere' : 'w.unavailable'; return false; });
    const render = () => {
      const key = JSON.stringify([data, problem, period, LOCALE]);
      if (key === lastKey) return;
      lastKey = key;
      const why = problem || (!data ? 'w.loading' : !data.supported ? 'w.computerTime.windowsOnly' : !data.enabled ? 'w.computerTime.turnOn'
        : !data.week.sec ? 'w.computerTime.nothing' : '');
      toggle.hidden = !!why;
      body.hidden = !!why;
      box.querySelector('.empty')?.remove();
      if (why) { body.replaceChildren(); box.append(h('div', 'empty', t(why))); return; }
      toggle.textContent = t(period === 'week' ? 'w.computerTime.week' : 'w.computerTime.today') + ' ⇄';
      const p = data[period], list = h('div', 'cpt-list', ...p.apps.map((a) => appRow(a, p.apps[0].sec)));
      const scrolled = body.querySelector('.cpt-list')?.scrollTop || 0;
      body.classList.toggle('no-chart', !data.days);
      body.replaceChildren(h('div', 'cpt-total', duration(p.sec)), list, ...(data.days ? [chart(data.days)] : []));
      list.scrollTop = scrolled;
    };
    toggle.addEventListener('click', () => { haptic(); period = period === 'week' ? 'today' : 'week'; render(); body.querySelector('.cpt-list').scrollTop = 0; });
    const tick = every(30_000, async () => { const ok = await load(); render(); return ok; }, 10_000);
    return { update: () => { tick(); render(); } };
  },
};
