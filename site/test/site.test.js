import assert from "node:assert/strict";
import { createHash } from "node:crypto";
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

async function get(address, headers = {}, { stars = "0", downloads = "0" } = {}) {
  globalThis.fetch = async (url) => {
    const message = String(url).includes("/stars/") ? stars : downloads;
    if (message === null) throw new Error("offline");
    return Response.json({ message });
  };
  const asset = async (request) => serve(new URL(request.url).pathname);
  const request = new Request(new URL(address, SITE), { headers });
  return onRequest({ request, env: { ASSETS: { fetch: asset } }, next: async (inner) => asset(inner ?? request) });
}

// Stands in for the one from Cloudflare: says what the page would show.
globalThis.HTMLRewriter = class {
  shown = [];
  on(selector, { element }) {
    element({
      removeAttribute: (name) => this.shown.push(`${selector} without ${name}`),
      setInnerContent: (content) => this.shown.push(`${selector}: ${content}`),
    });
    return this;
  }
  transform(response) {
    return new Response(this.shown.join("\n"), response);
  }
};
const shows = (name, count) => `${name} without hidden\n${name} .count: ${count}`;

// Browsers keep the old file for hours, and a new page with old styles looks broken.
test("every page asks for the current stylesheet", () => {
  const version = createHash("sha256").update(read("style.css")).digest("hex").slice(0, 8);
  for (const name of [...Object.values(PAGES), "404"]) {
    const html = read(`${name}.html`);
    assert.ok(html.includes(`href="/style.css?v=${version}"`), `${name}.html needs /style.css?v=${version}`);
    for (const count of ["stars", "downloads"]) {
      assert.match(html, new RegExp(`<span class="stat ${count}" hidden><svg.*?</svg><span class="count"></span></span>`));
    }
  }
});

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

test("the install box works without its script, and loads the current one", () => {
  const html = read("index.html");
  const version = createHash("sha256").update(read("install.js")).digest("hex").slice(0, 8);
  assert.ok(html.includes(`src="/install.js?v=${version}"`), `index.html needs /install.js?v=${version}`);
  for (const command of [
    "curl -fsSL https://getleftovers.dev/install.sh | sh",
    "irm https://getleftovers.dev/install.ps1 | iex",
  ]) {
    assert.ok(html.includes(`<code>${command}</code>`), command);
    assert.ok(read("index.md").includes(command), command);
  }
});

test("the version is the one that the install scripts install", () => {
  const script = readFileSync(new URL("../../install.sh", import.meta.url), "utf8");
  const version = /^version=(.+)$/m.exec(script)[1];
  assert.ok(read("index.html").includes(`"softwareVersion": "${version}"`), `index.html needs ${version}`);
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
  assert.equal(await (await get("/", {}, { stars: "1" })).text(), shows(".stars", "1"));
  const page = await get("/", {}, { stars: "1.2k" });
  assert.equal(await page.text(), shows(".stars", "1.2k"));
  assert.equal(page.headers.get("ETag"), null);
  for (const stars of ["0", "invalid", null]) {
    assert.equal(await (await get("/", {}, { stars })).text(), read("index.html"));
  }
});

test("downloads show from 100, with or without stars", async () => {
  for (const downloads of ["100", "999", "1k", "1.2k", "12k", "1M"]) {
    assert.equal(await (await get("/", {}, { downloads })).text(), shows(".downloads", downloads));
  }
  for (const downloads of ["0", "9", "99", "invalid", null]) {
    assert.equal(await (await get("/", {}, { downloads })).text(), read("index.html"));
  }
  const both = await get("/about", {}, { stars: "7", downloads: "250" });
  assert.equal(await both.text(), `${shows(".stars", "7")}\n${shows(".downloads", "250")}`);
});

test("the install addresses lead to the scripts on main", async () => {
  for (const name of ["install.sh", "install.ps1"]) {
    const answer = await get(`/${name}`, { Accept: "*/*" });
    assert.equal(answer.status, 302);
    assert.equal(answer.headers.get("Location"), `https://raw.githubusercontent.com/m-jovanovic/leftovers/main/${name}`);
  }
});

test("the only outside script is the one that counts visits", async () => {
  const policy = (await get("/")).headers.get("Content-Security-Policy");
  assert.match(policy, /script-src 'self' https:\/\/static\.cloudflareinsights\.com;/);
  assert.match(policy, /connect-src 'self';/);
  assert.ok(read("_headers").includes(`Content-Security-Policy: ${policy}\n`));
});
