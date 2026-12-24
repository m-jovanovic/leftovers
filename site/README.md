# Leftovers website

A static site for Cloudflare Pages. Run these in this folder:

- Preview: `npx wrangler pages dev`
- Deploy: `npx wrangler pages deploy`

The project was made with wrangler, so a push does not deploy it. Run the deploy command after a change.

The address `leftovers-app.pages.dev` is written into the pages, `sitemap.xml`, `robots.txt` and `llms.txt`. Replace it everywhere if the site moves. A page and its `.md` twin say the same, so change them together.
