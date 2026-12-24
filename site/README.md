# Leftovers website

A static site for Cloudflare Pages. Run these in this folder:

- Preview: `npx wrangler pages dev`
- Deploy: `npx wrangler pages deploy`

Dashboard settings: root directory `site`, no build command, build output directory `public`, build watch path `site/*`.

The address `leftovers-app.pages.dev` is written into the pages, `sitemap.xml`, `robots.txt` and `llms.txt`. Replace it everywhere if the site moves. A page and its `.md` twin say the same, so change them together.
