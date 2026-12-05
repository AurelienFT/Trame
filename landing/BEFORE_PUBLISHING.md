# Before publishing the landing page

The page reproduces the design as it was drawn. Several things in it are
placeholders, point nowhere, or promise more than Tramed does today. Go
through this list before the page goes online, and tick each item in the
pull request that fixes it. Line numbers refer to `index.html`.

## 1. Placeholders to fill in

- [ ] `[TEAM PRICE]` in the Team plan (line 357).
- [ ] `© 2026 [YOUR COMPANY]` in the footer (line 381): company name, and
      the year at publication.

## 2. Links that go nowhere (`href="#"`)

- [ ] Header "Docs" (line 30) and footer "Docs" (line 383).
- [ ] "Read the docs" in the final section (line 371).
- [ ] "Get started free" in the final section (line 369): meant to open the
      app or the sign-up.
- [ ] Footer "GitHub" (line 384): the repository URL, once you want it
      public on the page.
- [ ] Footer "Changelog" (line 385).
- [ ] Footer "Privacy" (line 386): a privacy policy must exist before the
      page collects anything or goes public.

The header "Get started" and the hero "Get started free" scroll to the final
section (`#install`). They work, but check that this is still what you want
once a real sign-up exists.

## 3. Statements that contradicted decisions already taken

Two of these were rewritten to follow decisions 0004 and 0005. Check the
new wording, and the pricing choice it implies.

- [x] **Local mode without an account.** The compare table now says
      "Online, with hooks in your repo". The free plan is now "Solo": the
      app, agent hooks and project memory, for one person. The final
      section says setup happens once in the terminal and the rest in the
      app.
- [ ] **The free Solo plan is an assumption.** The page kept "Free on your
      own" and moved the free plan online. Confirm that a free plan for one
      person exists, or change the heading and the plan.
- [x] **Hosted runners.** The plan was removed: Tramed never calls a model
      and does not start agents on the user's behalf.
- [ ] **"Bring your own agent subscription. Tramed never resells tokens."**
      True to the constraint, but check the wording against Anthropic's
      terms: a third party may not offer claude.ai login for its product
      without approval.

## 4. Statements the product does not back yet

- [ ] **`npx tramed init`** (lines 47, 167, 370). The package and the workflow that
      publishes it exist (decision 0012), but no version is on npm until the
      first release: `docs/release.md`. Until then it runs with
      `cargo run -p tramed-cli -- init`.
- [ ] **"Works with Claude Code, Codex, Cursor, your own agent, or no agent
      at all"** (hero note), **"Any agent, or none"** (feature card), **"Any
      agent, or by hand"** (compare table) and the illustrations that show
      Codex. Several agents is the goal (decision 0005). Today only Claude
      Code is integrated; work by hand is real. Other agents are not built
      or tested.
- [ ] **"Free and open source"** (hero note, Solo plan). The repository has
      no licence file and the crates are marked `UNLICENSED`. Choose a
      licence first.
- [ ] **"Follow everything in the app"**, "the app" in the Solo plan. No
      app is connected to real data yet.
- [ ] **Team plan: "Sync, roles, autonomy rules, shared memory and stats per
      agent."** None of it is built. Autonomy rules are designed (decision
      0002) but not enforced.
- [ ] **Features and "How it works" sections.** Read each claim against what
      is merged. In particular anything about production signals, proposed
      fixes from several sources, deliveries and deploys: these are outside
      the first slice.
- [ ] **The illustrations** (terminal card, signal card, proof card, hero
      threads) show commands, outputs and verdicts. Check that each command
      exists and prints what is shown.

## 5. The comparison table

- [ ] Fact-check every cell about Linear, agent runners and Beads against
      their current public documentation. The design carried the note
      "check every cell before publishing"; it was removed from the page and
      is recorded here instead.
- [ ] Update the footnote date ("November 2026") to the date of the check.
- [ ] Decide whether naming competitors is wanted at all.

## 6. Technical and legal

- [ ] **Fonts.** IBM Plex Sans and Mono load from Google Fonts, the page's
      only third-party request. This sends each visitor's IP address to
      Google. Self-host the fonts, or say so in the privacy policy.
- [ ] **Hosting and domain.** Cloudflare deploys the page from
      `wrangler.jsonc` on every push to `main`, at a `workers.dev` address.
      Choose the real domain and attach it. Until this list is done, treat
      that address as public: anyone with the link can read the page.
- [ ] **Page metadata.** Title and description are set. Add a social
      preview image and Open Graph tags, a canonical URL, and a real favicon
      file if the inline one is not enough.
- [ ] **Browsers.** Only checked in headless Chrome. Check Safari, Firefox
      and a real phone, and watch the four animations play.
- [ ] **Accessibility.** No screen-reader or keyboard check was done. Only
      "Read the docs" has a hover style; nav links and buttons have none,
      and focus styles were not reviewed.
- [ ] **Legal notices.** Company details and any notice required where the
      company is registered.
- [ ] **Product name.** The name is Tramed and the domain `tramed.app`,
      chosen on 2026-12-03 (it was Trame before). The trademark is not
      checked.
