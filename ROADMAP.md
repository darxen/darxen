
# Ready to implement

## `app.darxen.org` Cloudflare Pages deployment & `/tgftp/*` edge-caching proxy
- **Goal**: Package the Flutter Web build and a zero-cost Cloudflare Pages Function (`/tgftp/*`) so `https://app.darxen.org` can be deployed to Cloudflare Pages' free tier with one command (or CI push), solving browser CORS, caching NWS directory listings and radar frames at Cloudflare's edge, and remaining drop-in compatible with a future `darxend` backend.
- **Crate / File Targets**:
  - `web/cloudflare/functions/tgftp/[[path]].js` (new): Cloudflare Pages Function proxying `/tgftp/SL.us008001/DF.of/DC.radar/*` to `https://tgftp.nws.noaa.gov/SL.us008001/DF.of/DC.radar/*` (or an `UPSTREAM_BASE_URL` environment variable so it can be pointed at a `darxend` server without redeploying the web app).
  - `web/cloudflare/_headers` (new): static asset caching headers for Cloudflare Pages (`Cache-Control` for `.wasm`, `.shp`, `.shx`, `.dbf`, fonts, and `index.html`).
  - `web/cloudflare/wrangler.toml` (new): Cloudflare Pages project config (`name = "darxen-app"`, `pages_build_output_dir = "../../app/build/web"`).
  - `tools/build-web.sh`: copy `web/cloudflare/_headers` into `app/build/web/` and stage the Pages output so `npx wrangler pages deploy app/build/web` (or Cloudflare git integration) deploys both the static app and `functions/tgftp/[[path]].js`.
  - `web/cloudflare/test_proxy.mjs` (new): Node.js unit test for the Pages Function request validation, upstream URL mapping, edge cache keys, and cache headers.
  - Remove `darxen.org website build and publish (cloudflare free static hosting)` from `# Planning` once complete (or split marketing landing page vs `app.darxen.org` if desired).
- **Technical Design**:
  - **Path & method security in `functions/tgftp/[[path]].js`**:
    - Only allow `GET`, `HEAD`, and `OPTIONS`.
    - Validate that the path matches `/^SL\.us008001\/DF\.of\/DC\.radar\/DS\.[A-Za-z0-9_]+\/SI\.[a-z0-9]{4}\/(?:sn\.(?:[0-9]{4}|last))?$/`. Reject any other path or traversal (`..`) with `403 Forbidden`, so the proxy can never be abused as an open relay.
  - **Edge caching (`caches.default`) & NWS server etiquette**:
    - **Directory listings** (trailing `/`):
      - Cache key: normalized upstream directory URL (ignoring query params).
      - Check `caches.default.match(cacheKey)`. On miss, fetch upstream with `User-Agent: darxen-web/0.1 (+https://app.darxen.org)` and a 10 s timeout.
      - Verify status 200 and that the body contains `Index of /` (so a captive error or auth page is never cached as a valid listing).
      - Store in `caches.default` and return with `Cache-Control: public, max-age=20, s-maxage=30, stale-while-revalidate=30`. Regardless of how many browser users watch a site, Cloudflare hits `tgftp.nws.noaa.gov` at most once every 30 s per active directory.
    - **Ring files (`sn.NNNN` / `sn.last`)**:
      - When the client passes `?m=<mtime_epoch>` on `sn.NNNN`, include `?m=<mtime_epoch>` in the Cloudflare edge `cacheKey` (while stripping `?m=...` before requesting from `tgftp.nws.noaa.gov`), and return `Cache-Control: public, max-age=86400, s-maxage=86400, immutable`.
      - Because `sn.NNNN` at a given `mtime` never changes, both the browser's disk HTTP cache and Cloudflare's edge cache serve it with **zero** upstream NWS traffic after the first download.
      - Without `?m=` (or for `sn.last`), use `Cache-Control: public, max-age=30, s-maxage=30`.
    - **CORS headers**: add `Access-Control-Allow-Origin: *` (or `https://app.darxen.org` + `http://localhost:*` for local `flutter run -d chrome` testing against the deployed proxy).
  - **Static asset headers (`_headers`)**:
    - `/assets/shapefiles/*` and `/pkg/*.wasm`: `Cache-Control: public, max-age=604800` (with ETag revalidation) so returning users don't re-download the ~18 MB (5 MB brotli) shapefiles or WASM binary.
  - **Local dev & deployment workflow**:
    - Document in `app/README.md` how to run locally (`flutter run -d chrome --dart-define=DARXEN_HTTPS_BASE=https://app.darxen.org/tgftp` or via `npx wrangler pages dev app/build/web`) and how to deploy to `app.darxen.org` (`tools/build-web.sh && npx wrangler pages deploy`).
- **Verification / Done Criteria**:
  - `node web/cloudflare/test_proxy.mjs` passes:
    - allows valid directory and `sn.0042?m=1794281220` paths;
    - rejects non-radar paths, `..`, and `POST` requests with 403/405;
    - strips `?m=` from the upstream NWS URL while keeping it in the edge cache key and returning `immutable` `Cache-Control`;
    - refuses to cache a 200 HTML response that lacks `Index of /`;
    - sets 30 s `s-maxage` on directory listings and attaches CORS headers.
  - `tools/build-web.sh` produces a self-contained deployment directory in `app/build/web` with `_headers`, `pkg/darxen_bridge_bg.wasm`, and `functions/tgftp/[[path]].js` wired for Wrangler.
  - Boot the built bundle locally with a static server (or headless Chrome / integration test) and verify that `app/build/web/index.html` loads `darxen_bridge_bg.wasm`, renders the initial `NationalMapView` + `WelcomeCard`, and searches sites/ZIP codes in the browser.

# Planning

## Known issues

Misc:
 * when resuming an animation while paused on the last frame, don't use the longer frame delay for that last frame the first time in the loop.

## New features

TODO:
 * unbounded frame history: database-backed archive beyond the 60-frame cache and the server's 251-slot ring, so long loops are possible (e.g. render a multi-day hurricane passage). Thin out or skip trivial clear-air / empty scans. Probably needs a historical source (NCEI / AWS Level III archive) for backfill. GUI: scale the loop window and scrub back to earlier storms.
 * favourite radar sites: star sites in the radar chooser, with a Favourites section above Recent, and favourites shown with a star on their map pips
 * cursor readout (GRLevel3 status bar): azimuth/range from the radar, value under the cursor (`RadarRaster::value_of`), beam height, lat/lon
 * settings screen with persisted preferences (overlay `AnnotationConfig`, map layers, default site/product), replacing the temporary dart-define and keyboard toggles
 * in-app animation export: write the trimmed loop range to GIF from the GUI (save dialog, or the share sheet on mobile), reusing `darxen_render::animation` through the bridge
 * radar smoothing with marching squares (+ gui toggle)
 * (maybe) volume-only loop toggle: hide SAILS supplemental cuts for an evenly spaced loop (key, toolbar control, CLI `--no-sails`), with the frame count meaning visible frames. Decide after trying the SAILS labels.
 * precipitation and derived radial products (GRLevel3's RAINFALL / DERIVED menus): DSP 138, DAA 170, DTA 172, DPR 176 (generic packet 28), DVL 134, EET 135, DHR 32, plus the 16-level OHP/THP/STP (78/79/80). Each needs a palette and legend, and accumulations need an "inches" unit setting. Add them as a third group under "More".
 * support for raster products
 * support for storm tracks
 * support for warning/watch polygons
 * support for displaying multiple products within a single viewport (side by side and quad layouts)
 * support for compositing multiple radar frames from nearby sites (including a nationwide collage view)
 * darxen.org website build and publish (cloudflare free static hosting)
 * darxen android app build
 * time-scaled playback for composite views (multiple sites, or several products from one site): a `FrameTiming` implementation where each frame's duration is proportional to the real gap between scans, with long gaps (outages, cadence changes) condensed to a frame or two. Single-site, single-product views stay on `UniformTiming`. Do this alongside compositing.
 * more animation export formats behind the `AnimationEncoder` trait: APNG (full colour), WebP, MP4 (via ffmpeg, for multi-day loops)
 * city names and radar site pips in CLI (`darxen-render`) output, reusing the app's label placement (sites before cities) and the bundled font from the metadata overlay
