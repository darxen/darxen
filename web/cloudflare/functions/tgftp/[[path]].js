// Cloudflare Pages Function for `/tgftp/*`: see ../../lib/tgftp_proxy.js.
// `UPSTREAM_BASE_URL` (a Pages environment variable) points it at another
// server with tgftp's layout, such as a future `darxend`.
import { handle } from '../../lib/tgftp_proxy.js';

export function onRequest({ request, env, waitUntil }) {
  return handle(request, {
    fetch,
    cache: caches.default,
    upstream: env.UPSTREAM_BASE_URL,
    waitUntil,
  });
}
