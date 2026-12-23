// The Pet widget as a character drawn from PNG frames (the "sprites" option, a folder name), instead of the slime.
// The frames live on the computer in <config dir>/pets/<name>/, one file per frame named <animation>_<n>.png; the agent
// reads the folder (PetSprites.cs) and answers /api/pets/<name> with { w, h, anchor, v, anims: { name: { n, fps } },
// transitions: { "a>b": anim, "a>*": anim, "*>b": anim } }. A transition plays once, then the animation it leads to.
// The animation names it looks for are in BY_ACT, BY_REASON and BY_MOOD below: a character without one falls through to
// the next, and "idle" (or its first animation) covers the rest. Free time picks among "idle" and any "idle-…".
// The mood comes from pet-mood.js (and pet-activity.js for what the AI does). It draws only when the frame changes and
// only while the widget is on screen: redrawing a still picture at 60 fps costs a weak tablet most of its processor.
import { API, I18n, PANEL_HEADERS, curPage, eInk, haptic, idle, pages, playSound } from '../main.js';
import { babbles, petMood, readSignals } from './pet-mood.js';
import { babblePlan, playPlan, touchPlan } from './pet-voice.js';

// the animations to try for each activity, reason and mood, in order
const BY_ACT = {
  thinking: ['thinking', 'working'], reading: ['reading', 'thinking'], searching: ['searching', 'reading', 'thinking'],
  working: ['working', 'thinking'], testing: ['testing', 'working'],
  tests_ok: ['celebrate', 'happy'], tests_fail: ['sad', 'surprised'], error: ['surprised', 'sad'],
};
const BY_REASON = {
  touch: ['love', 'happy'], 'ai-waiting': ['alert', 'surprised'], 'ai-done': ['happy', 'celebrate'],
  'ci-passed': ['celebrate', 'happy'], 'ci-failed': ['sad'], 'quota-high': ['sad'], 'pc-hot': ['hot', 'surprised'],
  music: ['listening', 'music'], listening: ['listening', 'music'], sleep: ['sleeping'],
};
const BY_MOOD = {
  idle: ['idle'], happy: ['happy'], love: ['love', 'happy'], surprised: ['surprised', 'alert'], sad: ['sad'],
  angry: ['angry', 'sad'], sleepy: ['sleeping'], focused: ['thinking', 'working'], hot: ['hot', 'surprised'], headphones: ['listening'],
};
const TOOL = { claude: 'Claude', codex: 'Codex', antigravity: 'Antigravity', cursor: 'Cursor', gemini: 'Gemini', opencode: 'OpenCode' };
// the caption for each activity and reason, in English: tp() translates them (locale-zz-pet.js)
const CAPTION = {
  thinking: 'Thinking…', reading: 'Reading…', searching: 'Searching…', working: 'Working…', testing: 'Testing…',
  tests_ok: 'Tests passed!', tests_fail: 'Tests failed', error: 'Something failed', 'ai-waiting': 'Needs you!',
  'ai-done': 'Done!', 'ci-failed': 'CI failed', 'ci-passed': 'CI passed!', 'quota-high': 'Quota almost used up',
  'pc-hot': 'The computer is hot!', listening: 'Listening to the computer…', sleep: 'zzz…', touch: '♥',
};
const BUDGET = 16e6;   // frame pixels kept decoded at once (~64 MB); the rest is fetched again when needed
const ANIM_BUDGET = BUDGET / 2;   // one animation's share: a longer or larger one keeps every k-th frame at a k-th of the pace
const RETRY_MS = 30_000;   // an animation whose frames failed to load is asked again after this long
const reducedMotion = typeof matchMedia === 'function' ? matchMedia('(prefers-reduced-motion: reduce)') : { matches: false };
const tp = (s) => I18n?.tp?.(s) ?? s;

async function getJson(path) {
  const r = await fetch(API + path, { headers: PANEL_HEADERS, cache: 'no-store' });
  if (!r.ok) throw new Error(String(r.status));
  return r.json();
}

export function spritePet(box, { o, page, opts, rawSignals }) {
  const name = o.sprites.trim();
  const caption = o.caption !== false;
  box.classList.add('pet-sprite');
  const cv = document.createElement('canvas');
  cv.className = 'pet-canvas';
  cv.setAttribute('role', 'button');
  cv.tabIndex = 0;
  cv.setAttribute('aria-label', I18n?.tc?.('Pet') ?? 'Pet');
  const tx = document.createElement('div');
  tx.className = 'pet-caption';
  box.append(cv, tx);
  const ctx = cv.getContext('2d');

  let pet = null, failed = false;
  // ---- frames: an animation's frames are fetched together and decoded once; Map order is least recently used first
  const loaded = new Map();   // anim -> { frames: [ImageBitmap] | null, pixels }
  const has = (a) => !!pet?.anims[a];
  const first = (list) => list?.find(has);
  const frames = (a) => {
    let e = loaded.get(a);
    let again = false;
    if (e && e.failedUntil && Date.now() >= e.failedUntil) { loaded.delete(a); e = null; again = true; }   // time to try again
    if (e) { loaded.delete(a); loaded.set(a, e); return e.frames; }
    const m = pet.anims[a];
    e = { frames: null, pixels: m.px * m.count, ctl: window.AbortController ? new AbortController() : null };
    loaded.set(a, e);
    const url = (i) => `${API}/pets/${encodeURIComponent(name)}/${encodeURIComponent(`${a}_${i * m.step}.png`)}?v=${encodeURIComponent(pet.v)}`;
    Promise.allSettled(Array.from({ length: m.count }, (_, i) => fetch(url(i), { headers: PANEL_HEADERS, signal: e.ctl?.signal, cache: again ? 'reload' : 'default' })
      .then((r) => { if (!r.ok) throw new Error(String(r.status)); return r.blob(); })
      .then((b) => (window.createImageBitmap ? createImageBitmap(b) : new Promise((ok, no) => {
        const img = new Image(), src = URL.createObjectURL(b);
        img.onload = () => { URL.revokeObjectURL(src); ok(img); };
        img.onerror = (err) => { URL.revokeObjectURL(src); no(err); };
        img.src = src;
      })))))
      .then((all) => {
        const list = all.filter((x) => x.status === 'fulfilled').map((x) => x.value);
        const ok = list.length === all.length && loaded.get(a) === e;
        if (!ok) for (const f of list) f.close?.();
        if (ok) { e.frames = list; schedule(0); }
        // a missing or broken frame: not again on every draw, but after a while (the folder may be fixed by then)
        else if (loaded.get(a) === e) { e.pixels = 0; e.failedUntil = Date.now() + RETRY_MS; }
      });
    // what is asked for and what shows are kept and counted first; the others, newest first, only while they fit
    const keep = (k) => k === a || k === shown?.anim;
    let total = 0;
    for (const [k, x] of loaded) if (keep(k)) total += x.pixels;
    for (const [k, x] of [...loaded].reverse()) {
      if (keep(k)) continue;
      total += x.pixels;
      // pushed out: its frames are closed, and a batch still on its way stops (what it decoded is closed when it settles)
      if (total > BUDGET) { x.ctl?.abort(); for (const f of x.frames || []) f.close?.(); loaded.delete(k); total -= x.pixels; }
    }
    return null;
  };

  // ---- mood (as the slime: pet-mood.js), with free time and a tap of its own
  let memory = null, signals = {}, r = { mood: 'idle', reason: 'free' }, activeAt = Date.now(), touchAt = 0;
  let idleAnim = 'idle', idleUntil = 0;
  // its voice, as the slime's (the "sound" option, off by default): a babble when something new starts while it is on
  // screen, a blip for a tap; playSound() keeps quiet on the night screen
  const born = Date.now();
  let heard = 'free', babbledAt = 0, bloopedAt = 0;
  const voice = (plan) => {
    if (opts.sound && box.isConnected) playSound((c, lead) => (box.isConnected && shows() ? playPlan(c, plan, opts.soundVolume, lead) : 0));
  };
  const decide = () => {
    const now = Date.now();
    r = petMood({ ...signals, touchAt, touchMood: 'love', activeAt, freeMood: 'idle' }, opts, now);
    if (r.reason !== 'free' && r.reason !== 'sleep' && r.reason !== 'touch') activeAt = now;
    if (r.reason !== 'touch' && r.reason !== heard) {
      if (now - born > 3000 && shows() && babbles(heard, r.reason, opts, babbledAt, now)) { babbledAt = now; voice(babblePlan(r.mood, now)); }
      heard = r.reason;
    }
    box.dataset.mood = r.mood;   // as the slime: what tests and themes can read
    box.dataset.reason = r.reason;
    schedule(0);
  };
  const read = () => {
    const x = readSignals(rawSignals(opts), memory);
    memory = x.memory;
    signals = x.signals;
    decide();
  };
  const quotaText = () => {
    const q = signals.quotaTop;
    if (!q) return tp(CAPTION['quota-high']);
    return `${q.name}${q.label ? ' · ' + tp(q.label) : ''}: ${Math.round(q.percent)}%`;
  };
  const want = () => {
    const act = r.act?.act;
    const reason = r.reason;
    let anim = (act && first(BY_ACT[act])) || first(BY_REASON[reason]);
    if (!anim && r.reason === 'free') {
      const now = Date.now();
      if (now > idleUntil) {
        const pool = Object.keys(pet.anims).filter((a) => a === 'idle' || a.startsWith('idle-'));
        idleAnim = pool[Math.floor(Math.random() * pool.length)] || 'idle';
        idleUntil = now + 8000 + Math.random() * 12000;
      }
      anim = has(idleAnim) ? idleAnim : null;
    }
    anim = anim || first(BY_MOOD[r.mood]) || first(['idle']) || Object.keys(pet.anims)[0];
    let text = reason === 'quota-high' ? quotaText() : tp((act && CAPTION[act]) || CAPTION[reason] || '');
    // which AI it is, when it is not Claude Code
    if (act && r.act.tool && r.act.tool !== 'claude') text = `${TOOL[r.act.tool] || r.act.tool}: ${text}`;
    return [anim, caption ? text : ''];
  };

  // ---- drawing: only when the frame changes, only while on screen
  const shows = () => !idle() && !document.body.classList.contains('night') && box.isConnected
    && pages[curPage] === page && !box.closest('.stack-item:not(.active)');
  const still = () => eInk || reducedMotion.matches;   // one frame per animation, no transitions
  let timer = 0, shown = null, target = '', trans = null, pend = null, lastKey = '';
  function schedule(ms) { clearTimeout(timer); if (box.isConnected) timer = setTimeout(() => requestAnimationFrame(draw), ms); }
  function draw(now) {
    if (!box.isConnected || !pet) return;
    if (!shows()) { lastKey = ''; schedule(1000); return; }
    schedule(250);   // at least four times a second, to see a change of mood
    const dpr = window.devicePixelRatio || 1;
    const W = Math.round(cv.clientWidth * dpr), H = Math.round(cv.clientHeight * dpr);   // whole pixels: a fraction blanked the canvas
    if (!W || !H) return;
    if (cv.width !== W || cv.height !== H) { cv.width = W; cv.height = H; lastKey = ''; }
    let [anim, text] = want();
    if (anim === target || pend?.anim !== anim) pend = null;   // a wait for another animation is over
    if (anim !== target) {   // a new animation: the character may have a transition into it (putting headphones on…)
      const t = pet.transitions || {}, link = !still() && target && (t[`${target}>${anim}`] || t[`${target}>*`] || t[`*>${anim}`]);
      if (link && has(link) && link !== anim) {
        if (frames(link)) { trans = { anim: link, t0: now, end: now + (pet.anims[link].count / pet.anims[link].pace) * 1000 }; target = anim; pend = null; }
        else {
          // its frames are on their way: wait for them a little (keeping the old animation), then go without
          if (pend?.anim !== anim) pend = { anim, at: now };
          if (now - pend.at > 2000) { target = anim; pend = null; } else anim = target;
        }
      } else { target = anim; pend = null; }
    }
    if (trans && now < trans.end) anim = trans.anim; else trans = null;
    const list = frames(anim);
    if (list) {
      // a new animation, or a transition played again (the same one, a new time): from its first frame
      const run = trans?.anim === anim ? trans : null;
      if (shown?.anim !== anim || shown.run !== run) { shown = { anim, run, t0: run ? run.t0 : now }; box.dataset.anim = anim; }
      shown.frames = list;
      if (tx.textContent !== text) tx.textContent = text;
    } else if (!shown) return;   // the new frames are on their way: keep the last ones until they are there
    const m = pet.anims[shown.anim], n = shown.frames.length, once = trans?.anim === shown.anim;
    const q0 = still() ? 0 : Math.floor(((now - shown.t0) / 1000) * m.pace);
    const q = once ? Math.min(q0, n - 1) : q0 % n;
    if (!still() && !(once && q0 >= n - 1)) schedule(Math.max(5, Math.min(250, shown.t0 + ((q0 + 1) * 1000) / m.pace - now)));
    const key = `${shown.anim}|${q}|${W}|${H}`;
    if (key === lastKey) return;
    lastKey = key;
    const img = shown.frames[q];
    const fw = pet.w || img.width, fh = pet.h || img.height;
    const z = Math.min(W / fw, H / fh), dw = fw * z, dh = fh * z;
    ctx.clearRect(0, 0, W, H);
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = 'high';
    ctx.drawImage(img, (W - dw) / 2, pet.anchor === 'center' ? (H - dh) / 2 : H - dh, dw, dh);
  }

  // ---- touch: a heart for a moment
  const poke = () => {
    haptic(); touchAt = Date.now(); decide();
    if (touchAt - bloopedAt > 150) { bloopedAt = touchAt; voice(touchPlan('love')); }   // one sound for a quick run of taps
  };
  cv.addEventListener('pointerdown', poke);
  cv.addEventListener('click', (e) => { if (e.detail === 0) poke(); });
  cv.addEventListener('keydown', (e) => { if ((e.key === 'Enter' || e.key === ' ') && !e.repeat) { e.preventDefault(); poke(); } });

  const load = () => getJson(`/pets/${encodeURIComponent(name)}`).then((m) => {
    if (!m?.anims || !Object.keys(m.anims).length) throw new Error('empty');
    // an animation over its share of the budget keeps every k-th frame, at a k-th of the pace (it lasts as long)
    for (const x of Object.values(m.anims)) {
      x.px = x.px > 0 ? x.px : (m.w || 256) * (m.h || 256);   // its largest frame (the agent's count), for the budget
      x.step = Math.max(1, Math.min(x.n, Math.ceil((x.px * x.n) / ANIM_BUDGET)));
      x.count = Math.ceil(x.n / x.step);
      x.pace = (x.count * x.fps) / x.n;   // the same length as all n frames at fps
    }
    pet = m;
    failed = false;
    frames(first(['idle']) || Object.keys(pet.anims)[0]);
    // the transitions are loaded ahead while they fit in half the budget; the rest when they are needed
    let ahead = 0;
    for (const a of new Set(Object.values(pet.transitions || {}))) {
      if (!has(a)) continue;
      ahead += pet.anims[a].px * pet.anims[a].count;
      if (ahead > BUDGET / 2) break;
      frames(a);
    }
    read();
  }).catch(() => { failed = true; tx.textContent = tp('Character not found: {name}').replace('{name}', name); });
  load();

  const needs = ['tick', 'state'];
  if (opts.reactAi || opts.reactCi) needs.push('work');
  if (opts.reactQuota) needs.push('quotas');
  if (opts.reactMusic) needs.push('media');
  let retryAt = 0;
  return {
    needs,
    update: () => {
      if (pet) read();
      else if (failed && Date.now() > retryAt) { retryAt = Date.now() + 30_000; failed = false; load(); }   // the folder may come later
    },
  };
}
