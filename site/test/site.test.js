import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { onRequest, prefersMarkdown } from "../functions/_middleware.js";

const SITE = "https://getleftovers.dev";
const PAGES = { "/": "index", "/about": "about", "/privacy": "privacy", "/contact": "contact" };
const read = (name) => readFileSync(new URL(`../public/${name}`, import.meta.url), "utf8");

// Answers like Pages does for the files in public/.
function serve(path) {
  const name = PAGES[path] ? `${PAGES[path]}.html` : path.slice(1);
  try {
    return new Response(read(name), { headers: { "Content-Type": "text/html", ETag: '"file"' } });
  } catch {
    return new Response(read("404.html"), { status: 404, headers: { "Content-Type": "text/html" } });
  }
}

async function get(address, headers = {}, stars = "0") {
  globalThis.fetch = async () => {
    if (stars === null) throw new Error("offline");
    return Response.json({ message: stars });
  };
  const asset = async (request) => serve(new URL(request.url).pathname);
  const request = new Request(new URL(address, SITE), { headers });
  return onRequest({ request, env: { ASSETS: { fetch: asset } }, next: async (inner) => asset(inner ?? request) });
}

// Stands in for the one from Cloudflare, for the single use the site makes of it.
globalThis.HTMLRewriter = class {
  on(selector, handler) {
    assert.equal(selector, ".stars");
    this.handler = handler;
    return this;
  }
  transform(response) {
    let text = "";
    let hidden = true;
    this.handler.element({
      removeAttribute: () => (hidden = false),
      setInnerContent: (content) => (text = content),
    });
    return new Response(`${hidden ? "hidden" : "shown"}: ${text}`, response);
  }
};

for (const [path, name] of Object.entries(PAGES)) {
  test(`${path} says what it is and where it lives`, () => {
    const html = read(`${name}.html`);
    assert.match(html, /<html lang="en">/);
    assert.ok(html.includes(`<link rel="canonical" href="${SITE}${path}">`));
    assert.ok(html.includes(`<meta property="og:url" content="${SITE}${path}">`));
    assert.ok(html.includes(`<meta property="og:image" content="${SITE}/og.png">`));
    assert.match(html, /<meta property="og:type" content="[^"]+">/);
    assert.ok(!html.includes("pages.dev"));
    assert.ok(read("sitemap.xml").includes(`<loc>${SITE}${path}</loc>`));
  });
}

test("the product terms in the structured data are on the page", () => {
  const html = read("index.html");
  const data = JSON.parse(/ld\+json">(.*?)<\/script>/s.exec(html)[1]);
  const app = data["@graph"].find((item) => item["@type"] === "SoftwareApplication");
  const body = html.slice(html.indexOf("<body")).toLowerCase();
  for (const term of app.keywords.split(", ")) {
    assert.ok(body.includes(term), term);
    assert.ok(/<title>(.*?)<\/title>/.exec(html)[1].toLowerCase().includes(term), term);
  }
});

test("Markdown has to be asked for", async () => {
  assert.equal(prefersMarkdown("text/markdown"), true);
  assert.equal(prefersMarkdown("text/html, text/markdown;q=0.5"), false);
  assert.equal(prefersMarkdown("*/*"), false);
  const page = await get("/", { Accept: "text/markdown" });
  assert.equal(page.headers.get("Content-Type"), "text/markdown; charset=utf-8");
  assert.equal(page.headers.get("Vary"), "Accept");
  assert.equal(await page.text(), read("index.md"));
});

test("a missing page is a 404 in both formats", async () => {
  assert.equal((await get("/nothing")).status, 404);
  const page = await get("/nothing", { Accept: "text/markdown" });
  assert.equal(page.status, 404);
  assert.equal(await page.text(), read("404.md"));
});

test("the old address forwards, and previews do not", async () => {
  const moved = await get("https://leftovers-app.pages.dev/about?a=1");
  assert.equal(moved.status, 301);
  assert.equal(moved.headers.get("Location"), `${SITE}/about?a=1`);
  assert.equal((await get("https://1a2b3c.leftovers-app.pages.dev/about")).status, 200);
});

test("stars show from the first one, and only when they are known", async () => {
  assert.equal(await (await get("/", {}, "1")).text(), "shown: 1 star");
  const page = await get("/", {}, "1.2k");
  assert.equal(await page.text(), "shown: 1.2k stars");
  assert.equal(page.headers.get("ETag"), null);
  for (const answer of ["0", "invalid", null]) {
    assert.equal(await (await get("/", {}, answer)).text(), read("index.html"));
  }
});
