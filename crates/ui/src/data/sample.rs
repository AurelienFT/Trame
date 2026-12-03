//! An in-memory sample project, the one the mockups show.
//!
//! Every object goes through its `tramed-core` constructor, so the rules of
//! the domain hold here as they would on a server: only a person approves an
//! intent, the host grants proof levels, a reproduction comes from someone
//! other than the author.

use tramed_core::{
    Actor, CommitSha, CriterionId, Decision, DecisionId, Error, Evidence, Intent, IntentId,
    IntentKind, Level, Moment, Plan, PlanId, Proof, ProofId, ProofProposal, RepoPath, Run, RunId,
    Signal, SignalId, Step, StepId, Verdict,
};

use super::{
    Activity, Assumption, Channel, ClientError, DecisionEntry, Delivery, IntentEntry, Origin,
    Project, ProjectClient, Proposal, ProposalKind, RunEntry, RunState, SignalEntry, Snapshot,
    Zone,
};

/// The commit every sample proof is tied to.
const HEAD: &str = "a41f9c2e5b7d4c1f8a9e0b3d6c2f7a1e4d8b5c90";

/// When every sample proof was recorded. A fixed day: sample data does not
/// change with the clock.
const SAMPLE_DAY: Moment = Moment::from_unix_seconds(1_800_000_000);

/// Serves the sample project. Makes no network call.
#[derive(Debug, Clone, Copy, Default)]
pub struct SampleClient;

impl ProjectClient for SampleClient {
    fn snapshot(&self) -> Result<Snapshot, ClientError> {
        Ok(build()?)
    }
}

/// The people, agents and tools of the sample project.
struct Cast {
    maya: Actor,
    claude: Actor,
    codex: Actor,
    cursor: Actor,
    sentry: Actor,
    app_review: Actor,
    audit: Actor,
}

impl Cast {
    fn new() -> Result<Self, Error> {
        Ok(Self {
            maya: Actor::person("Maya")?,
            claude: Actor::agent("Claude Code")?,
            codex: Actor::agent("Codex")?,
            cursor: Actor::agent("Cursor")?,
            sentry: Actor::integration("Sentry")?,
            app_review: Actor::integration("App review")?,
            audit: Actor::integration("External audit")?,
        })
    }
}

/// Hands out identifiers the way a store would, and collects the objects
/// that are not owned by an intent.
struct Builder {
    head: CommitSha,
    next_id: u64,
    proofs: Vec<Proof>,
    runs: Vec<RunEntry>,
    assumptions: Vec<Assumption>,
    signals: Vec<SignalEntry>,
    proposals: Vec<Proposal>,
}

impl Builder {
    fn id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// Proposes an intent with its criteria. Returns it with the criteria
    /// identifiers, in order.
    fn intent(
        &mut self,
        kind: IntentKind,
        title: &str,
        reason: &str,
        by: &Actor,
        criteria: &[&str],
    ) -> Result<(Intent, Vec<CriterionId>), Error> {
        let mut intent =
            Intent::propose(IntentId::new(self.id()), kind, title, reason, by.clone())?;
        let mut ids = Vec::with_capacity(criteria.len());
        for statement in criteria {
            let id = CriterionId::new(self.id());
            intent.propose_criterion(id, *statement, by.clone())?;
            ids.push(id);
        }
        Ok((intent, ids))
    }

    /// A plan whose steps each depend on the positions given.
    fn plan(
        &mut self,
        intent: &Intent,
        author: &Actor,
        steps: &[(&str, &[usize])],
    ) -> Result<(Plan, Vec<StepId>), Error> {
        let ids: Vec<StepId> = steps.iter().map(|_| StepId::new(self.id())).collect();
        let mut built = Vec::with_capacity(steps.len());
        for (index, (title, depends_on)) in steps.iter().enumerate() {
            let dependencies = depends_on.iter().filter_map(|at| ids.get(*at).copied());
            if let Some(id) = ids.get(index) {
                built.push(Step::new(*id, *title, dependencies)?);
            }
        }
        let plan = Plan::new(PlanId::new(self.id()), intent.id(), author.clone(), built)?;
        Ok((plan, ids))
    }

    /// The host accepts a proof at the head commit.
    fn proof(
        &mut self,
        kind: IntentKind,
        criterion: CriterionId,
        verdict: Verdict,
        evidence: Evidence,
        author: &Actor,
    ) -> Result<(), Error> {
        let proposal = ProofProposal {
            criterion,
            commit: self.head.clone(),
            verdict,
            claimed_level: evidence.supports(),
            evidence,
            covers: Vec::new(),
            author: author.clone(),
        };
        let id = ProofId::new(self.id());
        self.proofs
            .push(Proof::accept(id, proposal, kind, SAMPLE_DAY)?);
        Ok(())
    }

    /// Someone other than its author reproduces the last accepted proof.
    fn reproduced(&mut self, kind: IntentKind, report: &str, by: &Actor) -> Result<(), Error> {
        let evidence = Evidence::Reproduction {
            report: report.to_owned(),
        };
        match self.proofs.last_mut() {
            Some(proof) => proof.raise(evidence, by, kind),
            None => Ok(()),
        }
    }

    /// Records a run on a step of an intent's plan.
    #[allow(clippy::too_many_arguments)]
    fn run(
        &mut self,
        author: &Actor,
        intent: &Intent,
        step: StepId,
        branch: &str,
        state: RunState,
        minutes: Option<u32>,
        cost_cents: Option<u32>,
        serves: Option<CriterionId>,
    ) -> Result<(), Error> {
        let run = Run::start(RunId::new(self.id()), author.clone())
            .for_work(intent.id(), Some(step))
            .on_branch(branch)?;
        self.runs.push(RunEntry {
            run,
            title: None,
            state,
            minutes,
            cost_cents,
            serves,
            from_signal: None,
            now: None,
            activity: Some(Vec::new()),
        });
        Ok(())
    }

    /// Adds what the last run says it is doing and what it did.
    fn narrate(&mut self, now: &str, activity: &[(&str, &str)]) {
        if let Some(run) = self.runs.last_mut() {
            run.now = Some(now.to_owned());
            run.activity = Some(
                activity
                    .iter()
                    .map(|(at, text)| Activity {
                        at: (*at).to_owned(),
                        text: (*text).to_owned(),
                    })
                    .collect(),
            );
        }
    }

    fn signal(
        &mut self,
        summary: &str,
        source: &Actor,
        channel: Channel,
        detail: Option<&str>,
    ) -> Result<SignalId, Error> {
        let id = SignalId::new(self.id());
        self.signals.push(SignalEntry {
            signal: Signal::file(id, summary, source.clone())?,
            channel: Some(channel),
            detail: detail.map(str::to_owned),
        });
        Ok(id)
    }

    fn proposal(&mut self, kind: ProposalKind, title: &str, signals: Vec<SignalId>) {
        self.proposals.push(Proposal {
            kind,
            title: title.to_owned(),
            summary: String::new(),
            signals,
            criteria: Vec::new(),
            zone: None,
            dismissed_before: 0,
        });
    }

    /// Completes the last proposal.
    fn describe(&mut self, summary: &str, criteria: &[&str], zone: Option<Zone>, dismissed: u32) {
        if let Some(proposal) = self.proposals.last_mut() {
            proposal.summary = summary.to_owned();
            proposal.criteria = criteria.iter().map(|c| (*c).to_owned()).collect();
            proposal.zone = zone;
            proposal.dismissed_before = dismissed;
        }
    }
}

fn zone(path: &str) -> Result<Zone, Error> {
    Ok(Zone {
        path: RepoPath::parse(path)?,
        min_level: Level::T2,
        person_check: true,
    })
}

fn test(name: &str) -> Evidence {
    Evidence::Test {
        name: name.to_owned(),
    }
}

fn citation(location: &str, explanation: &str) -> Evidence {
    Evidence::CodeCitation {
        location: location.to_owned(),
        explanation: explanation.to_owned(),
    }
}

/// Builds the sample project.
pub fn build() -> Result<Snapshot, Error> {
    let cast = Cast::new()?;
    let mut b = Builder {
        head: CommitSha::parse(HEAD)?,
        next_id: 0,
        proofs: Vec::new(),
        runs: Vec::new(),
        assumptions: Vec::new(),
        signals: Vec::new(),
        proposals: Vec::new(),
    };
    let mut decisions = Vec::new();

    let guest = guest_checkout(&mut b, &cast)?;
    let coupons = coupon_fix(&mut b, &cast)?;
    let rate_limit = rate_limit(&mut b, &cast)?;
    let autocomplete = autocomplete(&mut b, &cast)?;
    let emails = order_emails(&mut b, &cast)?;

    decisions.push(DecisionEntry {
        decision: Decision::record(
            DecisionId::new(b.id()),
            "Guest payment form",
            "Reuse the existing card component instead of a guest-only form.",
            "One place to keep payment validation.",
            cast.claude.clone(),
        )?,
        intent: Some(guest.intent.id()),
        in_memory: false,
    });
    decisions.push(DecisionEntry {
        decision: Decision::record(
            DecisionId::new(b.id()),
            "Guest orders and accounts",
            "Guest orders keep the email only, no account row.",
            "An account nobody asked for is data we would have to protect.",
            cast.maya.clone(),
        )?,
        intent: Some(guest.intent.id()),
        in_memory: true,
    });
    decisions.push(DecisionEntry {
        decision: Decision::record(
            DecisionId::new(b.id()),
            "Coupon stacking",
            "Coupons stack additively, capped at 100%.",
            "It is what the checkout page already tells customers.",
            cast.claude.clone(),
        )?,
        intent: Some(coupons.intent.id()),
        in_memory: false,
    });

    signals_and_proposals(&mut b, &cast)?;

    Ok(Snapshot {
        project: Project {
            name: "storefront".to_owned(),
            agents_connected: 3,
            // The sample's dates are made up: no reminder is drawn from them.
            play_again_after_days: None,
        },
        intents: vec![guest, coupons, rate_limit, autocomplete, emails],
        proofs: b.proofs,
        runs: b.runs,
        decisions,
        assumptions: Some(b.assumptions),
        signals: b.signals,
        proposals: Some(b.proposals),
    })
}

fn guest_checkout(b: &mut Builder, cast: &Cast) -> Result<IntentEntry, Error> {
    let kind = IntentKind::Feature;
    let (mut intent, c) = b.intent(
        kind,
        "Guests can check out without an account",
        "Shoppers drop out at the sign-up form. Let people pay with only an email, and find \
         their order again from a link.",
        &cast.maya,
        &[
            "A guest can pay by card and gets a confirmation",
            "No account row is created for a guest order",
            "A guest order can be opened from an email link",
            "Signed-in customers keep their existing checkout",
        ],
    )?;
    intent.approve(&cast.maya)?;
    let (plan, s) = b.plan(
        &intent,
        &cast.claude,
        &[
            ("Allow orders without an account in the data model", &[]),
            ("Guest order endpoint", &[0]),
            ("Guest payment form", &[1]),
            ("Order lookup by email link", &[1]),
            ("Confirmation email", &[2]),
        ],
    )?;
    if let [pay, no_account, email_link, signed_in] = c[..] {
        b.proof(
            kind,
            pay,
            Verdict::Owed,
            citation(
                "src/checkout/payment.ts:12-60",
                "The card form posts to the guest order endpoint and renders the confirmation.",
            ),
            &cast.claude,
        )?;
        b.proof(
            kind,
            no_account,
            Verdict::Established,
            citation(
                "src/checkout/guest.ts:41-78",
                "Guest orders are written by `createGuestOrder`, which never calls \
                 `createAccount`.",
            ),
            &cast.claude,
        )?;
        b.proof(
            kind,
            no_account,
            Verdict::Established,
            citation(
                "db/migrations/0042_orders_account_optional.sql",
                "The orders table accepts an empty account reference.",
            ),
            &cast.claude,
        )?;
        b.assumptions.push(Assumption {
            criterion: no_account,
            statement: "The payment provider's webhooks are trusted.".to_owned(),
            declared_by: cast.maya.clone(),
        });
        b.proof(
            kind,
            no_account,
            Verdict::Established,
            test("guest-order-no-account"),
            &cast.claude,
        )?;
        b.reproduced(
            kind,
            "A guest order placed on the preview created 0 account rows",
            &cast.codex,
        )?;
        b.proof(
            kind,
            email_link,
            Verdict::Invalid,
            citation(
                "src/orders/lookup.ts:8-31",
                "The argument does not cover addresses with a plus sign",
            ),
            &cast.codex,
        )?;
        b.proof(
            kind,
            signed_in,
            Verdict::Established,
            test("checkout-e2e"),
            &cast.claude,
        )?;
        if let [model, endpoint, form, lookup, confirmation] = s[..] {
            b.run(
                &cast.maya,
                &intent,
                model,
                "guest-checkout-1",
                RunState::Finished,
                Some(35),
                None,
                Some(no_account),
            )?;
            b.run(
                &cast.claude,
                &intent,
                endpoint,
                "guest-checkout-2",
                RunState::Finished,
                Some(22),
                Some(131),
                Some(no_account),
            )?;
            b.run(
                &cast.claude,
                &intent,
                form,
                "guest-checkout-3",
                RunState::Running,
                Some(14),
                Some(84),
                Some(pay),
            )?;
            b.narrate(
                "Writing validation tests for the card form",
                &[
                    (
                        "14:02",
                        "Loaded project memory: \"Guest orders keep the email only\"",
                    ),
                    ("14:05", "Created the branch and a worktree"),
                    ("14:11", "Edited 4 files in `src/checkout/`"),
                    (
                        "14:14",
                        "Filed a signal: the lookup link is built by concatenation",
                    ),
                    ("14:16", "Started the test suite"),
                ],
            );
            b.run(
                &cast.codex,
                &intent,
                lookup,
                "guest-checkout-4",
                RunState::Paused {
                    question: "Should order links expire after 24 hours or 7 days?".to_owned(),
                    options: vec!["24 hours".to_owned(), "7 days".to_owned()],
                },
                Some(6),
                Some(21),
                Some(email_link),
            )?;
            b.run(
                &cast.cursor,
                &intent,
                confirmation,
                "guest-checkout-5",
                RunState::Queued {
                    behind: form,
                    over: Some(RepoPath::parse("src/checkout/payment.ts")?),
                },
                None,
                None,
                Some(pay),
            )?;
        }
    }
    Ok(IntentEntry {
        intent,
        origin: Some(Origin::Signals(3)),
        plan: Some(plan),
        zone: Some(zone("checkout/")?),
        delivery: None,
    })
}

fn coupon_fix(b: &mut Builder, cast: &Cast) -> Result<IntentEntry, Error> {
    let kind = IntentKind::Fix;
    let (mut intent, c) = b.intent(
        kind,
        "Cart total is wrong with stacked coupons",
        "Customers who stack two coupons are charged the wrong total.",
        &cast.claude,
        &[
            "The failing production request is reproduced",
            "Stacked coupons add up, capped at 100%",
            "Totals with a single coupon are unchanged",
        ],
    )?;
    intent.approve(&cast.maya)?;
    let (plan, s) = b.plan(
        &intent,
        &cast.claude,
        &[
            ("Reproduce the wrong total", &[]),
            ("Fix coupon stacking", &[0]),
        ],
    )?;
    if let [reproduced, stacked, single] = c[..] {
        b.proof(
            kind,
            reproduced,
            Verdict::Established,
            test("cart-total-stacked-coupons-repro"),
            &cast.claude,
        )?;
        b.proof(
            kind,
            stacked,
            Verdict::Established,
            Evidence::FixConfirmed {
                failing_test: "cart-total-stacked-coupons-repro".to_owned(),
            },
            &cast.claude,
        )?;
        b.proof(
            kind,
            single,
            Verdict::Established,
            test("cart-total-single-coupon"),
            &cast.claude,
        )?;
        b.reproduced(
            kind,
            "Totals for 40 single-coupon carts match production",
            &cast.codex,
        )?;
        if let [repro, fix] = s[..] {
            b.run(
                &cast.claude,
                &intent,
                repro,
                "coupon-fix-1",
                RunState::Finished,
                Some(8),
                Some(40),
                Some(reproduced),
            )?;
            b.run(
                &cast.claude,
                &intent,
                fix,
                "coupon-fix-2",
                RunState::Finished,
                Some(19),
                Some(97),
                Some(stacked),
            )?;
        }
    }
    Ok(IntentEntry {
        intent,
        origin: Some(Origin::ProductionError),
        plan: Some(plan),
        zone: Some(zone("cart/")?),
        delivery: None,
    })
}

fn rate_limit(b: &mut Builder, cast: &Cast) -> Result<IntentEntry, Error> {
    let kind = IntentKind::Feature;
    let (mut intent, c) = b.intent(
        kind,
        "Rate-limit the login endpoint",
        "Password guessing against the login endpoint is not slowed down at all.",
        &cast.maya,
        &[
            "Repeated failed logins from one address are refused",
            "The limit cannot be bypassed with a forwarded header",
        ],
    )?;
    intent.approve(&cast.maya)?;
    let (plan, s) = b.plan(
        &intent,
        &cast.maya,
        &[
            ("Add the rate limiter", &[]),
            ("Close the forwarded-header bypass", &[0]),
        ],
    )?;
    if let [refused, no_bypass] = c[..] {
        b.proof(
            kind,
            refused,
            Verdict::Established,
            test("login-rate-limit"),
            &cast.claude,
        )?;
        b.proof(
            kind,
            no_bypass,
            Verdict::Established,
            test("login-rate-limit-forwarded-header"),
            &cast.claude,
        )?;
        b.proof(
            kind,
            no_bypass,
            Verdict::Broken,
            test("login-rate-limit-forwarded-header"),
            &cast.codex,
        )?;
        if let [limiter, bypass] = s[..] {
            b.run(
                &cast.claude,
                &intent,
                limiter,
                "ratelimit",
                RunState::Finished,
                Some(17),
                Some(66),
                Some(refused),
            )?;
            b.run(
                &cast.claude,
                &intent,
                bypass,
                "ratelimit-fix-a",
                RunState::Finished,
                Some(9),
                Some(52),
                Some(no_bypass),
            )?;
            b.run(
                &cast.codex,
                &intent,
                bypass,
                "ratelimit-fix-b",
                RunState::Stopped { failing_tests: 2 },
                Some(11),
                Some(37),
                Some(no_bypass),
            )?;
        }
    }
    Ok(IntentEntry {
        intent,
        origin: Some(Origin::Written),
        plan: Some(plan),
        zone: None,
        delivery: None,
    })
}

fn autocomplete(b: &mut Builder, cast: &Cast) -> Result<IntentEntry, Error> {
    let (intent, _) = b.intent(
        IntentKind::Feature,
        "Autocomplete saved addresses at checkout",
        "Returning customers retype an address the shop already knows.",
        &cast.cursor,
        &[
            "A signed-in customer sees their saved addresses while typing",
            "Picking a suggestion fills every address field",
        ],
    )?;
    let (plan, _) = b.plan(
        &intent,
        &cast.cursor,
        &[
            ("Address search endpoint", &[]),
            ("Suggestion list in the address form", &[0]),
            ("Fill the form from a suggestion", &[1]),
            ("Keyboard navigation in the list", &[1]),
        ],
    )?;
    Ok(IntentEntry {
        intent,
        origin: Some(Origin::DuringRun),
        plan: Some(plan),
        zone: Some(zone("checkout/")?),
        delivery: None,
    })
}

fn order_emails(b: &mut Builder, cast: &Cast) -> Result<IntentEntry, Error> {
    let kind = IntentKind::Chore;
    let (mut intent, c) = b.intent(
        kind,
        "Move order emails to the new templates",
        "The old templates are the last users of the legacy mailer.",
        &cast.maya,
        &["Every order email renders from the new templates"],
    )?;
    intent.approve(&cast.maya)?;
    let (plan, s) = b.plan(&intent, &cast.maya, &[("Port the order emails", &[])])?;
    if let ([rendered], [port]) = (&c[..], &s[..]) {
        b.proof(
            kind,
            *rendered,
            Verdict::Established,
            test("order-email-snapshots"),
            &cast.maya,
        )?;
        b.run(
            &cast.maya,
            &intent,
            *port,
            "order-email-templates",
            RunState::Finished,
            Some(95),
            None,
            Some(*rendered),
        )?;
    }
    Ok(IntentEntry {
        intent,
        origin: Some(Origin::Written),
        plan: Some(plan),
        zone: None,
        delivery: Some(Delivery { minutes_ago: 120 }),
    })
}

fn signals_and_proposals(b: &mut Builder, cast: &Cast) -> Result<(), Error> {
    // Seen in production and already being reproduced: not waiting in triage.
    let type_error = b.signal(
        "TypeError in PaymentForm",
        &cast.sentry,
        Channel::Production,
        Some("38 events since the last deploy"),
    )?;
    let run = Run::start(RunId::new(b.id()), cast.claude.clone()).on_branch("repro-paymentform")?;
    b.runs.push(RunEntry {
        run,
        title: Some("Reproduce TypeError in PaymentForm".to_owned()),
        state: RunState::Running,
        minutes: Some(2),
        cost_cents: Some(6),
        serves: None,
        from_signal: Some(type_error),
        now: Some("Replaying the failing request against a local build".to_owned()),
        activity: Some(Vec::new()),
    });

    let plus_sign = vec![
        b.signal(
            "400 on `/orders/lookup`",
            &cast.sentry,
            Channel::Production,
            Some("12 events this week"),
        )?,
        b.signal(
            "Noted during the guest checkout run: the link is built by string concatenation",
            &cast.claude,
            Channel::Agents,
            None,
        )?,
        b.signal(
            "\"Never received a working order link\"",
            &cast.app_review,
            Channel::Production,
            None,
        )?,
        b.signal(
            "A customer with a plus address cannot open their order",
            &cast.maya,
            Channel::People,
            None,
        )?,
    ];
    b.proposal(
        ProposalKind::Fix,
        "Order lookup fails for emails with a plus sign",
        plus_sign,
    );
    b.describe("Lookup links break when the address contains a plus sign: the email is not URL-encoded when the link is built. Four separate reports describe the same failure.", &["A lookup link opens the order for any valid email address, plus signs included.", "The failing production request is reproduced first, then passes.", "No other link builder concatenates a raw email address."], Some(zone("orders/")?), 0);

    let shipping_address = vec![
        b.signal(
            "\"Can't change the shipping address after ordering\"",
            &cast.app_review,
            Channel::Production,
            None,
        )?,
        b.signal(
            "\"Sent to my old flat, no way to fix it\"",
            &cast.app_review,
            Channel::Production,
            None,
        )?,
        b.signal(
            "Two customers this week asked to change an address after ordering",
            &cast.maya,
            Channel::People,
            None,
        )?,
    ];
    b.proposal(
        ProposalKind::Feature,
        "Let customers edit the shipping address after ordering",
        shipping_address,
    );
    b.describe("Customers notice a wrong address right after paying and have no way to correct it before the parcel leaves.", &["A customer can change the shipping address until the order is packed.", "An order that is already packed refuses the change and says why."], Some(zone("orders/")?), 0);

    let webhook = vec![b.signal(
        "Webhook delivery is not retried when the receiver answers 5xx",
        &cast.claude,
        Channel::Agents,
        None,
    )?];
    b.proposal(
        ProposalKind::Fix,
        "Retry webhook delivery on 5xx responses",
        webhook,
    );
    b.describe(
        "A webhook that gets a 5xx answer is dropped. The receiver never hears about the order.",
        &[
            "A delivery that gets a 5xx answer is retried with a growing delay.",
            "A delivery that keeps failing is reported after the last attempt.",
        ],
        None,
        0,
    );

    let cookie = vec![b.signal(
        "The session cookie on the admin subdomain is set without SameSite",
        &cast.audit,
        Channel::Audit,
        Some("found by reading the code"),
    )?];
    b.proposal(
        ProposalKind::AuditFinding,
        "Session cookie lacks SameSite on the admin subdomain",
        cookie,
    );
    b.describe("The admin session cookie is sent on cross-site requests, which leaves the admin open to request forgery.", &["The admin session cookie is set with SameSite=Lax or stricter."], None, 0);

    let coupon_table = vec![
        b.signal(
            "The legacy coupon table has no reader left",
            &cast.codex,
            Channel::Agents,
            None,
        )?,
        b.signal(
            "`legacy_coupons` is only written by a disabled job",
            &cast.cursor,
            Channel::Agents,
            None,
        )?,
    ];
    b.proposal(
        ProposalKind::Chore,
        "Remove the unused legacy coupon table",
        coupon_table,
    );
    b.describe(
        "Nothing reads the legacy coupon table any more, and one disabled job still writes to it.",
        &[
            "No code reads or writes the legacy coupon table.",
            "The table is dropped by a migration that can be rolled back.",
        ],
        None,
        0,
    );

    let dark_emails = vec![b.signal(
        "Order emails could follow the reader's dark mode",
        &cast.maya,
        Channel::People,
        None,
    )?];
    b.proposal(
        ProposalKind::Feature,
        "Dark mode for order emails",
        dark_emails,
    );
    b.describe(
        "Order emails are always light, even for readers whose mail client is dark.",
        &[],
        None,
        0,
    );

    let mut rename = Vec::new();
    for agent in [
        &cast.claude,
        &cast.codex,
        &cast.cursor,
        &cast.claude,
        &cast.codex,
        &cast.claude,
        &cast.cursor,
    ] {
        rename.push(b.signal(
            "`util/helpers2.ts` has a confusing name",
            agent,
            Channel::Agents,
            None,
        )?);
    }
    b.proposal(ProposalKind::Chore, "Rename util/helpers2.ts", rename);
    b.describe(
        "Several runs remarked on the file's name. Nothing breaks because of it.",
        &[],
        None,
        2,
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tramed_core::Approval;

    #[test]
    fn the_sample_respects_the_domain_rules() -> Result<(), Error> {
        let snapshot = build()?;
        assert_eq!(snapshot.intents.len(), 5);
        for entry in &snapshot.intents {
            if let Approval::Approved { by } = entry.intent.approval() {
                assert!(by.is_person(), "{}", entry.intent.title());
            }
            if let Some(plan) = &entry.plan {
                assert_eq!(plan.intent(), entry.intent.id());
            }
        }
        for proof in &snapshot.proofs {
            assert!(!proof.raised_by().contains(proof.author()));
        }
        Ok(())
    }

    #[test]
    fn every_proposal_points_at_known_signals() -> Result<(), Error> {
        let snapshot = build()?;
        let grouped: usize = snapshot.triage().iter().map(|p| p.signals.len()).sum();
        assert_eq!(snapshot.triage().len(), 7);
        assert_eq!(grouped, 19);
        for proposal in snapshot.triage() {
            for id in &proposal.signals {
                assert!(snapshot.signal(*id).is_some(), "{}", proposal.title);
            }
        }
        Ok(())
    }

    #[test]
    fn the_client_serves_the_sample() {
        assert_eq!(SampleClient.snapshot(), build().map_err(ClientError::from));
    }
}
