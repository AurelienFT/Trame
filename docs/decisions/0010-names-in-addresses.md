# 0010. Names in addresses

- Status: **Accepted** for what Aurélien said on 2026-12-03; the rest is
  under "To confirm".
- Date: 2026-12-03
- Scope: what the address of an organisation and of a project is, and
  which names can be taken.
- Tramed intent: 2

## Context

Today the app is the whole site and a project's address holds its number:
`/projects/7`. Aurélien wants what Linear does: the landing page at
`tramed.app`, and a project at `tramed.app/<organisation>/<project>`, by
name.

## Answered by Aurélien (2026-12-03)

1. The landing page is at `tramed.app`; a project is at
   `tramed.app/<organisation>/<project>`.
2. **An organisation's name must be available**: no two organisations
   share one, since it is the first word of the address. Renaming one
   needs the new name to be free.
3. **A project can be called anything**: it comes after its organisation,
   so its name only has to be its own there.

## Decision

**The address is worked out from the name.** Lower case, letters and
digits, one hyphen where anything else was: "Café du Coin" is
`cafe-du-coin`. There is no second field to fill in.

**Two names that read the same in an address are the same name.** "Acme
Inc" and "acme-inc" cannot both be organisations. The name itself is kept
as typed, for showing.

**A name is refused when**:

- it is taken: by another organisation, or by another project of the same
  organisation (`name_taken`, 409);
- nothing of it can go in an address, or its address is longer than 40
  characters (`name_unusable`, 422);
- its address is a word the site keeps (`name_unusable`). For an
  organisation: the API (`v1`), the app's files (`assets`), its pages
  (`login`, `sample`, `settings`…) and some kept for later (`docs`,
  `pricing`…). For a project: the pages of an organisation (`people`,
  `settings`, `new`, `projects`). The lists are in
  `tramed_api::address`. A file of the site always has a dot, which no
  address has.

**The server finds what an address leads to**:
`GET /v1/addresses/<organisation>` and
`GET /v1/addresses/<organisation>/<project>`. Only a member of the
organisation gets an answer. Anyone else gets the same "nothing here" as
for an address that does not exist. Everything else in the API still uses
numbers: a number never changes, a name can.

**Organisations and projects that exist already get an address** when the
database is brought up to date. Where the name gives none that can be
used, or one already taken, the row's number is added (`cafe-du-coin-2`).

## In three pull requests

| # | What | Shows that |
| --- | --- | --- |
| a | This record; addresses on the server: the rule, the refusals, the two routes, the schema | A name is taken once; an address leads to one place |
| b | The app: its pages under `/<organisation>/<project>`, sign-in at `/login`, the sample at `/sample` | A link to a project reads like its name |
| c | One site: the landing page at `/`, the app everywhere else, locally and in production | `tramed.app` is the landing page and `tramed.app/acme/web` a project |

Pull request b, as built:

- `/login` signs in and lists the person's projects. `/` shows the same
  page until the landing page takes that address (pull request c).
- `/<organisation>` is the organisation's page: its people.
- `/<organisation>/<project>` and under it: `/intents/3`, `/new-intent`,
  `/runs`, `/triage`.
- `/sample` leads to `/sample/project`, the sample project. No
  organisation can be called `sample`.
- An address the old way (`/projects/7`) is no longer read: it says
  "nothing is at this address".
- Under a name being typed, the app shows the address it will have, or
  why it cannot be used. Whether it is free, only the server says.
- Opening a project asks the server twice: what the address leads to,
  then the project.

Pull request c, as built:

- One nginx answers for the whole site. `/` is the landing page. Any other
  address is, in this order: a file of the app, a file of the landing page
  (`styles.css`), a page of the app.
- The landing page is not in the app's image: the `landing/` folder is
  given to the container, locally and in production. A change to it needs
  no rebuild.
- The landing page has a "Sign in" link to `/login`. It does not know
  whether the person is signed in: `/login` then shows their projects.
- Locally the landing page no longer has a port of its own.
- It is still deployed to Cloudflare on its own (`wrangler.jsonc`). That
  is Aurélien's to remove.

Renaming an organisation or a project comes after, with its page. The
schema is ready for it: a project's name is no longer in the append-only
`projects` table.

## To confirm

1. **The address comes from the name; it cannot be chosen apart from it.**
   One thing to type, and the address never says something else than the
   name. Linear lets you choose the two apart.
2. **After a rename, the old address is free again** and links to it stop
   working. Keeping old addresses alive means remembering them for ever,
   and deciding who may take a name that was once someone else's. To
   decide with the rename.
3. **Accents are dropped** (é is `e`); a name in a script with no Latin
   letters has no address and is refused. To extend when someone needs it.
4. **The list of kept words** is a guess at the pages to come. A word
   added later could already be an organisation's name.
5. **Nobody is told a name is taken by whom.** Only that it is.
6. **A person who signs in at `tramed.app` sees the landing page**, with a
   way into the app, as on Linear. For pull request c.

## Alternatives considered

### Keep numbers in addresses

- For: nothing to keep unique; a rename breaks no link.
- Against: an address that says nothing. Not what Aurélien wants.
- Verdict: rejected.

### An address chosen apart from the name

- For: a short address for a long name.
- Against: two things to keep in step, and to explain.
- Verdict: not now; see "To confirm" 1.

### The app under its own name (`app.tramed.app`)

- For: the landing page and the app stay two sites; no kept words.
- Against: not the address Aurélien wants.
- Verdict: rejected.
