// Safari before 16 (iOS 15) and Android WebViews before Chromium 105 have no container query units and drop every
// declaration that uses them; cq-units.js fills them in. The Chromium these tests run in has the units, so the tests
// serve the panel's sheets the way such an engine keeps them, hide the units from CSS.supports, and check that the
// panel then gets the same sizes as with native container units.
const { test, expect } = require('@playwright/test');

const UNIT = /\dcq(w|h|i|b|min|max)\b/;

/**
 * `css` without @container rules, which cq-units.js does not fill in, so both pages differ only in the units. Without
 * `units`, as an engine without them keeps it: also no unit declarations, @property or @supports for the units.
 */
function served(css, units) {
  css = css.replace(/\/\*[\s\S]*?\*\//g, '');
  let pos = 0;
  const block = () => {
    let out = '';
    while (pos < css.length) {
      const open = css.indexOf('{', pos), close = css.indexOf('}', pos);
      if (close !== -1 && (open === -1 || close < open)) { pos = close + 1; return out; }
      if (open === -1) { pos = css.length; return out; }
      const prelude = css.slice(pos, open).trim();
      pos = open + 1;
      const end = css.indexOf('}', pos), nested = css.indexOf('{', pos);
      if (prelude[0] !== '@' || nested === -1 || end < nested) {
        // declarations: a style rule, or an at-rule such as @font-face or @property
        const body = css.slice(pos, end);
        pos = end + 1;
        if (!units && /^@property/.test(prelude)) continue;
        out += prelude + '{' + (prelude[0] === '@' || units ? body : body.split(';').filter((d) => !UNIT.test(d)).join(';')) + '}';
        continue;
      }
      const inner = block();
      if (/^@container/.test(prelude)) continue;
      // `@supports (… 1cqh)` never applies there. `@supports not (… 1cqh)` always does; this Chromium keeps it inert,
      // and cq-units.js removes it, which the fallback test checks.
      if (!units && /^@supports/.test(prelude) && UNIT.test(prelude) && !/^@supports\s+not\b/.test(prelude)) continue;
      out += prelude + '{' + inner + '}';
    }
    return out;
  };
  return block();
}

const shortcuts = [
  { id: 'm', label: 'Medium key', icon: '🎵', color: '#2563eb', iconSize: 'm' },
  { id: 'l', label: 'Large key', icon: '🎮', color: '#16a34a', iconSize: 'l' },
  { id: 'x', label: 'Max key', icon: '💡', color: '#d97706', iconSize: 'max' },
  { id: 's', label: 'Small key', icon: '⏯', color: '#9333ea' },
];

// Chromium before 88 (Android System WebView 87) has no aspect-ratio either: it drops the declarations, and
// `@supports not (aspect-ratio: 1)` applies there. The condition is rewritten to one this Chromium meets too.
function withoutAspectRatio(css) {
  return css.replace(/not\s*\(\s*aspect-ratio\s*:\s*1\s*\)/g, 'not (pb-no-aspect-ratio: 1)')
    .replace(/(?<![-\w])aspect-ratio\s*:[^;}]*;?/g, '');
}

function config(appearance, only) {
  const widgets = only || [
    { type: 'clock', x: 0, y: 0, w: 4, h: 4, options: { status: false, weather: false } },
    { type: 'shortcuts', x: 4, y: 0, w: 5, h: 4, options: { ids: shortcuts.map((s) => s.id) } },
    { type: 'pagebuttons', x: 9, y: 0, w: 3, h: 4, options: {} },
    { type: 'media', x: 0, y: 4, w: 5, h: 4, options: {} },
    { type: 'command', x: 5, y: 4, w: 3, h: 4, options: { title: 'Uptime' } },
    { type: 'weather', x: 8, y: 4, w: 4, h: 4, options: {} },
  ];
  return {
    night: { enabled: false }, rules: [], shortcuts,
    pages: [
      { id: 'units', title: 'Units', widgets: widgets.map((w, i) => ({ id: 'w' + i, ...w, ...(appearance ? { appearance } : {}) })) },
      { id: 'second', title: 'Second', widgets: [{ id: 'c2', type: 'clock', x: 0, y: 0, w: 12, h: 8, options: {} }] },
    ],
  };
}

/**
 * The panel on its own page; `old` serves it the way an engine without container units sees it, `noAspectRatio` the
 * way one without aspect-ratio does. `widgets` replaces the first page's widgets.
 */
async function panel(context, { old, noAspectRatio, appearance, size, widgets, ios }) {
  const page = await context.newPage();
  await page.setViewportSize(size);
  // Frame-by-frame checks need the engine's own requestAnimationFrame and ResizeObserver ordering.
  if (ios) {
    await page.addInitScript(() => {
      window.__phoneboxIOS = true;
      window.resizeErrors = [];
      addEventListener('error', (e) => { if (/ResizeObserver/.test(e.message)) window.resizeErrors.push(e.message); });
    });
  } else await page.clock.setFixedTime(new Date('2026-11-27T10:42:00'));
  await page.addInitScript((cfg) => {
    localStorage.setItem('cfg', cfg);
    localStorage.setItem('pb-demo-config', cfg);
    sessionStorage.setItem('pb-wv-dismissed', '1');
    Math.random = () => 0.5;
  }, JSON.stringify(config(appearance, widgets)));
  if (old) {
    await page.addInitScript((unit) => {
      const supports = CSS.supports.bind(CSS);
      CSS.supports = (...args) => !new RegExp(unit).test(args.join(':')) && supports(...args);
    }, UNIT.source + (noAspectRatio ? '|aspect-ratio' : ''));
  }
  // only the <link> loads get the changed sheets; cq-units.js still fetches them as they are (but, like the engine,
  // without aspect-ratio when that is missing too)
  await page.route('**/*.css', async (route) => {
    const link = route.request().resourceType() === 'stylesheet';
    if (!link && !noAspectRatio) return route.continue();
    const response = await route.fetch();
    let body = await response.text();
    if (noAspectRatio) body = withoutAspectRatio(body);
    if (link && ios) body = body.replace(/container-type:[^;}]+/g, ''); // iOS 15 also lacks size containment
    await route.fulfill({ response, body: link ? served(body, !old) : body });
  });
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.goto('/panel/');
  await page.addStyleTag({ content: '*, *::before, *::after { transition: none !important; animation: none !important; }' });
  await expect(page.locator('#pager .w').first()).toBeVisible();
  return page;
}

/** The sizes container units decide, for every element of the shown widgets, after two frames to settle. */
async function sizes(page) {
  await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
  return page.evaluate(() => {
    const props = ['fontSize', 'lineHeight', 'paddingTop', 'paddingRight', 'paddingBottom', 'paddingLeft', 'rowGap',
      'columnGap', 'borderTopLeftRadius', 'letterSpacing'];
    const page = document.querySelector('#pager .page:not([hidden])') || document.querySelector('#pager');
    // the media progress bar's fill moves with the playback position, not with the widget's size
    return [...page.querySelectorAll('.w, .w *')].filter((el) => !el.matches('.bar > .fill')).map((el) => {
      const s = getComputedStyle(el);
      const r = el.getBoundingClientRect();
      const name = el.tagName.toLowerCase() + (typeof el.className === 'string' && el.className ? '.' + el.className.trim().split(/\s+/).join('.') : '');
      const values = { width: r.width, height: r.height };
      for (const p of props) values[p] = parseFloat(s[p]) || 0;
      return { name, values };
    });
  });
}

/** Elements and properties whose sizes differ by more than half a pixel. */
function differences(expected, actual) {
  if (actual.length !== expected.length) return [`${actual.length} elements instead of ${expected.length}`];
  const out = [];
  expected.forEach((e, i) => {
    for (const [prop, value] of Object.entries(e.values)) {
      const got = actual[i].values[prop];
      if (Math.abs(got - value) > 0.5) out.push(`${e.name} ${prop}: ${got} instead of ${value}`);
    }
  });
  return out;
}

/** Waits for both pages to settle on the same sizes: the sheets are fetched and the containers measured asynchronously. */
async function expectSameSizes(native, old) {
  await expect(async () => expect(differences(await sizes(native), await sizes(old))).toEqual([])).toPass({ timeout: 10_000 });
}

test('an engine without container units gets the same widget sizes as one with them', async ({ context }) => {
  const native = await panel(context, { size: { width: 1024, height: 600 } });
  const old = await panel(context, { old: true, size: { width: 1024, height: 600 } });
  await expect(old.locator('style[data-cq-units]').first()).toBeAttached();
  await expectSameSizes(native, old);

  // and they follow the widgets when the screen turns or the window shrinks (an iPhone SE in landscape)
  for (const page of [native, old]) await page.setViewportSize({ width: 568, height: 320 });
  await expectSameSizes(native, old);
});

test('the widget font scale applies to the filled-in font sizes', async ({ context }) => {
  const native = await panel(context, { appearance: { fontScale: 130 }, size: { width: 780, height: 360 } });
  const old = await panel(context, { old: true, appearance: { fontScale: 130 }, size: { width: 780, height: 360 } });
  await expect(old.locator('style[data-cq-units]').first()).toBeAttached();
  // .cmd-o.big sets its size in the font shorthand
  await expect(native.locator('.cmd-o.big')).toBeVisible();
  await expectSameSizes(native, old);
});

test('a key that loses its icon size is no longer a container', async ({ context }) => {
  const native = await panel(context, { size: { width: 1024, height: 600 } });
  const old = await panel(context, { old: true, size: { width: 1024, height: 600 } });
  await expectSameSizes(native, old);
  // a cycle key showing a face without an icon size loses its k-isz-* class (setKeyFace); its icon then takes the
  // units from the widget again
  for (const page of [native, old]) await page.locator('.key.k-isz-m').evaluate((key) => key.classList.remove('k-isz-m'));
  await expectSameSizes(native, old);
});

test('iOS without container units paints refreshed cards and resized icons at their final size', async ({ context }) => {
  const page = await panel(context, { old: true, ios: true, size: { width: 1024, height: 724 }, widgets: [
    { type: 'quotas', x: 0, y: 0, w: 7, h: 5, options: { pageSize: 1, providers: ['claude', 'grok'] } },
    { type: 'shortcuts', x: 7, y: 0, w: 5, h: 5, options: { ids: ['s', 'l'] } },
  ] });
  await expect(page.locator('.q-dial[data-pb-cq]').first()).toBeVisible();
  await expect(page.locator('.q-name')).toHaveText('Claude');
  const samples = await page.evaluate(async () => {
    const { emit, setKeyFace } = await import('/panel/main.js');
    const key = document.querySelector('.key[data-id="s"]');
    const frame = () => new Promise(requestAnimationFrame);
    const measure = () => [
      parseFloat(getComputedStyle(key.querySelector('.k-icon')).fontSize),
      parseFloat(getComputedStyle(document.querySelector('.q-pct')).fontSize),
      document.querySelector('.q-dial svg').getBoundingClientRect().width,
    ];
    const samples = [];
    for (const change of [
      () => { setKeyFace(key, { id: 'm', label: 'Medium', icon: '🎵', iconSize: 'm' }); emit('quotas'); },
      () => document.querySelector('.q-grid').click(),
    ]) {
      await frame();
      change();
      // Sample the previous paint before any deferred ResizeObserver writes in this frame.
      const series = [];
      for (let i = 0; i < 5; i++) { await frame(); series.push(measure()); }
      samples.push(series);
    }
    return samples;
  });
  await expect(page.locator('.q-name')).toHaveText('Grok');
  await expect(page.locator('.key[data-id="s"]')).toHaveClass(/k-isz-m/);
  expect(await page.evaluate(() => window.resizeErrors)).toEqual([]);
  for (const series of samples) for (const sizes of series) expect(sizes).toEqual(series.at(-1));
});

test('the fallbacks for engines without container units are removed once the units are filled in', async ({ context }) => {
  const old = await panel(context, { old: true, size: { width: 780, height: 360 } });
  await expect(old.locator('style[data-cq-units]').first()).toBeAttached();
  const fallbacks = await old.evaluate(() => [...document.styleSheets].flatMap((sheet) => [...sheet.cssRules])
    .filter((rule) => rule.type === CSSRule.SUPPORTS_RULE && /^@supports\s+not\b[^{]*\dcq/.test(rule.cssText)).length);
  expect(fallbacks).toBe(0);
});

test('an engine with container units is left alone', async ({ context }) => {
  const native = await panel(context, { size: { width: 780, height: 360 } });
  await native.waitForTimeout(300);
  await expect(native.locator('style[data-cq-units]')).toHaveCount(0);
  expect(await native.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue('--pb-cqw'))).toBe('');
});

test('an engine without aspect-ratio either (Android System WebView 87) keeps the square boxes square (#1552)', async ({ context }) => {
  const widgets = [
    { type: 'media', x: 0, y: 0, w: 6, h: 4, options: {} },
    { type: 'gauge', x: 6, y: 0, w: 3, h: 4, options: { metric: 'cpu' } },
    { type: 'pomodoro', x: 9, y: 0, w: 3, h: 4, options: {} },
    { type: 'breathe', x: 0, y: 4, w: 2, h: 4, options: {} },
    { type: 'chargecare', x: 2, y: 4, w: 2, h: 4, options: {} },
    { type: 'analog', x: 4, y: 4, w: 2, h: 4, options: {} },
    { type: 'moon', x: 6, y: 4, w: 2, h: 4, options: {} },
    { type: 'steam-library', x: 8, y: 4, w: 4, h: 4, options: { limit: 2 } },
  ];
  const size = { width: 1024, height: 600 };
  const native = await panel(context, { size, widgets });
  const old = await panel(context, { old: true, noAspectRatio: true, size, widgets });
  await expect(old.locator('style[data-cq-units]').first()).toBeAttached();
  const boxes = (page) => page.evaluate(() => ['.art-wrap', '.g-dial', '.br-ball', '.cc-wrap', '.analog', '.mo-disc', '.sl-cover']
    .flatMap((sel) => [...document.querySelectorAll('#pager .page:not([hidden]) ' + sel)].map((el, i) => {
      const r = el.getBoundingClientRect();
      return { box: sel + '#' + i, width: Math.round(r.width), height: Math.round(r.height) };
    })));
  await expect(old.locator('.sl-cover').first()).toBeVisible();
  // the boxes take their sizes from the filled-in units, measured asynchronously
  await expect(async () => {
    const expected = await boxes(native), actual = await boxes(old);
    expect(actual.map((b) => b.box)).toEqual(expected.map((b) => b.box));
    expect(expected.find((b) => b.box === '.art-wrap#0').width).toBeGreaterThan(40);
    const off = expected.flatMap((e, i) => {
      const a = actual[i];
      // the battery ring's box gets the full width there; the ring inside (a square viewBox) is as large as before
      const width = e.box.startsWith('.cc-wrap') ? Math.min(a.width, a.height) : a.width;
      return Math.abs(width - e.width) > 2 || Math.abs(a.height - e.height) > 2 ? [`${e.box} ${a.width}x${a.height} instead of ${e.width}x${e.height}`] : [];
    });
    expect(off).toEqual([]);
  }).toPass({ timeout: 10_000 });
});
