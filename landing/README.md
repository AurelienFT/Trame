# Tramed landing page

A static page: `index.html` and `styles.css`. No build step, no framework, no
JavaScript, no tracking. It sits outside the Cargo workspace.

**Not ready to publish.** `BEFORE_PUBLISHING.md` lists everything to fix
first: placeholders, dead links, and statements the product does not back.

## View it locally

Open the file directly:

```sh
open landing/index.html        # macOS; use xdg-open on Linux
```

Or serve the folder:

```sh
python3 -m http.server 8000 --directory landing
# then open http://localhost:8000
```

Or see it where it lives, at `/` of the same site as the app
(`docs/local-deploy.md`):

```sh
docker compose up --build -d
# then open http://localhost:4001
```

"Sign in" leads to `/login`, which is the app: it only works there.

## Notes

- The only third-party request is the IBM Plex Sans and IBM Plex Mono web
  fonts, loaded from Google Fonts. Without network access the page falls back
  to system fonts.
- All motion is CSS. Every animated element carries `data-anim`, and
  `prefers-reduced-motion: reduce` switches them all off and leaves a
  readable resting state.
- The page is dark only, as designed.
- Links whose destination does not exist yet point at `#`.
- Bracketed text such as `[TEAM PRICE]` is a placeholder from the design,
  waiting for a real value.

## Hosting

At `tramed.app` the page is served by the machine that runs the app, at
`/` (`deploy/`, decisions 0008 and 0010).

It is also still deployed on its own to Cloudflare, as before the app had
an address. That copy can go once `tramed.app` is up:

`wrangler.jsonc` at the repository root deploys this folder to Cloudflare as
static files. Cloudflare's build runs `npx wrangler deploy` on `main` and
`npx wrangler preview` on other branches, which needs the `previews` block
in that file. `.assetsignore` keeps the
Markdown notes out of the site.

To see exactly what Cloudflare will serve:

```sh
npx wrangler dev        # http://localhost:8787
```
