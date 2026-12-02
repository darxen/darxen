// Unit tests for the /tgftp/* proxy: `node web/cloudflare/test_proxy.mjs`.
// No network: upstream fetch and the edge cache are fakes.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import {
  IMMUTABLE_CACHE_CONTROL,
  LISTING_CACHE_CONTROL,
  SHORT_CACHE_CONTROL,
  USER_AGENT,
  cacheKey,
  settled,
  handle,
  parseRadarPath,
  upstreamUrl,
} from './lib/tgftp_proxy.js';

const ORIGIN = 'https://app.darxen.org';
const DIR = 'SL.us008001/DF.of/DC.radar/DS.p94r0/SI.ktbw/';
const NWS = 'https://tgftp.nws.noaa.gov';
const INDEX = `<html><head><title>Index of /${DIR}</title></head><body>
<tr><td><a href="sn.0042">sn.0042</a></td><td align="right">25-Nov-2026 18:27  </td><td align="right"> 95K</td></tr>
</body></html>`;

/** `caches.default`, in memory, keyed by URL. */
class FakeCache {
  entries = new Map();
  async match(key) {
    const hit = this.entries.get(String(key));
    return hit ? hit.clone() : undefined;
  }
  async put(key, response) {
    this.entries.set(String(key), response);
  }
}

/** An upstream that answers `routes[url]` (a function or a Response) and records requests. */
function fakeUpstream(routes) {
  const requests = [];
  const fetch = async (url, init) => {
    requests.push({ url: String(url), init });
    const route = routes[String(url)];
    if (route === undefined) return new Response('not found', { status: 404 });
    return typeof route === 'function' ? route() : route.clone();
  };
  return { fetch, requests };
}

// After every Last-Modified below has settled.
const LATER = Date.parse('2026-11-12T07:00:00Z');

async function run(path, { method = 'GET', routes = {}, cache = new FakeCache(), upstream, now = () => LATER } = {}) {
  const pending = [];
  const { fetch, requests } = fakeUpstream(routes);
  const response = await handle(new Request(`${ORIGIN}/tgftp/${path}`, { method }), {
    fetch,
    cache,
    upstream,
    waitUntil: (p) => pending.push(p),
    now,
  });
  await Promise.all(pending);
  return { response, requests, cache };
}

test('radar directories and ring files are allowed', () => {
  assert.deepEqual(parseRadarPath(`${ORIGIN}/tgftp/${DIR}`), { path: DIR, kind: 'dir', mtime: null });
  assert.deepEqual(parseRadarPath(`${ORIGIN}/tgftp/${DIR}sn.0042?m=1794281220`), {
    path: `${DIR}sn.0042`,
    kind: 'file',
    mtime: 1794281220,
  });
  assert.equal(parseRadarPath(`${ORIGIN}/tgftp/${DIR}sn.last?m=1`).mtime, null, 'sn.last has no generation');
  assert.equal(parseRadarPath(`${ORIGIN}/tgftp/${DIR}sn.0042?m=abc`).mtime, null);
  assert.equal(parseRadarPath(`${ORIGIN}/tgftp/SL.us008001/DF.of/DC.radar/DS.165h0/SI.kmax/`).kind, 'dir');
  // The outage index: every site's free text directory, in one listing.
  assert.deepEqual(parseRadarPath(`${ORIGIN}/tgftp/SL.us008001/DF.of/DC.radar/DS.75ftm/`), {
    path: 'SL.us008001/DF.of/DC.radar/DS.75ftm/',
    kind: 'dir',
    mtime: null,
  });
});

test('anything else is forbidden: other paths, traversal, other methods', async () => {
  for (const path of [
    '',
    'SL.us008001/',
    'SL.us008001/DF.of/DC.radar/',
    // Other product directories' site lists are not needed.
    'SL.us008001/DF.of/DC.radar/DS.p94r0/',
    'SL.us008001/DF.of/DC.radar/DS.75ftm/sn.0001',
    `${DIR}index.html`,
    `${DIR}sn.42`,
    `${DIR}../../../../etc/passwd`,
    `${DIR}%2e%2e/x/`,
    'SL.us008001/DF.of/DC.radar/DS.p94r0/SI.KTBW/',
    'SL.us008001/DF.of/DC.radar/DS.p94r0/SI.ktbw/sn.0042/',
    'data/raw/',
  ]) {
    const { response, requests } = await run(path, { routes: { [`${NWS}/${path}`]: new Response(INDEX) } });
    assert.equal(response.status, 403, path);
    assert.equal(requests.length, 0, `${path}: no upstream request`);
  }
  // Paths outside /tgftp/ (the function is mounted there; belt and braces).
  assert.equal(parseRadarPath(`${ORIGIN}/other/${DIR}`), null);

  for (const method of ['POST', 'PUT', 'DELETE', 'PATCH']) {
    const { response, requests } = await run(DIR, { method });
    assert.equal(response.status, 405, method);
    assert.equal(response.headers.get('Allow'), 'GET, HEAD, OPTIONS');
    assert.equal(requests.length, 0);
  }
  const preflight = await run(DIR, { method: 'OPTIONS' });
  assert.equal(preflight.response.status, 204);
  assert.equal(preflight.response.headers.get('Access-Control-Allow-Origin'), '*');
});

test('a listing is fetched once, cached for 30 s at the edge, with CORS', async () => {
  const routes = { [`${NWS}/${DIR}`]: new Response(INDEX, { status: 200 }) };
  const cache = new FakeCache();
  const first = await run(`${DIR}?nocache=1`, { routes, cache });
  assert.equal(first.response.status, 200);
  assert.equal(await first.response.text(), INDEX);
  assert.equal(first.response.headers.get('Cache-Control'), LISTING_CACHE_CONTROL);
  assert.match(LISTING_CACHE_CONTROL, /s-maxage=30\b/);
  assert.equal(first.response.headers.get('Access-Control-Allow-Origin'), '*');
  assert.equal(first.response.headers.get('X-Darxen-Cache'), 'MISS');
  assert.deepEqual(
    first.requests.map((r) => r.url),
    [`${NWS}/${DIR}`],
    'the query is not sent upstream',
  );
  assert.equal(first.requests[0].init.headers['User-Agent'], USER_AGENT);
  assert.ok(first.requests[0].init.signal instanceof AbortSignal, 'with a timeout');
  assert.deepEqual([...cache.entries.keys()], [`${NWS}/${DIR}`], 'keyed without the query');

  const second = await run(DIR, { routes, cache });
  assert.equal(second.requests.length, 0, 'served from the edge cache');
  assert.equal(second.response.headers.get('X-Darxen-Cache'), 'HIT');
  assert.equal(second.response.headers.get('Access-Control-Allow-Origin'), '*');
  assert.equal(await second.response.text(), INDEX);
});

test('a 200 that is not a directory index is refused and never cached', async () => {
  const routes = { [`${NWS}/${DIR}`]: new Response('<html><title>Please sign in</title></html>', { status: 200 }) };
  const { response, cache } = await run(DIR, { routes });
  assert.equal(response.status, 502);
  assert.equal(cache.entries.size, 0);
  assert.equal(response.headers.get('Cache-Control'), 'no-store');
});

test('a missing directory passes through as 404; upstream failures are 502, uncached', async () => {
  const missing = await run(DIR);
  assert.equal(missing.response.status, 404);
  assert.equal(missing.cache.entries.size, 0);

  const down = await run(DIR, { routes: { [`${NWS}/${DIR}`]: new Response('busy', { status: 503 }) } });
  assert.equal(down.response.status, 502);
  assert.equal(down.cache.entries.size, 0);

  const unreachable = await run(DIR, {
    routes: {
      [`${NWS}/${DIR}`]: () => {
        throw new TypeError('fetch failed');
      },
    },
  });
  assert.equal(unreachable.response.status, 502);
  assert.equal(unreachable.response.headers.get('Access-Control-Allow-Origin'), '*');
});

test('sn.NNNN?m= drops ?m= upstream, keeps it in the cache key, and is immutable', async () => {
  const bytes = new Uint8Array([1, 2, 3, 4]);
  const file = `${DIR}sn.0042`;
  const routes = {
    [`${NWS}/${file}`]: () =>
      new Response(bytes, { status: 200, headers: { 'Last-Modified': 'Thu, 12 Nov 2026 06:07:00 GMT' } }),
  };
  const m = Date.parse('2026-11-12T06:07:00Z') / 1000;
  const cache = new FakeCache();
  const first = await run(`${file}?m=${m}`, { routes, cache });
  assert.equal(first.response.status, 200);
  assert.deepEqual(new Uint8Array(await first.response.arrayBuffer()), bytes);
  assert.deepEqual(first.requests.map((r) => r.url), [`${NWS}/${file}`]);
  assert.equal(first.requests[0].init.redirect, 'manual');
  assert.equal(first.response.headers.get('Cache-Control'), IMMUTABLE_CACHE_CONTROL);
  assert.deepEqual([...cache.entries.keys()], [`${NWS}/${file}?m=${m}`]);
  assert.equal(cacheKey(NWS, { path: file, mtime: m }), `${NWS}/${file}?m=${m}`);

  const again = await run(`${file}?m=${m}`, { routes, cache });
  assert.equal(again.requests.length, 0);
  assert.deepEqual(new Uint8Array(await again.response.arrayBuffer()), bytes);

  // Another generation of the slot is another key.
  const next = await run(`${file}?m=${m + 300}`, { routes, cache });
  assert.equal(next.requests.length, 1);
});

test('without ?m=, for sn.last, or when the slot moved on, files are cached 30 s', async () => {
  const file = `${DIR}sn.0042`;
  const lastModified = 'Thu, 12 Nov 2026 06:07:00 GMT';
  const routes = {
    [`${NWS}/${file}`]: () => new Response('x', { headers: { 'Last-Modified': lastModified } }),
    [`${NWS}/${DIR}sn.last`]: () => new Response('x'),
  };
  for (const path of [file, `${DIR}sn.last`, `${file}?m=${Date.parse('2026-11-12T06:02:00Z') / 1000}`]) {
    const { response } = await run(path, { routes });
    assert.equal(response.headers.get('Cache-Control'), SHORT_CACHE_CONTROL, path);
  }
});

test('a file written in the last minute may be partial: cached 30 s, not immutable', async () => {
  const file = `${DIR}sn.0042`;
  const written = Date.parse('2026-11-12T06:07:40Z');
  const m = Date.parse('2026-11-12T06:07:00Z') / 1000;
  const routes = {
    [`${NWS}/${file}`]: () => new Response('part', { headers: { 'Last-Modified': new Date(written).toUTCString() } }),
  };
  const writing = await run(`${file}?m=${m}`, { routes, now: () => written + 5_000 });
  assert.equal(writing.response.headers.get('Cache-Control'), SHORT_CACHE_CONTROL);
  const done = await run(`${file}?m=${m}`, { routes, now: () => written + 60_000 });
  assert.equal(done.response.headers.get('Cache-Control'), IMMUTABLE_CACHE_CONTROL);

  assert.equal(settled(undefined, LATER), false, 'no Last-Modified: no telling');
  assert.equal(settled('garbage', LATER), false);
});

test('a missing ring file (tgftp redirects) is a 404, not a redirect', async () => {
  const file = `${DIR}sn.0007`;
  const { response } = await run(`${file}?m=1`, {
    routes: { [`${NWS}/${file}`]: new Response(null, { status: 301, headers: { Location: `/${DIR}` } }) },
  });
  assert.equal(response.status, 404);
  assert.equal(response.headers.get('Location'), null);
});

test('HEAD answers headers only; UPSTREAM_BASE_URL redirects the proxy', async () => {
  const head = await run(DIR, { method: 'HEAD', routes: { [`${NWS}/${DIR}`]: new Response(INDEX) } });
  assert.equal(head.response.status, 200);
  assert.equal(await head.response.text(), '');

  const darxend = 'http://darxend.local:8080/';
  assert.equal(upstreamUrl(darxend, DIR), `http://darxend.local:8080/${DIR}`);
  const viaDarxend = await run(DIR, { upstream: darxend, routes: { [`http://darxend.local:8080/${DIR}`]: new Response(INDEX) } });
  assert.equal(viaDarxend.response.status, 200);
  assert.deepEqual(viaDarxend.requests.map((r) => r.url), [`http://darxend.local:8080/${DIR}`]);
});
