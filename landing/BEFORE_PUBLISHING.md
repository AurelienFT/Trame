# Before publishing the landing page

The page reproduces the design as it was drawn. Several things in it are
placeholders, point nowhere, or promise more than Trame does today. Go
through this list before the page goes online, and tick each item in the
pull request that fixes it. Line numbers refer to `index.html`.

## 1. Placeholders to fill in

- [ ] `[TEAM PRICE]` in the Team plan (line 357).
- [ ] `[USAGE PRICE]` in the Hosted runners plan (line 362).
- [ ] `© 2026 [YOUR COMPANY]` in the footer (line 386): company name, and
      the year at publication.

## 2. Links that go nowhere (`href="#"`)

- [ ] Header "Docs" (line 30) and footer "Docs" (line 388).
- [ ] "Read the docs" in the final section (line 376).
- [ ] "Get started free" in the final section (line 374): meant to open the
      app or the sign-up.
- [ ] Footer "GitHub" (line 389): the repository URL, once you want it
      public on the page.
- [ ] Footer "Changelog" (line 390).
- [ ] Footer "Privacy" (line 391): a privacy policy must exist before the
      page collects anything or goes public.

The header "Get started" and the hero "Get started free" scroll to the final
section (`#install`). They work, but check that this is still what you want
once a real sign-up exists.

## 3. Statements that contradict decisions already taken

These are the important ones. Each must be rewritten, or the decision
changed.

- [ ] **"Local core, optional team cloud"** (compare table, "Where it runs")
      and the **Local plan: "CLI, MCP server, local app and project memory.
      Open source, no account."** Decision 0004 says v1 is always online and
      the local store is not offered to users as a mode.
- [ ] **"Hosted runners: run agents in our cloud when your own machines are
      busy."** Decision 0004 says Trame never calls a model and does not
      start agents on the user's behalf, unless Anthropic approves it or an
      API-key mode is added. Remove the plan or decide how it would work.
- [ ] **"Bring your own agent subscription. Trame never resells tokens."**
      True to the constraint, but check the wording against Anthropic's
      terms: a third party may not offer claude.ai login for its product
      without approval.
- [ ] **"Works with Claude Code, Codex, Cursor, your own agent, or no agent
      at all"** (hero note) and **"Any agent, or by hand"** (compare table).
      The first slice integrates with Claude Code only. Work by hand is
      real. Other agents are not built or tested.

## 4. Statements the product does not back yet

- [ ] **`npx trame init`** (lines 47, 167, 375). The CLI is not published on
      npm. Today it runs with `cargo run -p trame-cli -- init`.
- [ ] **"Free and open source"** (hero note, Local plan). The repository has
      no licence file and the crates are marked `UNLICENSED`. Choose a
      licence first.
- [ ] **"Open the app"**, **"Start in the app"**, "local app". No app exists
      yet.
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
- [ ] **Product name.** "Trame" is a working name (CLAUDE.md). Confirm the
      name and check the trademark and the domain before publishing.
