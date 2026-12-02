//! Who reaches which project.
//!
//! Each journey is written once and run twice: with everything kept in
//! memory, so it runs everywhere, and with everything in Postgres, as the
//! binary runs. The Postgres tests are ignored without one (see
//! `tests/postgres.rs`).

mod common;

use std::sync::Arc;

use serde_json::{Value, json};
use tramed_client::HttpStore;
use tramed_core::{Actor, Store, StoreError};
use tramed_server::organisations::{Organisations, Removal, Role};

use common::{Failure, Server, TestDb, TestResult, code_of, raw};

fn post(
    server: &Server,
    credential: &str,
    path: &str,
    body: Value,
) -> Result<(u16, Value), Failure> {
    raw(
        Some(credential),
        "POST",
        &server.url(path),
        Some(&body.to_string()),
    )
}

fn get(server: &Server, credential: &str, path: &str) -> Result<(u16, Value), Failure> {
    raw(Some(credential), "GET", &server.url(path), None)
}

fn not_found(what: &str, id: u64) -> (u16, Value) {
    let message = format!("no {what} with id {id}");
    (
        404,
        json!({ "error": { "code": "not_found", "what": what, "id": id }, "message": message }),
    )
}

// --- The journeys ------------------------------------------------------------

/// Two people share a project; a stranger cannot read it, write to it, or
/// tell that it exists.
fn two_people_share_a_project_and_a_stranger_cannot_tell_it_exists(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let organisation = server.new_organisation(&ada, "Analytical Engines")?;
    let members = format!("/v1/organisations/{organisation}/members");
    let project = HttpStore::create_project(&server.address, &ada, organisation, "engine")?;

    // Ada invites Grace, who has no account yet.
    let (status, listed) = post(
        server,
        &ada,
        &members,
        json!({ "email": " Grace@Example.org " }),
    )?;
    assert_eq!(status, 200, "{listed}");
    assert_eq!(
        listed,
        json!([
            { "email": "ada@example.org", "role": "owner", "name": "ada" },
            { "email": "grace@example.org", "role": "member" }
        ])
    );

    // Grace signs in with that address and is in.
    let grace = server.sign_in("grace@example.org")?;
    let (_, hers) = get(server, &grace, "/v1/organisations")?;
    assert_eq!(
        hers,
        json!([{
            "organisation": {
                "id": organisation,
                "name": "Analytical Engines",
                "address": "analytical-engines"
            },
            "role": "member"
        }])
    );
    let (_, listed) = get(server, &grace, &members)?;
    assert_eq!(listed[1]["name"], "grace");

    // Both write to the project and read each other, with a session or
    // with a token.
    server
        .store(project, &ada)
        .file_signal("from Ada", &Actor::person("x")?)?;
    let grace_token = server.token(&grace)?;
    let mut graces = server.store(project, &grace_token);
    graces.file_signal("from Grace's agent", &Actor::agent("claude")?)?;
    let seen: Vec<String> = server
        .store(project, &ada)
        .signals()?
        .iter()
        .map(|s| s.summary().to_owned())
        .collect();
    assert_eq!(seen, ["from Ada", "from Grace's agent"]);
    assert_eq!(graces.signals()?.len(), 2);

    // Lin has an account and was never invited.
    let lin = server.sign_in("lin@example.org")?;
    let lin_token = server.token(&lin)?;
    let signals = format!("/v1/projects/{project}/signals");
    let nowhere = format!("/v1/projects/{}/signals", project + 1000);
    for credential in [&lin, &lin_token] {
        // The project that exists answers exactly as one that does not.
        assert_eq!(
            get(server, credential, &signals)?,
            not_found("project", project)
        );
        assert_eq!(
            get(server, credential, &nowhere)?,
            not_found("project", project + 1000)
        );
        let signal = json!({ "summary": "s", "source": { "kind": "person", "name": "Lin" } });
        assert_eq!(
            post(server, credential, &signals, signal)?,
            not_found("project", project)
        );
        assert_eq!(
            get(server, credential, &members)?,
            not_found("organisation", organisation)
        );
        let projects = format!("/v1/organisations/{organisation}/projects");
        assert_eq!(
            get(server, credential, &projects)?,
            not_found("organisation", organisation)
        );
        assert_eq!(
            post(server, credential, &projects, json!({ "name": "mine" }))?,
            not_found("organisation", organisation)
        );
        assert_eq!(
            get(server, credential, "/v1/organisations")?,
            (200, json!([]))
        );
    }
    assert_eq!(
        post(
            server,
            &lin,
            &members,
            json!({ "email": "lin@example.org" })
        )?,
        not_found("organisation", organisation)
    );
    let through_the_client = server.store(project, &lin).signals();
    assert!(matches!(
        through_the_client,
        Err(StoreError::NotFound {
            what: "project",
            ..
        })
    ));
    // Nothing Lin tried was stored.
    assert_eq!(server.store(project, &ada).signals()?.len(), 2);
    Ok(())
}

/// A removed member is out from their next request on, with every
/// credential they hold. A request already being served when they are
/// removed still completes.
fn a_removed_member_no_longer_reaches_the_projects(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let organisation = server.new_organisation(&ada, "Engines")?;
    let members = format!("/v1/organisations/{organisation}/members");
    let removal = format!("{members}/removal");
    let project = HttpStore::create_project(&server.address, &ada, organisation, "engine")?;
    post(
        server,
        &ada,
        &members,
        json!({ "email": "grace@example.org" }),
    )?;
    let grace = server.sign_in("grace@example.org")?;
    let grace_token = server.token(&grace)?;
    assert!(server.store(project, &grace_token).signals()?.is_empty());

    let (status, left) = post(
        server,
        &ada,
        &removal,
        json!({ "email": "GRACE@example.org" }),
    )?;
    assert_eq!(status, 200, "{left}");
    assert_eq!(
        left,
        json!([{ "email": "ada@example.org", "role": "owner", "name": "ada" }])
    );
    for credential in [&grace, &grace_token] {
        let signals = format!("/v1/projects/{project}/signals");
        assert_eq!(
            get(server, credential, &signals)?,
            not_found("project", project)
        );
        assert_eq!(
            get(server, credential, "/v1/organisations")?,
            (200, json!([]))
        );
    }
    // Her account is still hers.
    assert_eq!(server.me(&grace)?.0, 200);

    // Asking again changes nothing and is not an error.
    let (status, again) = post(
        server,
        &ada,
        &removal,
        json!({ "email": "grace@example.org" }),
    )?;
    assert_eq!((status, again), (200, left));
    Ok(())
}

/// Inviting and removing are for an owner signed in themselves.
fn only_an_owner_signed_in_themselves_invites_and_removes(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let organisation = server.new_organisation(&ada, "Engines")?;
    let members = format!("/v1/organisations/{organisation}/members");
    let removal = format!("{members}/removal");
    post(
        server,
        &ada,
        &members,
        json!({ "email": "grace@example.org" }),
    )?;
    let grace = server.sign_in("grace@example.org")?;
    let ada_token = server.token(&ada)?;

    for (path, body) in [
        (&members, json!({ "email": "lin@example.org" })),
        (&removal, json!({ "email": "ada@example.org" })),
    ] {
        // A member who is not an owner.
        let (status, answer) = post(server, &grace, path, body.clone())?;
        assert_eq!(
            (status, code_of(&answer)),
            (403, &json!("not_allowed")),
            "{path}"
        );
        // The owner's own token: an agent does not decide who gets in.
        let (status, answer) = post(server, &ada_token, path, body)?;
        assert_eq!(
            (status, code_of(&answer)),
            (403, &json!("needs_session")),
            "{path}"
        );
    }
    let (_, listed) = get(server, &ada, &members)?;
    assert_eq!(listed.as_array().map(Vec::len), Some(2));

    let (status, answer) = post(server, &ada, &members, json!({ "email": "not an address" }))?;
    assert_eq!((status, code_of(&answer)), (400, &json!("bad_request")));

    // Inviting someone twice keeps them once, with the role they had.
    post(
        server,
        &ada,
        &members,
        json!({ "email": "ada@example.org" }),
    )?;
    let (_, listed) = get(server, &ada, &members)?;
    assert_eq!(
        listed[0],
        json!({ "email": "ada@example.org", "role": "owner", "name": "ada" })
    );
    assert_eq!(listed.as_array().map(Vec::len), Some(2));
    Ok(())
}

/// An organisation always keeps an owner.
fn the_only_owner_cannot_be_removed(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let organisation = server.new_organisation(&ada, "Engines")?;
    let removal = format!("/v1/organisations/{organisation}/members/removal");

    let (status, answer) = post(
        server,
        &ada,
        &removal,
        json!({ "email": "ada@example.org" }),
    )?;
    assert_eq!(status, 422);
    assert_eq!(answer["error"], json!({ "code": "last_owner" }));
    let (_, hers) = get(server, &ada, "/v1/organisations")?;
    assert_eq!(hers[0]["role"], "owner");
    Ok(())
}

/// Any member creates projects, with a session or a token; each
/// organisation sees its own.
fn members_create_projects_and_each_organisation_sees_its_own(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let grace = server.sign_in("grace@example.org")?;
    let engines = server.new_organisation(&ada, "Engines")?;
    let compilers = server.new_organisation(&grace, "Compilers")?;
    assert_ne!(engines, compilers);
    post(
        server,
        &ada,
        &format!("/v1/organisations/{engines}/members"),
        json!({ "email": "grace@example.org" }),
    )?;

    // Grace is a member of one and the owner of the other.
    let (_, hers) = get(server, &grace, "/v1/organisations")?;
    assert_eq!(
        hers,
        json!([
            { "organisation": { "id": engines, "name": "Engines", "address": "engines" }, "role": "member" },
            { "organisation": { "id": compilers, "name": "Compilers", "address": "compilers" }, "role": "owner" }
        ])
    );

    let grace_token = server.token(&grace)?;
    let in_engines = format!("/v1/organisations/{engines}/projects");
    let in_compilers = format!("/v1/organisations/{compilers}/projects");
    let (status, first) = post(
        server,
        &grace_token,
        &in_engines,
        json!({ "name": " difference " }),
    )?;
    assert_eq!(status, 200, "{first}");
    assert_eq!(first["name"], "difference");
    assert_eq!(first["organisation"], engines);
    let (_, second) = post(server, &grace, &in_compilers, json!({ "name": "cobol" }))?;
    assert_ne!(first["id"], second["id"]);

    assert_eq!(get(server, &ada, &in_engines)?, (200, json!([first])));
    assert_eq!(get(server, &grace, &in_compilers)?, (200, json!([second])));
    assert_eq!(
        get(server, &ada, &in_compilers)?,
        not_found("organisation", compilers)
    );

    let (status, answer) = post(server, &ada, &in_engines, json!({ "name": "  " }))?;
    assert_eq!((status, code_of(&answer)), (400, &json!("bad_request")));
    Ok(())
}

/// Creating an organisation is for a person signed in themselves.
fn an_organisation_is_created_from_a_session(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let token = server.token(&ada)?;
    let (status, answer) = post(server, &token, "/v1/organisations", json!({ "name": "x" }))?;
    assert_eq!(status, 403);
    assert_eq!(
        answer["error"],
        json!({ "code": "needs_session", "action": "create an organisation" })
    );
    let (status, answer) = post(server, &ada, "/v1/organisations", json!({ "name": " " }))?;
    assert_eq!((status, code_of(&answer)), (400, &json!("bad_request")));
    assert_eq!(get(server, &ada, "/v1/organisations")?, (200, json!([])));

    let (status, created) = post(
        server,
        &ada,
        "/v1/organisations",
        json!({ "name": " Engines " }),
    )?;
    assert_eq!(status, 200);
    assert_eq!(created["name"], "Engines");
    Ok(())
}

/// A journey, with a short name for the database it runs in.
type Journey = (&'static str, fn(&Server) -> TestResult);

const JOURNEYS: &[Journey] = &[
    (
        "share",
        two_people_share_a_project_and_a_stranger_cannot_tell_it_exists,
    ),
    ("removed", a_removed_member_no_longer_reaches_the_projects),
    (
        "owner",
        only_an_owner_signed_in_themselves_invites_and_removes,
    ),
    ("last", the_only_owner_cannot_be_removed),
    (
        "projects",
        members_create_projects_and_each_organisation_sees_its_own,
    ),
    ("create", an_organisation_is_created_from_a_session),
];

fn in_memory(tag: &str) -> TestResult {
    let (_, journey) = JOURNEYS
        .iter()
        .find(|(name, _)| *name == tag)
        .ok_or("no such journey")?;
    journey(&Server::start()?)
}

#[test]
fn two_people_share_a_project_and_a_stranger_cannot_tell() -> TestResult {
    in_memory("share")
}

#[test]
fn a_removed_member_is_out_with_every_credential() -> TestResult {
    in_memory("removed")
}

#[test]
fn only_an_owner_in_session_invites_and_removes() -> TestResult {
    in_memory("owner")
}

#[test]
fn an_organisation_keeps_its_only_owner() -> TestResult {
    in_memory("last")
}

#[test]
fn members_create_projects_in_their_organisations() -> TestResult {
    in_memory("projects")
}

#[test]
fn creating_an_organisation_needs_a_session() -> TestResult {
    in_memory("create")
}

// --- On Postgres -------------------------------------------------------------

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn every_journey_holds_with_everything_in_postgres() -> TestResult {
    for (tag, journey) in JOURNEYS {
        // A database each: the journeys reuse the same addresses.
        let db = TestDb::migrated(&format!("org_{tag}"))?;
        journey(&Server::on(Arc::new(db.database()?))?)
            .map_err(|e| format!("journey `{tag}` on Postgres: {e}"))?;
    }
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn a_project_without_organisation_is_reached_by_nobody() -> TestResult {
    let db = TestDb::migrated("org_orphan")?;
    let database = Arc::new(db.database()?);
    let orphan = database.create_project()?.get();
    let server = Server::on(database)?;
    let ada = server.sign_in("ada@example.org")?;
    server.new_organisation(&ada, "Engines")?;

    let signals = format!("/v1/projects/{orphan}/signals");
    assert_eq!(get(&server, &ada, &signals)?, not_found("project", orphan));
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn a_project_cannot_be_made_in_an_organisation_that_does_not_exist() -> TestResult {
    let db = TestDb::migrated("org_missing")?;
    let database = db.database()?;
    let missing = database.create_project_in(7, "x", "x");
    assert!(matches!(
        missing,
        Err(StoreError::NotFound {
            what: "organisation",
            id: 7
        })
    ));
    assert_eq!(database.role(7, "ada@example.org")?, None);
    assert!(database.members(7)?.is_empty());
    assert_eq!(database.remove(7, "ada@example.org")?, Removal::NotAMember);
    Ok(())
}

#[test]
#[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
fn two_owners_removing_each_other_at_once_leave_one() -> TestResult {
    let db = TestDb::migrated("org_race")?;
    let database = db.database()?;
    for round in 0..10 {
        let organisation = database
            .create(
                &format!("round {round}"),
                &format!("round-{round}"),
                "ada@example.org",
            )?
            .ok_or("the name was taken")?
            .id;
        database.invite(organisation, "grace@example.org")?;
        db.raw()?.execute(
            "UPDATE memberships SET role = 'owner' WHERE email = 'grace@example.org'",
            &[],
        )?;

        let handles: Vec<_> = ["ada@example.org", "grace@example.org"]
            .into_iter()
            .map(|email| {
                let database = db.database()?;
                Ok(std::thread::spawn(move || {
                    database.remove(organisation, email)
                }))
            })
            .collect::<Result<_, StoreError>>()?;
        let mut outcomes = Vec::new();
        for handle in handles {
            match handle.join() {
                Ok(outcome) => outcomes.push(outcome?),
                Err(_) => return Err("a removal panicked".into()),
            }
        }
        outcomes.sort_by_key(|o| *o == Removal::LastOwner);
        assert_eq!(outcomes, [Removal::Removed, Removal::LastOwner]);
        let left = database.members(organisation)?;
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].role, Role::Owner);
    }
    Ok(())
}
