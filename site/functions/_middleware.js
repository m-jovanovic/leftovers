// Serves the Markdown version of a page to clients that prefer it.

const TWINS = {
  "/": "/index.md",
  "/about": "/about.md",
  "/privacy": "/privacy.md",
  "/contact": "/contact.md",
};

// The scripts as they are on main, so that a fix needs no deploy of the site.
const RAW = "https://raw.githubusercontent.com/m-jovanovic/leftovers/main";
const SCRIPTS = { "/install.sh": `${RAW}/install.sh`, "/install.ps1": `${RAW}/install.ps1` };

// Pages does not promise to apply _headers to what a Function returns, so these
// repeat public/_headers. Change both together.
const SECURITY_HEADERS = {
  "Content-Security-Policy":
    "default-src 'none'; style-src 'self'; script-src 'self' https://static.cloudflareinsights.com; img-src 'self'; font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "strict-origin-when-cross-origin",
  "Permissions-Policy": "camera=(), geolocation=(), microphone=(), payment=(), usb=()",
  "Cross-Origin-Opener-Policy": "same-origin",
  "Strict-Transport-Security": "max-age=31536000",
};

export async function onRequest({ request, env, next }) {
  // Previews keep their own address, below this one.
  const moved = new URL(request.url);
  if (moved.hostname === "leftovers-app.pages.dev") {
    moved.hostname = "getleftovers.dev";
    return finish(new Response(null, { status: 301, headers: { Location: moved.href } }));
  }

  if (request.method !== "GET" && request.method !== "HEAD") {
    return finish(await next());
  }

  const url = new URL(request.url);
  if (Object.hasOwn(SCRIPTS, url.pathname)) {
    return finish(new Response(null, { status: 302, headers: { Location: SCRIPTS[url.pathname] } }));
  }

  const markdown = prefersMarkdown(request.headers.get("Accept"));
  const twin = Object.hasOwn(TWINS, url.pathname) ? TWINS[url.pathname] : null;

  if (twin && markdown) {
    const page = await env.ASSETS.fetch(new Request(new URL(twin, url), request));
    return finish(page, { markdown: true, negotiated: true });
  }

  // The counts change while the file does not, so a page is always sent whole.
  const whole = new Headers(request.headers);
  if (twin) for (const name of ["If-None-Match", "If-Modified-Since"]) whole.delete(name);
  const [response, ...counts] = await Promise.all([
    next(new Request(request, { headers: whole })),
    twin ? count(STARS, 1) : "",
    twin ? count(DOWNLOADS, 100) : "",
  ]);
  // Pages serves 404.html at /404 with status 200.
  const missing = response.status === 404 || url.pathname === "/404";
  if (!missing) {
    const page = finish(response, { negotiated: twin !== null });
    const known = [".stars", ".downloads"].map((name, index) => [name, counts[index]]).filter(([, text]) => text);
    if (known.length === 0) return page;
    page.headers.delete("ETag");
    const rewriter = new HTMLRewriter();
    for (const [name, text] of known) {
      rewriter
        .on(name, { element: (element) => void element.removeAttribute("hidden") })
        .on(`${name} .count`, { element: (element) => void element.setInnerContent(text) });
    }
    return rewriter.transform(page);
  }

  if (!markdown) return finish(response, { status: 404, negotiated: true });
  // Without the client's headers, so that a conditional request gets a body.
  const page = await env.ASSETS.fetch(new Request(new URL("/404.md", url), { method: request.method }));
  return finish(page, { status: 404, markdown: true, negotiated: true });
}

// GitHub's own API turns away most requests from Cloudflare's shared addresses.
const STARS = "https://img.shields.io/github/stars/m-jovanovic/leftovers.json";
// Of every file of every release.
const DOWNLOADS = "https://img.shields.io/github/downloads/m-jovanovic/leftovers/total.json";

// Such as "12" or "1.2k". Empty when there are fewer than `least`, or when
// nobody answers.
async function count(address, least) {
  try {
    const response = await fetch(address, {
      cf: { cacheTtlByStatus: { "200-299": 3600, "300-599": 60 } },
      signal: AbortSignal.timeout(1000),
    });
    const { message } = await response.json();
    const [, number, unit] = /^([1-9][\d.]*)([kM]?)$/.exec(message) ?? [];
    return unit || Number(number) >= least ? message : "";
  } catch {
    return "";
  }
}

function finish(response, { status = response.status, markdown = false, negotiated = false } = {}) {
  const headers = new Headers(response.headers);
  for (const [name, value] of Object.entries(SECURITY_HEADERS)) headers.set(name, value);
  if (markdown) headers.set("Content-Type", "text/markdown; charset=utf-8");
  if (negotiated) addVary(headers, "Accept");
  return new Response(response.body, { status, headers });
}

function addVary(headers, name) {
  const present = (headers.get("Vary") ?? "").split(",").map((value) => value.trim().toLowerCase());
  if (!present.includes("*") && !present.includes(name.toLowerCase())) headers.append("Vary", name);
}

// Markdown has to be asked for by name: browsers and `*/*` get HTML. When both
// weigh the same, the one named first wins, and a name beats a wildcard.
export function prefersMarkdown(accept) {
  const ranges = parseAccept(accept ?? "");
  const find = (type) => ranges.find((range) => range.type === type);
  const markdown = find("text/markdown");
  if (!markdown || markdown.q === 0) return false;

  const named = find("text/html");
  const html = named ?? find("text/*") ?? find("*/*");
  if (!html || markdown.q !== html.q) return markdown.q > (html?.q ?? 0);
  return !named || markdown.position < named.position;
}

function parseAccept(accept) {
  return accept.split(",").map((part, position) => {
    const [type, ...parameters] = part.split(";").map((value) => value.trim().toLowerCase());
    const weight = parameters.find((parameter) => /^q\s*=/.test(parameter));
    const q = weight ? Number.parseFloat(weight.slice(weight.indexOf("=") + 1)) : 1;
    return { type, position, q: Number.isNaN(q) ? 0 : Math.min(Math.max(q, 0), 1) };
  });
}
