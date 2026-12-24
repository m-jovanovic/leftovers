# Leftovers website

A static site for Cloudflare Pages. Run these in this folder:

- Preview: `npx wrangler pages dev`
- Test: `node --test`
- Deploy: `npx wrangler pages deploy`

The project was made with wrangler, so a push does not deploy it. Run the deploy command after a change.

The address `getleftovers.dev` is written into the pages, `sitemap.xml`, `robots.txt` and `llms.txt`. Replace it everywhere if the site moves. A page and its `.md` twin say the same, so change them together.

`public/d21d43e94bdf041da53c3250cb4aa027.txt` proves to [IndexNow](https://www.indexnow.org) that the site may report changed pages to search engines. It is meant to be public.

After a change to `style.css` or `install.js`, put the new version in every page. The test says which one.
