import { API, PANEL_HEADERS, cfg, curPage, h, haptic, loadConfig, pages, t } from '../main.js';
import { W } from '../registry.js';

// ---------------------------------------------------------------- camera
// The latest picture of an IP camera the computer pulls with ffmpeg (CameraFeeds.cs). Pictures come as blobs with the
// panel's headers, one request at a time, and each one's memory is released when the next is shown. The agent only
// pulls a camera while a widget keeps asking, so the widget asks only while it is really on screen: its page, its
// Smart Stack card, and no night screen. Two image layers: the next picture is decoded in the hidden one and only then
// swapped in, so the picture never goes blank between frames.
// The camera can also be the computer's own screen (#1131): then a pulsing "Screen" sign is up while its picture is,
// because everything on that screen reaches this phone.
// With "Tap to enlarge" (#1628) a tap shows the camera over the whole page and a second tap (or Back, or Escape) puts it
// back. While one camera is enlarged the other Camera widgets stop asking for pictures, so the agent stops pulling them
// (the 4-camera limit and the computer's CPU stay as they were), and they start again when it is put back.
const DEFAULT_FPS = 5; // CameraFeeds.DefaultFps
const STATES = {
  pick: 'w.camera.pick', starting: 'w.camera.starting', 'no-ffmpeg': 'w.camera.noFfmpeg', unreachable: 'w.camera.unreachable',
  login: 'w.camera.login', 'no-picture': 'w.camera.noPicture', busy: 'w.camera.busy', unknown: 'w.camera.save',
  'screen-off': 'w.camera.screenOff', 'screen-wifi': 'w.camera.screenWifi', 'screen-changed': 'w.camera.starting',
  'tab-waiting': 'w.camera.tabWaiting',
};
// states that only a change in the settings ends: asked again less often
const SETTLED = ['pick', 'unknown', 'screen-off', 'screen-wifi'];
let enlarged = null; // the Camera widget shown over the whole page, if any
const resumes = new Set(); // each Camera widget's way to start asking again once no camera is enlarged

W.camera = {
  needs: ['tick'],
  create(box, { o, page, w }) {
    box.classList.add('cam');
    const layers = [h('img', 'cam-img'), h('img', 'cam-img')];
    for (const img of layers) { img.alt = ''; img.style.objectFit = o.fit === 'contain' ? 'contain' : 'cover'; }
    const note = h('div', 'empty cam-note', t('w.camera.starting'));
    box.append(...layers);
    if (o.caption) box.append(h('div', 'cam-cap', String(o.caption)));
    const live = h('div', 'cam-live', [h('span', 'cam-dot'), h('span', null, t('w.camera.screenLive'))]);
    live.hidden = true;
    box.append(live, note);

    const wq = 'widget=' + encodeURIComponent(`${page.id}/${w.id}`);
    let alive = true, running = false, inflight = null, front = 0;
    const urls = [null, null]; // the picture in each layer
    const screens = [false, false]; // whether that picture is the computer's screen
    // this widget's camera in the public config: how often to ask (its own rate) and whether it is the screen
    const source = () => (Array.isArray(cfg.cameras) ? cfg.cameras : []).find((c) => c.id === o.camera);
    const every = () => 1000 / Math.max(1, Math.min(10, +source()?.fps || DEFAULT_FPS));
    // the screen's sign follows the picture on show: up while a picture of the screen is, gone with it. Each picture
    // carries what its source was when it was asked for, so a change of camera mid-download can't mislabel it
    const mark = () => {
      const on = !!(screens[front] && urls[front]);
      live.hidden = !on;
      live.classList.toggle('on', on);
    };

    const self = {};
    // on its page and not under the night screen, whether or not the app is in the foreground
    const onPage = () => alive && box.isConnected && !document.body.classList.contains('night')
      && pages[curPage] === page && !box.closest('.stack-item:not(.active)');
    // document.hidden: the app went to the background (another app, screen off). Another camera enlarged: paused
    const visible = () => onPage() && !document.hidden && (!enlarged || enlarged === self);
    const say = (text) => { note.textContent = text || ''; note.hidden = !text; };
    const clear = () => {
      for (let i = 0; i < 2; i++) {
        layers[i].classList.remove('on');
        layers[i].removeAttribute('src');
        if (urls[i]) { URL.revokeObjectURL(urls[i]); urls[i] = null; }
        screens[i] = false;
      }
      mark();
    };
    // decoded before it is shown: swapping a src in place blanks the picture until the new one is ready
    const decoded = (img) => (img.decode ? img.decode() : new Promise((done, fail) => { img.onload = done; img.onerror = fail; }));

    const one = async () => {
      const ctl = new AbortController();
      inflight = ctl;
      // aborting doesn't always settle a body that stalled half-way, so the read itself has a deadline that rejects
      let late;
      const deadline = new Promise((_, fail) => { late = setTimeout(() => { ctl.abort(); fail(new Error('timeout')); }, 8000); });
      deadline.catch(() => {});
      try {
        // nothing on screen (just shown again, or the last download failed): ask for the latest picture even if this widget
        // was sent it before, instead of an "unchanged" 204
        const fresh = urls[front] ? '' : '&fresh=true';
        // the agent sends the screen only to a widget that marks it, so a picture and its sign always match
        const screen = !!source()?.screen;
        const r = await Promise.race([fetch(`${API}/camera?${wq}${fresh}${screen ? '&screen=1' : ''}`, { cache: 'no-store', headers: PANEL_HEADERS, signal: ctl.signal }), deadline]);
        if (r.status === 204) return every(); // the agent has nothing newer than what is shown
        if (r.ok) {
          const url = URL.createObjectURL(await Promise.race([r.blob(), deadline]));
          const back = 1 - front, next = layers[back];
          next.src = url;
          try { await Promise.race([decoded(next), deadline]); } catch (_) {
            URL.revokeObjectURL(url);
            clear();
            say(t('w.camera.noPicture'));
            return every();
          }
          // out of sight while it loaded: drop it rather than change a hidden picture
          if (!visible()) { next.removeAttribute('src'); URL.revokeObjectURL(url); return 0; }
          if (urls[back]) URL.revokeObjectURL(urls[back]);
          urls[back] = url;
          screens[back] = screen;
          next.classList.add('on');
          layers[front].classList.remove('on');
          front = back;
          mark();
          say('');
          return every();
        }
        const body = await Promise.race([r.json().catch(() => ({})), deadline]);
        // no fresh picture: never leave an old one up as if it were live
        clear();
        say(t(STATES[body.state] || 'w.camera.noPicture'));
        // this camera became the screen since the panel read the settings: read them again, then ask
        if (body.state === 'screen-changed') { await loadConfig().catch(() => {}); return 1500; }
        return SETTLED.includes(body.state) ? 5000 : 1500;
      } catch (_) {
        clear();
        say(t('w.offline'));
        return 3000;
      } finally { clearTimeout(late); inflight = null; }
    };

    const loop = async () => {
      if (running) return;
      running = true;
      try {
        while (visible()) {
          const started = Date.now();
          const wait = await one();
          if (!visible()) break;
          // the time the request took counts toward the interval, so the rate holds on a slower link
          await new Promise((done) => setTimeout(done, Math.max(0, wait - (Date.now() - started))));
        }
      } finally {
        running = false;
        // out of sight: the agent stops the camera soon, so don't keep its last picture for when the widget comes back
        if (!visible()) { clear(); say(t('w.camera.starting')); }
      }
    };

    // Tap to enlarge: the picture, its caption and its signs move into a layer over the whole page and back, so the
    // widget keeps its place in the layout and the same two image layers go on showing the pictures
    let view = null, watch = null;
    const shrink = () => {
      if (!view) return;
      clearInterval(watch);
      while (view.firstChild) box.append(view.firstChild);
      view.remove();
      view = null;
      if (enlarged === self) enlarged = null;
      for (const resume of resumes) resume();
    };
    const enlarge = () => {
      if (view || enlarged || !onPage()) return;
      enlarged = self;
      view = h('div', 'cam cam-big');
      view.setAttribute('role', 'dialog');
      view.setAttribute('aria-modal', 'true');
      while (box.firstChild) view.append(box.firstChild);
      view.addEventListener('click', () => { haptic(); shrink(); });
      document.body.append(view);
      // another page, the night screen or a Smart Stack turning away puts it back; the page's updates don't reach a
      // widget whose page is gone, so this looks for itself
      watch = setInterval(() => { if (!onPage()) shrink(); }, 400);
    };
    if (o.enlarge === true) {
      box.classList.add('cam-tap');
      box.addEventListener('click', () => { haptic(); enlarge(); });
    }
    const resume = () => { if (visible()) loop(); };
    resumes.add(resume);

    return {
      update() { if (visible()) loop(); },
      destroy() {
        alive = false;
        resumes.delete(resume);
        if (inflight) inflight.abort();
        shrink();
        clear();
      },
    };
  },
};
