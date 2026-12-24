// Serves the Markdown version of a page to clients that prefer it.

const TWINS = {
  "/": "/index.md",
  "/about": "/about.md",
  "/privacy": "/privacy.md",
  "/contact": "/contact.md",
};

// Pages does not promise to apply _headers to what a Function returns, so these
// repeat public/_headers. Change both together.
const SECURITY_HEADERS = {
  "Content-Security-Policy":
    "default-src 'none'; style-src 'self'; img-src 'self'; font-src 'self'; media-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
  "X-Content-Type-Options": "nosniff",
  "Referrer-Policy": "strict-origin-when-cross-origin",
  "Permissions-Policy": "camera=(), geolocation=(), microphone=(), payment=(), usb=()",
  "Cross-Origin-Opener-Policy": "same-origin",
  "Strict-Transport-Security": "max-age=31536000",
};

export async function onRequest({ request, env, next }) {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return finish(await next());
  }

  const url = new URL(request.url);
  const markdown = prefersMarkdown(request.headers.get("Accept"));
  const twin = Object.hasOwn(TWINS, url.pathname) ? TWINS[url.pathname] : null;

  if (twin && markdown) {
    const page = await env.ASSETS.fetch(new Request(new URL(twin, url), request));
    return finish(page, { markdown: true, negotiated: true });
  }

  if (url.pathname.startsWith("/video/")) return video(request, await next());

  const response = await next();
  // Pages serves 404.html at /404 with status 200.
  const missing = response.status === 404 || url.pathname === "/404";
  if (!missing) return finish(response, { negotiated: twin !== null });

  if (!markdown) return finish(response, { status: 404, negotiated: true });
  // Without the client's headers, so that a conditional request gets a body.
  const page = await env.ASSETS.fetch(new Request(new URL("/404.md", url), { method: request.method }));
  return finish(page, { status: 404, markdown: true, negotiated: true });
}

// Pages ignores Range, and Safari does not play a video without it.
async function video(request, response) {
  const wanted = /^bytes=(\d*)-(\d*)$/.exec(request.headers.get("Range") ?? "");
  if (response.status !== 200 || !response.headers.get("Content-Type")?.startsWith("video/")) {
    return finish(response);
  }
  const headers = new Headers(response.headers);
  headers.set("Accept-Ranges", "bytes");
  if (request.method !== "GET" || !wanted || (!wanted[1] && !wanted[2])) {
    return finish(new Response(response.body, { headers }));
  }

  const file = await response.arrayBuffer();
  const size = file.byteLength;
  // "bytes=-500" means the last 500.
  const start = wanted[1] ? Number(wanted[1]) : Math.max(size - Number(wanted[2]), 0);
  const end = wanted[1] && wanted[2] ? Math.min(Number(wanted[2]), size - 1) : size - 1;
  if (start > end) {
    return finish(new Response(null, { status: 416, headers: { "Content-Range": `bytes */${size}` } }));
  }
  headers.set("Content-Range", `bytes ${start}-${end}/${size}`);
  headers.set("Content-Length", String(end - start + 1));
  return finish(new Response(file.slice(start, end + 1), { status: 206, headers }));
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
