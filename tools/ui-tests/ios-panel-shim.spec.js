const { test, expect } = require('@playwright/test');
const fs = require('fs');
const path = require('path');
const vm = require('vm');

// Archived bridge for legacy clients. The native iOS app does not load this fixture.
const shim = fs.readFileSync(
  path.resolve(__dirname, 'fixtures/legacy-panel-shim.js'),
  'utf8'
);

function panelBridge() {
  const requests = [];
  const replies = [];
  const window = {
    __phoneboxIOS: true,
    __phoneboxBridgeKey: 'test-key',
    __phoneboxKey: 'test-key',
    __phoneboxBridgeState: { pcs: [], version: 'test', is24Hour: true },
    location: { href: 'phonebox://localhost/www/index.html', protocol: 'phonebox:', host: 'localhost' },
    fetch: async () => ({ ok: true }),
    webkit: {
      messageHandlers: {
        phoneboxProxy: {
          postMessage(message) {
            requests.push(message);
            return new Promise((resolve) => replies.push(() => resolve({
              status: 200, statusText: 'OK', headers: {}, body: '',
            })));
          },
        },
        phoneboxNative: { postMessage: async () => ({ ok: true }) },
      },
    },
  };
  window.window = window;
  const context = {
    window, URL, Request, Headers, Response, DOMException, TextEncoder, btoa, atob,
    Uint8Array, ArrayBuffer, Promise, Number, JSON, String, Object, TypeError,
  };
  vm.runInNewContext(shim, context);
  return { window, requests, replies };
}

async function drainReplies(replies) {
  for (;;) {
    await new Promise((resolve) => setImmediate(resolve));
    if (replies.length) {
      replies.shift()();
      continue;
    }
    await new Promise((resolve) => setImmediate(resolve));
    if (!replies.length) return;
  }
}

function payloads(requests) {
  return requests.map((request) => JSON.parse(request.bodyText ?? Buffer.from(request.body, 'base64').toString()));
}

test('iOS trackpad bridge splits accumulated movement at the agent limits', async () => {
  const { window, requests, replies } = panelBridge();
  window.Android.trackpad('test-key', 'move', 400, -300, 0);
  window.Android.trackpad('test-key', 'move', 400, -300, 0);
  window.Android.trackpad('test-key', 'move', 400, -300, 0);

  await drainReplies(replies);

  const messages = payloads(requests);
  expect(messages.every(({ dx, dy }) => Math.abs(dx) <= 500 && Math.abs(dy) <= 500)).toBe(true);
  expect(messages.reduce((sum, { dx }) => sum + dx, 0)).toBe(1200);
  expect(messages.reduce((sum, { dy }) => sum + dy, 0)).toBe(-900);
});

test('iOS trackpad bridge splits accumulated scrolling at the agent limits', async () => {
  const { window, requests, replies } = panelBridge();
  window.Android.trackpad('test-key', 'scroll', 0, 0, 0);
  window.Android.trackpad('test-key', 'scroll', 700, -700, 700);
  window.Android.trackpad('test-key', 'scroll', 700, -700, 700);

  await drainReplies(replies);

  const messages = payloads(requests);
  expect(messages.every(({ dx, dy, delta }) =>
    Math.abs(dx) <= 1000 && Math.abs(dy) <= 1000 && Math.abs(delta) <= 1000)).toBe(true);
  expect(messages.reduce((sum, { dx }) => sum + dx, 0)).toBe(1400);
  expect(messages.reduce((sum, { dy }) => sum + dy, 0)).toBe(-1400);
  expect(messages.reduce((sum, { delta }) => sum + delta, 0)).toBe(1400);
});

test('iOS trackpad bridge bounds horizontal scroll messages', async () => {
  const { window, requests, replies } = panelBridge();
  window.Android.trackpad('test-key', 'hscroll', 0, 0, 0);
  window.Android.trackpad('test-key', 'hscroll', 700, 0, 700);
  window.Android.trackpad('test-key', 'hscroll', 700, 0, 700);

  await drainReplies(replies);

  const messages = payloads(requests);
  expect(messages.every(({ dx, delta }) => Math.abs(dx) <= 1000 && Math.abs(delta) <= 1000)).toBe(true);
  expect(messages.reduce((sum, { dx }) => sum + dx, 0)).toBe(1400);
  expect(messages.reduce((sum, { delta }) => sum + delta, 0)).toBe(1400);
});

test('iOS trackpad bridge bounds work for pathological samples', async () => {
  const { window, requests, replies } = panelBridge();
  window.Android.trackpad('test-key', 'move', 1e100, -1e100, 0);

  await drainReplies(replies);

  const messages = payloads(requests);
  expect(messages).toHaveLength(20);
  expect(messages.every(({ dx, dy }) => Math.abs(dx) <= 500 && Math.abs(dy) <= 500)).toBe(true);
  expect(messages.reduce((sum, { dx }) => sum + dx, 0)).toBe(10000);
  expect(messages.reduce((sum, { dy }) => sum + dy, 0)).toBe(-10000);
});

test('iOS abort targets only the original native request', async () => {
  const { window, requests, replies } = panelBridge();
  const controller = new AbortController();
  const first = window.fetch('/agent/api/run/test', { method: 'POST', signal: controller.signal, headers: { 'X-PhoneBox-Timeout': '5000' } });
  const other = window.fetch('/agent/api/state');
  controller.abort();
  expect(await first.catch((error) => error.name)).toBe('AbortError');
  expect(requests[0].headers['x-phonebox-timeout']).toBe('5000');
  expect(requests[2]).toEqual({ key: 'test-key', id: requests[0].id, cancel: true });
  expect(requests[1].id).not.toBe(requests[0].id);
  await drainReplies(replies);
  expect((await other).status).toBe(200);
});

test('iOS panel scopes cache and replays a missed notification once after switching transport', async ({ page }) => {
  await page.addInitScript(() => {
    window.__phoneboxIOS = true;
    window.__phoneboxBridgeState = { pcs: [{ active: true, id: location.hash.slice(1) }] };
  });
  await page.goto('/panel/#first');
  await page.evaluate(async () => {
    const m = await import('/panel/main.js');
    m.store.set('notes', [{ title: 'only first' }]);
  });
  await page.goto('/panel/?second=1#second');
  const old = await page.evaluate(async () => {
    const m = await import('/panel/main.js');
    const prior = m.store.get('notes', []);
    const send = (name,data) => window.onAgentStream(name,JSON.stringify(data));
    // The polling fallback has already observed seq 10 on Wi-Fi.
    m.applyState({ ts: Date.now(), evSeq: 10 });
    window.__phoneboxStreamRoute = 'wifi';
    send('close',{});
    const original = window.fetch;
    const event = { seq: 11, kind: 'notify', data: { text: 'from the gap' } };
    window.fetch = async (url,opts) => {
      if (!String(url).includes('/api/state')) return original(url,opts);
      window.lastReplay ??= String(url);
      return Response.json({ ts: Date.now(), evSeq: 11, events: [event] });
    };
    send('open',{ route: 'usb' });
    send('state',{ ts: Date.now(), evSeq: 11 });
    window.repeatEvent = () => send('event',event);
    return prior;
  });
  expect(old).toEqual([]);
  await expect.poll(() => page.evaluate(() => window.lastReplay)).toContain('?ev=10');
  await expect.poll(() => page.evaluate(async () => {
    const m = await import('/panel/main.js');
    return m.D.notes.filter((n) => n.text === 'from the gap').length;
  })).toBe(1);
  expect(await page.evaluate(async () => {
    window.repeatEvent();
    const m = await import('/panel/main.js');
    return [window.__phoneboxStreamRoute, m.D.notes.filter((n) => n.text === 'from the gap').length];
  })).toEqual(['usb',1]);
});


test('iOS battery reminders follow the active stream, then the latest request route', async () => {
  const { window } = panelBridge();
  window.webkit.messageHandlers.phoneboxProxy.postMessage = async () => ({ status: 200, route: 'wifi' });
  await window.fetch('/agent/api/state');
  expect(window.Android.transport('test-key')).toBe('wifi');
  window.__phoneboxStreamRoute = 'usb';
  expect(window.Android.transport('test-key')).toBe('usb');
  expect(window.Android.transport('wrong-key')).toBe('');
  window.__phoneboxStreamRoute = '';
  expect(window.Android.transport('test-key')).toBe('wifi');
});
