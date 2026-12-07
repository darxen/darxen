// Checks darxen.org's pages before a deploy (no dependencies):
//
//   node web/site/check.mjs [public-dir]
//
// For every .html under public/:
// - each relative href/src resolves to a file under public/, a page Pages
//   serves without its .html (`/privacy` for privacy.html), or a _redirects
//   source;
// - the page has a <title>, a viewport <meta> and lang="en".
// privacy.html must also say when it was last updated and keep none of the
// draft's `<…>` placeholders.
//
// Exits 1 with one line per problem.

import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(process.argv[2] ?? join(here, "public"));

/** Every file under `dir`, recursively. */
function filesUnder(dir) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? filesUnder(path) : [path];
  });
}

/** The source paths of `_redirects` (`/privacy-policy`). */
function redirectSources() {
  const file = join(root, "_redirects");
  if (!existsSync(file)) return new Set();
  return new Set(
    readFileSync(file, "utf8")
      .split("\n")
      .map((line) => line.trim())
      .filter((line) => line && !line.startsWith("#"))
      .map((line) => line.split(/\s+/)[0]),
  );
}

/** Whether site path `path` (`/privacy`, `/style.css`, `/`) is served. */
function served(path, redirects) {
  if (redirects.has(path)) return true;
  const file = join(root, ...path.split("/").filter(Boolean));
  if (!file.startsWith(root)) return false;
  if (path.endsWith("/")) return existsSync(join(file, "index.html"));
  return (
    (existsSync(file) && statSync(file).isFile()) ||
    existsSync(`${file}.html`) ||
    existsSync(join(file, "index.html"))
  );
}

/** Problems with the page at `file`. */
export function checkPage(file, html, redirects) {
  const page = relative(root, file).split(sep).join("/");
  const problems = [];
  if (!/<html[^>]*\slang="en"/i.test(html)) problems.push(`${page}: no lang="en"`);
  if (!/<title>[^<]+<\/title>/i.test(html)) problems.push(`${page}: no <title>`);
  if (!/<meta[^>]+name="viewport"/i.test(html)) {
    problems.push(`${page}: no viewport <meta>`);
  }
  const base = `/${page.includes("/") ? page.slice(0, page.lastIndexOf("/") + 1) : ""}`;
  // Comments aren't links.
  const body = html.replace(/<!--[\s\S]*?-->/g, "");
  for (const [, , link] of body.matchAll(/\s(href|src)="([^"]*)"/gi)) {
    if (/^(https?:|mailto:|data:|#)/i.test(link) || link.startsWith("//")) continue;
    const path = new URL(link, `https://site${base}`).pathname;
    if (!served(path, redirects)) problems.push(`${page}: broken link ${link}`);
  }
  if (page === "privacy.html") {
    if (!body.includes("Last updated")) problems.push(`${page}: no "Last updated"`);
    // Text between angle brackets left from the draft, raw or escaped:
    // `<contact email>`, `&lt;date published&gt;`. Only real HTML tags are
    // markup; `<developer name>` is not a tag.
    const tags =
      "html|head|meta|title|link|body|header|main|footer|nav|section|h[1-6]|p|ul|ol|li|a|strong|em|code|img|br|span|div";
    const markup = new RegExp(`<!DOCTYPE[^>]*>|<\\/?(?:${tags})(?=[\\s>/])[^>]*>`, "gi");
    const text = body.replace(markup, "");
    for (const [hole] of text.matchAll(/<[^>]*>|&lt;[^&]*&gt;/g)) {
      problems.push(`${page}: placeholder left: ${hole}`);
    }
  }
  return problems;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const redirects = redirectSources();
  const pages = filesUnder(root).filter((f) => f.endsWith(".html"));
  const problems = pages.flatMap((f) => checkPage(f, readFileSync(f, "utf8"), redirects));
  if (!pages.some((f) => relative(root, f) === "privacy.html")) {
    problems.push("privacy.html: missing");
  }
  for (const p of problems) console.error(p);
  console.log(`${pages.length} pages, ${problems.length} problems`);
  process.exit(problems.length ? 1 : 0);
}
