// The `/tgftp/*` proxy behind app.darxen.org: the web app's only way to the
// NWS radar server, which sends no CORS headers.
//
// * Only radar ring paths (and the outage index, `DS.75ftm/`) pass, and
//   only GET, HEAD and OPTIONS: never an open relay.
// * Directory listings are cached at the edge for 30 s, so however many
//   browsers watch a site, tgftp sees about two listings a minute per
//   directory. A 200 that is not an `Index of /` page is never cached.
// * `sn.NNNN?m=<mtime>` names one generation of a ring slot: cached at the
//   edge and in browsers for a day as immutable. `?m=` is part of the edge
//   cache key and dropped upstream. A file modified in the last minute may
//   still be being written (tgftp serves it partial), so it is cached
//   briefly instead.
//
// Pure apart from `fetch` and the cache, both passed in, so
// `test_proxy.mjs` runs it under Node.

export const DEFAULT_UPSTREAM = 'https://tgftp.nws.noaa.gov';
export const USER_AGENT = 'darxen-web/0.1 (+https://app.darxen.org)';
export const UPSTREAM_TIMEOUT_MS = 10_000;
/** How long after its last write a ring file is taken as complete. */
export const SETTLE_MS = 60_000;

export const LISTING_CACHE_CONTROL = 'public, max-age=20, s-maxage=30, stale-while-revalidate=30';
export const IMMUTABLE_CACHE_CONTROL = 'public, max-age=86400, s-maxage=86400, immutable';
export const SHORT_CACHE_CONTROL = 'public, max-age=30, s-maxage=30';

/** Where the proxy is mounted. */
const PREFIX = '/tgftp/';

/**
 * A ring directory, `sn.NNNN` or `sn.last`, below the radar root; or the
 * free text messages' directory of site directories (`DS.75ftm/`, the
 * outage index: one listing for the whole network).
 */
const RADAR_PATH =
  /^SL\.us008001\/DF\.of\/DC\.radar\/DS\.(?:[A-Za-z0-9_]+\/SI\.[a-z0-9]{4}\/(?:sn\.(?:[0-9]{4}|last))?|75ftm\/)$/;

const CORS = {
  'Access-Control-Allow-Origin': '*',
  'Access-Control-Allow-Methods': 'GET, HEAD, OPTIONS',
  'Access-Control-Max-Age': '86400',
  // Loadable from a cross-origin isolated page elsewhere (local development).
  'Cross-Origin-Resource-Policy': 'cross-origin',
};

/**
 * What a request asks for: `{path, kind, mtime}` with `kind` `'dir'` or
 * `'file'` and `mtime` the `?m=` epoch (files only), or `null` when the
 * path is not a radar path.
 */
export function parseRadarPath(url) {
  const { pathname, searchParams } = new URL(url);
  if (!pathname.startsWith(PREFIX)) return null;
  const path = pathname.slice(PREFIX.length);
  let decoded;
  try {
    decoded = decodeURIComponent(path);
  } catch {
    return null;
  }
  if (path.includes('..') || decoded.includes('..') || !RADAR_PATH.test(path)) return null;
  const kind = path.endsWith('/') ? 'dir' : 'file';
  const m = searchParams.get('m');
  const mtime = kind === 'file' && /^sn\.[0-9]{4}$/.test(path.slice(path.lastIndexOf('/') + 1)) && /^[0-9]{1,12}$/.test(m ?? '')
    ? Number(m)
    : null;
  return { path, kind, mtime };
}

/** The upstream URL: never with the client's query. */
export function upstreamUrl(base, path) {
  return `${(base || DEFAULT_UPSTREAM).replace(/\/+$/, '')}/${path}`;
}

/** The edge cache key: the upstream URL, plus `?m=` for a slot generation. */
export function cacheKey(base, { path, mtime }) {
  const url = upstreamUrl(base, path);
  return mtime == null ? url : `${url}?m=${mtime}`;
}

function respond(status, body, headers = {}) {
  return new Response(body, { status, headers: { ...CORS, 'Cache-Control': 'no-store', ...headers } });
}

/** A copy of `response` with CORS headers (and `extra`) added. */
function withCors(response, extra = {}) {
  const headers = new Headers(response.headers);
  for (const [k, v] of Object.entries({ ...CORS, ...extra })) headers.set(k, v);
  return new Response(response.body, { status: response.status, statusText: response.statusText, headers });
}

/**
 * Whether the upstream `Last-Modified` is the minute `mtime` names (tgftp
 * lists to the minute). Without the header there is nothing to contradict.
 */
export function sameGeneration(lastModified, mtime) {
  if (!lastModified) return true;
  const ms = Date.parse(lastModified);
  return Number.isNaN(ms) || Math.floor(ms / 60_000) === Math.floor(mtime / 60);
}

/**
 * Whether a file last modified at `lastModified` has stopped changing by
 * `now` (ms). Without the header there is no telling.
 */
export function settled(lastModified, now) {
  const ms = Date.parse(lastModified ?? '');
  return !Number.isNaN(ms) && now - ms >= SETTLE_MS;
}

/**
 * Handles one request.
 *
 * @param {Request} request
 * @param {{fetch: typeof fetch, cache: Cache, upstream?: string, waitUntil?: (p: Promise<unknown>) => void, now?: () => number}} deps
 */
export async function handle(request, { fetch, cache, upstream, waitUntil = () => {}, now = Date.now }) {
  if (request.method === 'OPTIONS') return respond(204, null);
  if (request.method !== 'GET' && request.method !== 'HEAD') {
    return respond(405, 'method not allowed', { Allow: 'GET, HEAD, OPTIONS' });
  }
  const target = parseRadarPath(request.url);
  if (target == null) return respond(403, 'forbidden: not a radar path');

  const response = await (target.kind === 'dir' ? listing : ringFile)(target, { fetch, cache, upstream, waitUntil, now });
  return request.method === 'HEAD' ? new Response(null, { status: response.status, headers: response.headers }) : response;
}

async function fetchUpstream(fetch, url, init = {}) {
  return fetch(url, {
    ...init,
    headers: { 'User-Agent': USER_AGENT },
    signal: AbortSignal.timeout(UPSTREAM_TIMEOUT_MS),
  });
}

async function listing(target, { fetch, cache, upstream, waitUntil }) {
  const key = cacheKey(upstream, target);
  const hit = await cache.match(key);
  if (hit) return withCors(hit, { 'X-Darxen-Cache': 'HIT' });

  let response;
  try {
    response = await fetchUpstream(fetch, upstreamUrl(upstream, target.path));
  } catch (e) {
    return respond(502, `upstream: ${e}`);
  }
  // No such directory: the site does not carry the product. Pass it on
  // (the app reads it as an empty ring), briefly cacheable.
  if (response.status === 403 || response.status === 404) {
    return respond(response.status, null, { 'Cache-Control': SHORT_CACHE_CONTROL });
  }
  if (response.status !== 200) return respond(502, `upstream: HTTP ${response.status}`);
  const body = await response.text();
  // A login, captive or error page must not pass for a listing.
  if (!body.includes('Index of /')) return respond(502, 'upstream: not a directory index');

  const fresh = new Response(body, {
    status: 200,
    headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': LISTING_CACHE_CONTROL },
  });
  waitUntil(cache.put(key, fresh.clone()));
  return withCors(fresh, { 'X-Darxen-Cache': 'MISS' });
}

async function ringFile(target, { fetch, cache, upstream, waitUntil, now }) {
  const key = cacheKey(upstream, target);
  const hit = await cache.match(key);
  if (hit) return withCors(hit, { 'X-Darxen-Cache': 'HIT' });

  let response;
  try {
    // A missing file answers 301 (to the directory): don't follow it.
    response = await fetchUpstream(fetch, upstreamUrl(upstream, target.path), { redirect: 'manual' });
  } catch (e) {
    return respond(502, `upstream: ${e}`);
  }
  if ([301, 302, 404].includes(response.status)) return respond(404, 'no such file');
  if (response.status !== 200) return respond(502, `upstream: HTTP ${response.status}`);

  const bytes = await response.arrayBuffer();
  const lastModified = response.headers.get('Last-Modified');
  // Immutable only when the slot still holds the generation asked for (a
  // slot rewritten since the client's listing must not be cached forever
  // under the old mtime) and has finished being written (nor may a partial
  // file).
  const immutable =
    target.mtime != null && sameGeneration(lastModified, target.mtime) && settled(lastModified, now());
  const headers = {
    'Content-Type': 'application/octet-stream',
    'Cache-Control': immutable ? IMMUTABLE_CACHE_CONTROL : SHORT_CACHE_CONTROL,
  };
  if (lastModified) headers['Last-Modified'] = lastModified;
  const fresh = new Response(bytes, { status: 200, headers });
  waitUntil(cache.put(key, fresh.clone()));
  return withCors(fresh, { 'X-Darxen-Cache': 'MISS' });
}
