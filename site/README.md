# Leftovers website

A static site for Cloudflare Pages. Run these in this folder:

- Preview: `npx wrangler pages dev`
- Test: `node --test`

A push to `main` that changes this folder deploys it, once the tests pass: see [site.yml](../.github/workflows/site.yml). That needs the repository secrets `CLOUDFLARE_API_TOKEN`, which may only edit Cloudflare Pages, and `CLOUDFLARE_ACCOUNT_ID`. Without them it only tests. To deploy by hand, run `npx wrangler pages deploy --branch main`.

After a release, change `softwareVersion` in `public/index.html` in the same commit as `install.sh`. A test compares them.

The address `getleftovers.dev` is written into the pages, `sitemap.xml`, `robots.txt` and `llms.txt`. Replace it everywhere if the site moves. A page and its `.md` twin say the same, so change them together.

`public/d21d43e94bdf041da53c3250cb4aa027.txt` proves to [IndexNow](https://www.indexnow.org) that the site may report changed pages to search engines. It is meant to be public.

After a change to `style.css` or `install.js`, put the new version in every page. The test says which one.
