//! The `tramed intent` commands. Each one takes a `Store` and returns the
//! text to print, so it runs the same against any store.

use std::fmt::Write as _;

use tramed_core::{
    Actor, ActorKind, Approval, CriterionStatus, Intent, IntentId, IntentKind, Moment, Store,
    Verdict, criterion_status,
};

use crate::error::CliError;

/// The state of each criterion of an intent, from its proofs alone. No
/// repository is asked anything: the answer is the same on every machine.
fn statuses(store: &dyn Store, intent: &Intent) -> Result<Vec<CriterionStatus>, CliError> {
    let mut statuses = Vec::with_capacity(intent.criteria().len());
    for criterion in intent.criteria() {
        statuses.push(criterion_status(&store.proofs_for(criterion.id())?));
    }
    Ok(statuses)
}

fn kind_word(kind: IntentKind) -> &'static str {
    match kind {
        IntentKind::Feature => "Feature",
        IntentKind::Fix => "Fix",
        IntentKind::Chore => "Chore",
    }
}

fn actor_words(actor: &Actor) -> String {
    match actor.kind() {
        ActorKind::Person => actor.name().to_owned(),
        ActorKind::Agent => format!("{} (agent)", actor.name()),
        ActorKind::Integration => format!("{} (integration)", actor.name()),
    }
}

fn approval_words(intent: &Intent) -> String {
    match intent.approval() {
        Approval::Approved { by } => format!("Approved by {}", by.name()),
        Approval::Pending => "Needs a person's approval".to_owned(),
    }
}

fn done_count(statuses: &[CriterionStatus]) -> usize {
    statuses
        .iter()
        .filter(|s| s.verdict() == Verdict::Established)
        .count()
}

fn criteria_words(statuses: &[CriterionStatus]) -> String {
    match statuses.len() {
        0 => "no criteria".to_owned(),
        total => format!("{} of {total} done", done_count(statuses)),
    }
}

/// `tramed intent propose`
pub fn propose(
    store: &mut dyn Store,
    kind: IntentKind,
    title: &str,
    reason: &str,
    by: &Actor,
) -> Result<String, CliError> {
    let intent = store.propose_intent(kind, title, reason, by)?;
    let id = intent.id().get();
    Ok(format!(
        "Proposed intent {id}: {}\n\
         Add criteria with `tramed intent criterion {id} \"...\"`, then `tramed intent approve {id}`.\n",
        intent.title()
    ))
}

/// `tramed intent criterion`
pub fn add_criterion(
    store: &mut dyn Store,
    id: IntentId,
    statement: &str,
    by: &Actor,
) -> Result<String, CliError> {
    let was_approved = store.intent(id)?.is_approved();
    let intent = store.propose_criterion(id, statement, by)?;
    let mut out = format!(
        "Added criterion {} to intent {}.\n",
        intent.criteria().len(),
        id.get()
    );
    if was_approved {
        out.push_str(
            "The intent was approved without this criterion, so it needs a person's approval again.\n",
        );
    }
    Ok(out)
}

/// `tramed intent list`
pub fn list(store: &dyn Store) -> Result<String, CliError> {
    let intents = store.intents()?;
    if intents.is_empty() {
        return Ok("No intents yet. Propose one with `tramed intent propose`.\n".to_owned());
    }
    let mut rows = Vec::with_capacity(intents.len());
    for intent in &intents {
        let statuses = statuses(store, intent)?;
        let approval = match intent.approval() {
            Approval::Approved { .. } => "Approved",
            Approval::Pending => "Needs approval",
        };
        rows.push((
            intent.id().get().to_string(),
            approval,
            criteria_words(&statuses),
            intent.title(),
        ));
    }
    let id_width = rows.iter().map(|r| r.0.len()).max().unwrap_or(0).max(2);
    let criteria_width = rows.iter().map(|r| r.2.len()).max().unwrap_or(0).max(8);
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{:>id_width$}  {:<14}  {:<criteria_width$}  Title",
        "ID", "Approval", "Criteria"
    );
    for (id, approval, criteria, title) in rows {
        let _ = writeln!(
            out,
            "{id:>id_width$}  {approval:<14}  {criteria:<criteria_width$}  {title}"
        );
    }
    Ok(out)
}

fn render(intent: &Intent, statuses: &[CriterionStatus], now: Moment) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Intent {}: {}", intent.id().get(), intent.title());
    let _ = writeln!(out, "Kind:        {}", kind_word(intent.kind()));
    let _ = writeln!(out, "Why:         {}", intent.reason());
    let _ = writeln!(out, "Proposed by: {}", actor_words(intent.proposed_by()));
    let _ = writeln!(out, "Approval:    {}", approval_words(intent));
    let _ = writeln!(out);
    if intent.criteria().is_empty() {
        let _ = writeln!(out, "No criteria yet.");
        return out;
    }
    let _ = writeln!(out, "Criteria ({})", criteria_words(statuses));
    for (n, (criterion, status)) in intent.criteria().iter().zip(statuses).enumerate() {
        let _ = writeln!(out, "  {}. {}", n + 1, criterion.statement());
        let _ = writeln!(out, "     {}", status.summary(now));
    }
    out
}

/// `tramed intent show`, as seen at `now`: every proof says how old it is.
pub fn show(store: &dyn Store, id: IntentId, now: Moment) -> Result<String, CliError> {
    let intent = store.intent(id)?;
    let statuses = statuses(store, &intent)?;
    Ok(render(&intent, &statuses, now))
}

/// `tramed intent validate`: the text to print, and whether the intent is
/// done (approved, with every criterion done).
pub fn validate(store: &dyn Store, id: IntentId, now: Moment) -> Result<(String, bool), CliError> {
    let intent = store.intent(id)?;
    let statuses = statuses(store, &intent)?;
    let mut out = render(&intent, &statuses, now);
    let total = statuses.len();
    let done = done_count(&statuses);
    let _ = writeln!(out);
    let n = id.get();
    let verdict = if !intent.is_approved() {
        format!("Intent {n} is not done: it needs a person's approval.")
    } else if done < total {
        format!(
            "Intent {n} is not done: {} of {total} criteria not done yet.",
            total - done
        )
    } else if total == 1 {
        format!("Intent {n} is done: its criterion is done.")
    } else {
        format!("Intent {n} is done: all {total} criteria are done.")
    };
    let _ = writeln!(out, "{verdict}");
    Ok((out, intent.is_approved() && done == total))
}

/// `tramed intent approve`. `confirm` is shown what is about to be approved
/// and answers whether to go ahead.
pub fn approve(
    store: &mut dyn Store,
    id: IntentId,
    by: &Actor,
    confirm: impl FnOnce(&str) -> bool,
) -> Result<String, CliError> {
    let intent = store.intent(id)?;
    let mut summary = String::new();
    let _ = writeln!(summary, "Intent {}: {}", id.get(), intent.title());
    let _ = writeln!(summary, "Why: {}", intent.reason());
    for (n, criterion) in intent.criteria().iter().enumerate() {
        let _ = writeln!(summary, "  {}. {}", n + 1, criterion.statement());
    }
    // Check the rules before asking, so nobody is asked to confirm something
    // that would be refused.
    let mut dry_run = intent.clone();
    dry_run.approve(by).map_err(tramed_core::StoreError::Rule)?;

    if !confirm(&summary) {
        return Ok("Not approved. Nothing changed.\n".to_owned());
    }
    store.approve_intent(id, by)?;
    Ok(format!("Intent {} approved by {}.\n", id.get(), by.name()))
}

#[cfg(test)]
mod tests {
    use tramed_core::{
        CommitSha, Error, Evidence, Level, ProofProposal, RepoPath, SqliteStore, StoreError,
    };

    use super::*;
    use crate::git::tests::TestRepo;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    struct Fixture {
        repo: TestRepo,
        store: SqliteStore,
    }

    impl Fixture {
        fn new() -> Result<Self, Box<dyn std::error::Error>> {
            Ok(Self {
                repo: TestRepo::new()?,
                store: SqliteStore::open_in_memory()?,
            })
        }

        /// An intent with two criteria, proposed by an agent.
        fn intent(&mut self) -> Result<Intent, Box<dyn std::error::Error>> {
            let claude = Actor::agent("claude")?;
            let intent = self.store.propose_intent(
                IntentKind::Feature,
                "List intents",
                "People need to see what is planned",
                &claude,
            )?;
            self.store
                .propose_criterion(intent.id(), "Lists every intent", &claude)?;
            Ok(self
                .store
                .propose_criterion(intent.id(), "Shows approval state", &claude)?)
        }

        fn prove(
            &mut self,
            intent: &Intent,
            criterion: usize,
            commit: &CommitSha,
            verdict: Verdict,
            covers: &[&str],
        ) -> TestResult {
            let covers = covers
                .iter()
                .map(|p| RepoPath::parse(p))
                .collect::<Result<_, _>>()?;
            self.store.attach_proof(ProofProposal {
                criterion: intent.criteria()[criterion].id(),
                commit: commit.clone(),
                verdict,
                claimed_level: Level::T2,
                evidence: Evidence::Test { name: "t".into() },
                covers,
                author: Actor::agent("claude")?,
            })?;
            Ok(())
        }
    }

    fn ada() -> Result<Actor, Error> {
        Actor::person("Ada")
    }

    #[test]
    fn propose_then_add_criteria_by_hand() -> TestResult {
        let mut f = Fixture::new()?;
        let out = propose(
            &mut f.store,
            IntentKind::Fix,
            " Fix crash ",
            "It crashes",
            &ada()?,
        )?;
        assert!(out.starts_with("Proposed intent 1: Fix crash\n"), "{out}");
        let out = add_criterion(
            &mut f.store,
            IntentId::new(1),
            "No crash on empty input",
            &ada()?,
        )?;
        assert_eq!(out, "Added criterion 1 to intent 1.\n");
        let intent = f.store.intent(IntentId::new(1))?;
        assert_eq!(intent.kind(), IntentKind::Fix);
        assert!(intent.proposed_by().is_person());
        Ok(())
    }

    #[test]
    fn adding_a_criterion_to_an_approved_intent_says_approval_is_needed_again() -> TestResult {
        let mut f = Fixture::new()?;
        let intent = f.intent()?;
        f.store.approve_intent(intent.id(), &ada()?)?;
        let out = add_criterion(&mut f.store, intent.id(), "One more", &ada()?)?;
        assert!(out.contains("needs a person's approval again"), "{out}");
        Ok(())
    }

    #[test]
    fn list_is_empty_then_shows_each_intent_with_progress() -> TestResult {
        let mut f = Fixture::new()?;
        assert!(list(&f.store)?.starts_with("No intents yet."));

        f.repo.write("src/a.rs", "1")?;
        let head = f.repo.commit("first")?;
        let first = f.intent()?;
        f.store.approve_intent(first.id(), &ada()?)?;
        f.prove(&first, 0, &head, Verdict::Established, &["src"])?;
        f.store
            .propose_intent(IntentKind::Fix, "Fix crash", "It crashes", &ada()?)?;

        let out = list(&f.store)?;
        let lines: Vec<_> = out.lines().collect();
        assert_eq!(lines.len(), 3, "{out}");
        assert!(
            lines[0].contains("ID") && lines[0].contains("Title"),
            "{out}"
        );
        assert_eq!(lines[1], " 1  Approved        1 of 2 done  List intents");
        assert_eq!(lines[2], " 2  Needs approval  no criteria  Fix crash");
        Ok(())
    }

    #[test]
    fn show_uses_plain_words_and_says_what_is_missing() -> TestResult {
        let mut f = Fixture::new()?;
        f.repo.write("src/a.rs", "1")?;
        let head = f.repo.commit("first")?;
        let intent = f.intent()?;
        f.prove(&intent, 0, &head, Verdict::Established, &["src"])?;

        let out = show(&f.store, intent.id(), Moment::now())?;
        let expected = format!(
            "\
Intent 1: List intents
Kind:        Feature
Why:         People need to see what is planned
Proposed by: claude (agent)
Approval:    Needs a person's approval

Criteria (1 of 2 done)
  1. Lists every intent
     Done · Tested at {}, just now
  2. Shows approval state
     To do · No proof yet.
",
            head.short()
        );
        assert_eq!(out, expected);
        for code in [
            "T0",
            "T1",
            "T2",
            "T3",
            "T4",
            "established",
            "owed",
            "invalid",
        ] {
            assert!(!out.contains(code), "internal code {code} leaked:\n{out}");
        }
        Ok(())
    }

    #[test]
    fn a_later_change_to_a_file_the_proof_names_does_not_reopen_the_criterion() -> TestResult {
        let mut f = Fixture::new()?;
        f.repo.write("src/a.rs", "1")?;
        let first = f.repo.commit("first")?;
        let intent = f.intent()?;
        f.prove(&intent, 0, &first, Verdict::Established, &["src"])?;
        let before = show(&f.store, intent.id(), Moment::now())?;
        assert!(
            before.contains(&format!("Done · Tested at {}, just now", first.short())),
            "{before}"
        );

        // Edited, then committed: the proof is the same fact, at the same
        // commit. It is older, not gone.
        f.repo.write("src/a.rs", "2")?;
        assert_eq!(show(&f.store, intent.id(), Moment::now())?, before);
        f.repo.commit("code")?;
        assert_eq!(show(&f.store, intent.id(), Moment::now())?, before);
        Ok(())
    }

    #[test]
    fn a_proof_says_how_long_ago_it_was_played() -> TestResult {
        let mut f = Fixture::new()?;
        f.repo.write("src/a.rs", "1")?;
        let first = f.repo.commit("first")?;
        let intent = f.intent()?;
        f.prove(&intent, 0, &first, Verdict::Established, &["src"])?;

        let in_12_days = Moment::from_unix_seconds(Moment::now().unix_seconds() + 12 * 86_400);
        let out = show(&f.store, intent.id(), in_12_days)?;
        assert!(
            out.contains(&format!("Done · Tested at {}, 12 days ago", first.short())),
            "{out}"
        );
        // It is still done: an old proof is old, not gone.
        assert!(out.contains("Criteria (1 of 2 done)"), "{out}");
        Ok(())
    }

    #[test]
    fn playing_the_proof_again_shows_the_newer_commit() -> TestResult {
        let mut f = Fixture::new()?;
        f.repo.write("src/a.rs", "1")?;
        let first = f.repo.commit("first")?;
        let intent = f.intent()?;
        f.prove(&intent, 0, &first, Verdict::Established, &["src"])?;
        f.repo.write("src/a.rs", "2")?;
        let second = f.repo.commit("code")?;
        f.prove(&intent, 0, &second, Verdict::Established, &["src"])?;

        let out = show(&f.store, intent.id(), Moment::now())?;
        assert!(
            out.contains(&format!("Done · Tested at {}, just now", second.short())),
            "{out}"
        );
        Ok(())
    }

    #[test]
    fn a_proof_from_another_branch_counts_and_says_its_commit() -> TestResult {
        let mut f = Fixture::new()?;
        f.repo.write("a.txt", "1")?;
        f.repo.commit("base")?;
        f.repo.ok(&["switch", "-q", "-c", "side"])?;
        f.repo.write("b.txt", "1")?;
        let side = f.repo.commit("side")?;
        f.repo.ok(&["switch", "-q", "-"])?;
        let intent = f.intent()?;
        f.prove(&intent, 0, &side, Verdict::Established, &["b.txt"])?;

        let out = show(&f.store, intent.id(), Moment::now())?;
        assert!(
            out.contains(&format!("Done · Tested at {}, just now", side.short())),
            "{out}"
        );
        assert!(out.contains("Criteria (1 of 2 done)"), "{out}");
        Ok(())
    }

    #[test]
    fn show_works_in_a_repository_without_any_commit() -> TestResult {
        let mut f = Fixture::new()?;
        let intent = f.intent()?;
        let out = show(&f.store, intent.id(), Moment::now())?;
        assert!(out.contains("Criteria (0 of 2 done)"), "{out}");
        Ok(())
    }

    #[test]
    fn validate_passes_only_when_approved_and_every_criterion_is_done() -> TestResult {
        let mut f = Fixture::new()?;
        f.repo.write("src/a.rs", "1")?;
        let head = f.repo.commit("first")?;
        let intent = f.intent()?;
        let id = intent.id();

        let (out, done) = validate(&f.store, id, Moment::now())?;
        assert!(!done);
        assert!(
            out.ends_with("Intent 1 is not done: it needs a person's approval.\n"),
            "{out}"
        );

        f.store.approve_intent(id, &ada()?)?;
        f.prove(&intent, 0, &head, Verdict::Established, &["src"])?;
        let (out, done) = validate(&f.store, id, Moment::now())?;
        assert!(!done);
        assert!(
            out.ends_with("Intent 1 is not done: 1 of 2 criteria not done yet.\n"),
            "{out}"
        );

        f.prove(&intent, 1, &head, Verdict::Established, &["src"])?;
        let (out, done) = validate(&f.store, id, Moment::now())?;
        assert!(done);
        assert!(
            out.ends_with("Intent 1 is done: all 2 criteria are done.\n"),
            "{out}"
        );

        // A failing case found later makes it fail again.
        f.prove(&intent, 1, &head, Verdict::Broken, &["src"])?;
        let (out, done) = validate(&f.store, id, Moment::now())?;
        assert!(!done);
        assert!(
            out.contains(&format!(
                "Broken · Tested at {}, just now · A failing case is confirmed.",
                head.short()
            )),
            "{out}"
        );
        Ok(())
    }

    #[test]
    fn approve_shows_what_is_approved_and_records_it_when_confirmed() -> TestResult {
        let mut f = Fixture::new()?;
        let intent = f.intent()?;
        let mut shown = String::new();
        let out = approve(&mut f.store, intent.id(), &ada()?, |summary| {
            shown = summary.to_owned();
            true
        })?;
        assert_eq!(out, "Intent 1 approved by Ada.\n");
        assert!(shown.contains("List intents"), "{shown}");
        assert!(shown.contains("1. Lists every intent"), "{shown}");
        assert!(shown.contains("2. Shows approval state"), "{shown}");
        assert!(f.store.intent(intent.id())?.is_approved());
        Ok(())
    }

    #[test]
    fn approve_changes_nothing_when_the_person_says_no() -> TestResult {
        let mut f = Fixture::new()?;
        let intent = f.intent()?;
        let out = approve(&mut f.store, intent.id(), &ada()?, |_| false)?;
        assert_eq!(out, "Not approved. Nothing changed.\n");
        assert!(!f.store.intent(intent.id())?.is_approved());
        Ok(())
    }

    #[test]
    fn approve_is_refused_before_asking_when_a_rule_forbids_it() -> TestResult {
        let mut f = Fixture::new()?;
        let intent = f.intent()?;
        let never = |_: &str| -> bool { panic!("must not ask") };

        let by_agent = approve(&mut f.store, intent.id(), &Actor::agent("claude")?, never);
        assert!(matches!(
            by_agent,
            Err(CliError::Store(StoreError::Rule(Error::NotAPerson { .. })))
        ));

        let empty = f.store.propose_intent(IntentKind::Fix, "t", "r", &ada()?)?;
        let no_criteria = approve(&mut f.store, empty.id(), &ada()?, never);
        assert!(matches!(
            no_criteria,
            Err(CliError::Store(StoreError::Rule(Error::NoCriteria)))
        ));

        f.store.approve_intent(intent.id(), &ada()?)?;
        let twice = approve(&mut f.store, intent.id(), &ada()?, never);
        assert!(matches!(
            twice,
            Err(CliError::Store(StoreError::Rule(Error::AlreadyApproved)))
        ));
        Ok(())
    }

    #[test]
    fn an_unknown_intent_is_reported_plainly() -> TestResult {
        let f = Fixture::new()?;
        let missing = show(&f.store, IntentId::new(7), Moment::now());
        match missing {
            Err(e) => assert_eq!(e.to_string(), "no intent with id 7"),
            Ok(out) => return Err(format!("expected an error, got {out}").into()),
        }
        Ok(())
    }
}
