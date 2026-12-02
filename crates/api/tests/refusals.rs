//! A refusal crosses the network and comes back as the error the local
//! store would have given.

use tramed_api::{Problem, Refusal};
use tramed_core::{CriterionId, Error, IntentId, Level, RunId, StepId, StoreError};

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// Sends an error through JSON and back.
fn across(error: &StoreError) -> Result<StoreError, serde_json::Error> {
    let json = serde_json::to_string(&Refusal::from(error))?;
    Ok(serde_json::from_str::<Refusal>(&json)?.into())
}

/// Every rule of the domain, with every field and action it can name.
fn every_rule() -> Vec<Error> {
    let fields = [
        "actor name",
        "branch",
        "choice",
        "claim",
        "criterion",
        "explanation",
        "failing test",
        "location",
        "reason",
        "report",
        "session",
        "step title",
        "summary",
        "test name",
        "title",
    ];
    let mut rules: Vec<Error> = fields.into_iter().map(Error::EmptyField).collect();
    rules.extend([
        Error::InvalidCommitSha("abc".to_owned()),
        Error::InvalidPath("../x".to_owned()),
        Error::NotAPerson {
            action: "approve an intent",
        },
        Error::AlreadyApproved,
        Error::NoCriteria,
        Error::DuplicateCriterion(CriterionId::new(7)),
        Error::DuplicateStep(StepId::new(3)),
        Error::UnknownDependency {
            step: StepId::new(1),
            dependency: StepId::new(9),
        },
        Error::UnknownStepPosition {
            step: 0,
            dependency: 5,
        },
        Error::StepOutsideIntent {
            step: StepId::new(4),
            intent: IntentId::new(2),
        },
        Error::DependencyCycle(StepId::new(1)),
        Error::RunAlreadyEnded(RunId::new(6)),
        Error::RunNotEnded(RunId::new(6)),
        Error::SelfRaise,
        Error::LevelNotRaised {
            current: Level::T3,
            supported: Level::T2,
        },
        Error::IndependentCheckRequired,
        Error::FixLevelOnFeature,
    ]);
    rules
}

#[test]
fn every_rule_comes_back_as_the_same_rule() -> TestResult {
    for rule in every_rule() {
        let sent = StoreError::Rule(rule.clone());
        match across(&sent)? {
            StoreError::Rule(back) => assert_eq!(back, rule),
            other => panic!("{rule:?} came back as {other:?}"),
        }
    }
    Ok(())
}

#[test]
fn the_message_is_the_one_the_local_store_gives() {
    let error = StoreError::Rule(Error::NotAPerson {
        action: "approve an intent",
    });
    assert_eq!(
        Refusal::from(&error).message,
        "only a person can approve an intent"
    );
}

#[test]
fn every_kind_of_missing_object_comes_back_as_not_found() -> TestResult {
    for what in [
        "criterion",
        "intent",
        "organisation",
        "plan",
        "project",
        "proof",
        "run",
        "step",
    ] {
        let back = across(&StoreError::NotFound { what, id: 9 })?;
        assert!(
            matches!(back, StoreError::NotFound { what: w, id: 9 } if w == what),
            "{what} came back as {back:?}"
        );
    }
    Ok(())
}

#[test]
fn what_went_wrong_inside_the_server_is_not_sent() -> TestResult {
    let secrets = [
        StoreError::Backend("password authentication failed for user tramed".into()),
        StoreError::Corrupt("row 12 of proofs".to_owned()),
        StoreError::SchemaTooNew {
            found: 9,
            supported: 1,
        },
    ];
    for error in secrets {
        let refusal = Refusal::from(&error);
        assert_eq!(refusal.error, Problem::Internal);
        let json = serde_json::to_string(&refusal)?;
        assert!(!json.contains("password"), "{json}");
        assert!(!json.contains("row 12"), "{json}");
        assert!(matches!(across(&error)?, StoreError::Backend(_)));
    }
    Ok(())
}

#[test]
fn a_name_this_version_does_not_know_keeps_the_servers_message() -> TestResult {
    let json = r#"{"error":{"code":"empty_field","field":"colour"},
                   "message":"`colour` must not be empty"}"#;
    let back: StoreError = serde_json::from_str::<Refusal>(json)?.into();
    let StoreError::Backend(detail) = back else {
        return Err("an unknown field became a typed error".into());
    };
    assert!(detail.to_string().contains("`colour` must not be empty"));

    let json = r#"{"error":{"code":"not_found","what":"galaxy","id":4},"message":"no galaxy"}"#;
    let back: StoreError = serde_json::from_str::<Refusal>(json)?.into();
    assert!(matches!(back, StoreError::Backend(_)));
    Ok(())
}

#[test]
fn a_refusal_has_this_json_shape() -> TestResult {
    let refusal = Refusal::from(&StoreError::NotFound {
        what: "intent",
        id: 9,
    });
    let expected = serde_json::json!({
        "error": { "code": "not_found", "what": "intent", "id": 9 },
        "message": "no intent with id 9"
    });
    assert_eq!(serde_json::to_value(&refusal)?, expected);
    Ok(())
}

#[test]
fn a_refusal_about_the_caller_keeps_its_sentence_and_its_code() -> TestResult {
    let refusal = Refusal::new(
        Problem::NeedsSession {
            action: "approve an intent".into(),
        },
        "only a person signed in themselves can approve an intent",
    );
    let sent = serde_json::to_value(&refusal)?;
    assert_eq!(
        sent["error"],
        serde_json::json!({ "code": "needs_session", "action": "approve an intent" })
    );
    assert_eq!(serde_json::from_value::<Refusal>(sent)?, refusal);

    // The store's errors have no word for it: the client gets the sentence.
    for problem in [
        Problem::NotSignedIn,
        Problem::NotAllowed,
        Problem::SignInCodeRefused,
        Problem::TooManySignInCodes,
        Problem::TooManyRequests,
    ] {
        let error = StoreError::from(Refusal::new(problem, "sign in first"));
        let StoreError::Backend(detail) = error else {
            return Err("a refusal about the caller became a rule of the domain".into());
        };
        assert!(detail.to_string().contains("sign in first"));
    }
    Ok(())
}

/// The proxy in front of the server answers by itself when a network sends
/// too many requests, or when the server is away. What it answers is
/// written in its configuration, and must be a refusal clients can read.
#[test]
fn what_the_production_proxy_answers_by_itself_is_a_refusal() -> TestResult {
    let configuration = include_str!("../../../deploy/app.nginx.conf");
    let mut answers = Vec::new();
    for line in configuration.lines() {
        let Some((_, rest)) = line.trim().split_once("return ") else {
            continue;
        };
        let (Some(start), Some(end)) = (rest.find('\''), rest.rfind('\'')) else {
            continue;
        };
        let refusal: Refusal = serde_json::from_str(&rest[start + 1..end])?;
        assert!(!refusal.message.is_empty());
        answers.push(refusal.error);
    }
    assert_eq!(answers, [Problem::TooManyRequests, Problem::Internal]);
    Ok(())
}
