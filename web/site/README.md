# darxen.org

The static site at `https://darxen.org`: a placeholder home page, the
privacy policy (`/privacy`) and a 404 page. It's the `darxen-site`
Cloudflare Pages project, separate from the web app (`darxen-app`, at
app.darxen.org, in `../cloudflare`).

Everything under `public/` is published as written: there's no build step.
Keep notes and tooling (this file, `check.mjs`, `wrangler.toml`) outside it.

- `public/index.html`: the home page. The landing page will replace it.
- `public/privacy.html`: the privacy policy, from
  [`docs/store/privacy-policy.md`](../../docs/store/privacy-policy.md), the
  reviewed text. Change both together, with a new "Last updated" date, before
  any release that changes what the app sends or stores (in-app crash or
  error reporting, for example, which also changes Play's data-safety form)
  or the sites' analytics.
- `public/404.html`: what Pages serves for any missing path.
- `public/style.css`: the one stylesheet. No web fonts and no scripts, as the
  Content-Security-Policy in `public/_headers` requires.
- `public/_headers`, `public/_redirects`: response headers for every path;
  `/privacy-policy` → `/privacy`, `/app` → app.darxen.org,
  `/releases/desktop/*` → the latest GitHub release's assets (the desktop
  apps' update feed; deploy it before their first release). Pages serves
  `privacy.html` at `/privacy` and redirects `/privacy.html` there itself.

## Check

```bash
node web/site/check.mjs
```

Every relative link must resolve to a file, a page or a `_redirects` source;
every page needs a `<title>`, a viewport `<meta>` and `lang="en"`; and
`privacy.html` needs its "Last updated" line and no `<…>` placeholders from
the draft. CI runs it in the "Web (proxy + site)" job.

## Preview

```bash
cd web/site && npx wrangler pages dev
```

serves `public/` with the `_headers` and `_redirects` applied, as Pages will.

## Deploy

```bash
cd web/site && npx wrangler pages deploy
```

### One-time setup

1. Create the project: `npx wrangler pages project create darxen-site
   --production-branch main --force` (or in the dashboard: Workers & Pages →
   Create → Pages → Upload assets). Wrangler 4.17x hands Pages commands to
   Workers unless `--force` is given, and that fails without a Workers
   config. Once the project exists, `pages deploy` needs no `--force`.
2. Attach the custom domain: the project's **Custom domains** →
   **Set up a custom domain** → `darxen.org`. The zone is on Cloudflare, so
   the dashboard creates the DNS record; through the API, add it yourself
   (a proxied `CNAME darxen.org → darxen-site.pages.dev`). Until Pages has
   validated the domain and issued its certificate (a few minutes), the
   apex answers 522.
3. `www`: add a proxied DNS record for `www.darxen.org` (an `AAAA` to
   `100::`, which only exists to be redirected), and a redirect rule
   (Rules → Redirect Rules): when the hostname is `www.darxen.org`, a dynamic
   redirect to `concat("https://darxen.org", http.request.uri.path)`, 301,
   keeping the query string.

Instead of deploying by hand, Cloudflare's git integration can deploy on
every push: root directory `web/site`, no build command, output directory
`public`.

### Analytics

The privacy policy says darxen.org and app.darxen.org use Cloudflare Web
Analytics, with the beacon injected automatically on the zone's hostnames
(not on `*.pages.dev`). The beacon loads from
`static.cloudflareinsights.com` and reports to the site's own
`/cdn-cgi/rum` (or `cloudflareinsights.com`), so the Content-Security-Policy
in `public/_headers` allows:

```text
script-src 'self' https://static.cloudflareinsights.com; connect-src 'self' https://cloudflareinsights.com
```

Drop both if analytics is ever turned off, and update the privacy policy.

app.darxen.org sets no CSP, and its `Cross-Origin-Embedder-Policy:
require-corp` accepts the beacon, which is served with
`Cross-Origin-Resource-Policy: cross-origin`. Checked on 2026-12-07: the
beacon loads, `/cdn-cgi/rum` answers 204, and the page stays
`crossOriginIsolated`.
