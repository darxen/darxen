// Serves app/build/web locally as Cloudflare Pages would: the `_headers`
// rules (cross-origin isolation included) and `/tgftp/*` through the same
// proxy code as the Pages Function, with an in-memory edge cache.
//
//   node web/cloudflare/dev_server.mjs [port] [build dir]
//
// Then open http://localhost:8788/. Live data comes from tgftp (or
// $UPSTREAM_BASE_URL). No Wrangler needed; `npx wrangler pages dev` is the
// closer imitation of the edge.
import { createReadStream } from 'node:fs';
import { readFile, stat } from 'node:fs/promises';
import { createServer } from 'node:http';
import { extname, join, normalize, resolve, sep } from 'node:path';
import { Readable } from 'node:stream';
import { fileURLToPath } from 'node:url';
import { createGzip } from 'node:zlib';

import { handle } from './lib/tgftp_proxy.js';

const here = fileURLToPath(new URL('.', import.meta.url));
const port = Number(process.argv[2] ?? 8788);
const root = resolve(process.argv[3] ?? join(here, '../../app/build/web'));

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript',
  '.mjs': 'text/javascript',
  '.json': 'application/json',
  '.wasm': 'application/wasm',
  '.png': 'image/png',
  '.otf': 'font/otf',
  '.ttf': 'font/ttf',
  '.frag': 'application/octet-stream',
};

/**
 * What the edge compresses: the content types Cloudflare does by default
 * (those of TYPES), and the paths compression_rule.json adds, whose type
 * (application/octet-stream) it leaves alone. Always gzip here.
 */
const compresses = (type, path) =>
  /^(text\/|application\/(json|wasm)|font\/)/.test(type) ||
  path.startsWith('/assets/assets/shapefiles/') ||
  path === '/assets/NOTICES';

/** `_headers` as `[{pattern: RegExp, headers: [[name, value]]}]`. */
function parseHeaders(text) {
  const rules = [];
  for (const line of text.split('\n')) {
    if (!line.trim() || line.trimStart().startsWith('#')) continue;
    if (/^\s/.test(line)) {
      const at = line.indexOf(':');
      rules.at(-1)?.headers.push([line.slice(0, at).trim(), line.slice(at + 1).trim()]);
    } else {
      const glob = line.trim().replace(/[.+?^${}()|[\]\\]/g, '\\$&').replace(/\*/g, '.*');
      rules.push({ pattern: new RegExp(`^${glob}$`), headers: [] });
    }
  }
  return rules;
}

const rules = parseHeaders(await readFile(join(root, '_headers'), 'utf8').catch(() => ''));
if (rules.length === 0) console.warn(`no ${root}/_headers: run tools/build-web.sh`);

/**
 * An in-memory `caches.default`. Like the edge, it keeps a response for its
 * `s-maxage` (else `max-age`) seconds, so listings stay as fresh as in
 * production; without one, for the dev server's lifetime.
 */
const cache = new Map();
const edgeCache = {
  match: async (key) => {
    const entry = cache.get(String(key));
    if (entry && entry.expires < Date.now()) cache.delete(String(key));
    else return entry?.response.clone();
  },
  put: async (key, response) => {
    const control = response.headers.get('Cache-Control') ?? '';
    const age = /s-maxage=(\d+)/.exec(control) ?? /max-age=(\d+)/.exec(control);
    const expires = age ? Date.now() + Number(age[1]) * 1000 : Infinity;
    cache.set(String(key), { response, expires });
  },
};

createServer(async (req, res) => {
  const url = new URL(req.url, `http://localhost:${port}`);
  try {
    if (url.pathname.startsWith('/tgftp/')) {
      const response = await handle(new Request(url, { method: req.method }), {
        fetch,
        cache: edgeCache,
        upstream: process.env.UPSTREAM_BASE_URL,
      });
      res.writeHead(response.status, Object.fromEntries(response.headers));
      if (response.body) Readable.fromWeb(response.body).pipe(res);
      else res.end();
      console.log(`${req.method} ${url.pathname}${url.search} → ${response.status} ${response.headers.get('X-Darxen-Cache') ?? ''}`);
      return;
    }
    let file = normalize(join(root, decodeURIComponent(url.pathname)));
    if (!file.startsWith(root + sep) && file !== root) throw Object.assign(new Error('outside'), { status: 403 });
    if ((await stat(file).catch(() => null))?.isDirectory()) file = join(file, 'index.html');
    // Pages answers any other path with the app (there's no 404.html), which
    // reads the address itself: `/KTLX/N0Q`. A missing file is still a 404.
    if (!(await stat(file).catch(() => null))?.isFile() && !extname(url.pathname)) file = join(root, 'index.html');
    if (!(await stat(file).catch(() => null))?.isFile()) throw Object.assign(new Error('not found'), { status: 404 });
    const headers = { 'Content-Type': TYPES[extname(file)] ?? 'application/octet-stream' };
    for (const rule of rules) {
      if (rule.pattern.test(url.pathname)) for (const [k, v] of rule.headers) headers[k] = v;
    }
    const gzip =
      compresses(headers['Content-Type'], url.pathname) && /\bgzip\b/.test(req.headers['accept-encoding'] ?? '');
    if (gzip) headers['Content-Encoding'] = 'gzip';
    res.writeHead(200, headers);
    if (gzip) createReadStream(file).pipe(createGzip()).pipe(res);
    else createReadStream(file).pipe(res);
  } catch (e) {
    res.writeHead(e.status ?? 500, { 'Content-Type': 'text/plain' });
    res.end(String(e.message));
  }
}).listen(port, '127.0.0.1', () => console.log(`serving ${root} at http://localhost:${port}/`));
