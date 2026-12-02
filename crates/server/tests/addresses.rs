//! Names in addresses: `/<organisation>/<project>` (decision 0010).

mod common;

use std::sync::Arc;

use common::{Failure, Server, TestDb, TestResult, code_of, raw};
use serde_json::{Value, json};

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

fn organisations_of(server: &Server, credential: &str) -> Result<usize, Failure> {
    let (_, listed) = get(server, credential, "/v1/organisations")?;
    Ok(listed.as_array().map_or(0, Vec::len))
}

fn an_organisations_address_is_its_own(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let grace = server.sign_in("grace@example.org")?;

    let (status, made) = post(
        server,
        &ada,
        "/v1/organisations",
        json!({ "name": "Café du Coin" }),
    )?;
    assert_eq!(status, 200, "{made}");
    assert_eq!(made["name"], "Café du Coin");
    assert_eq!(made["address"], "cafe-du-coin");

    // The same name, or one that reads the same in an address, by anyone.
    for name in [
        "Café du Coin",
        "cafe du coin",
        "CAFE-DU-COIN",
        " Cafe, du coin! ",
    ] {
        for who in [&ada, &grace] {
            let (status, answer) = post(server, who, "/v1/organisations", json!({ "name": name }))?;
            assert_eq!(status, 409, "{name}: {answer}");
            assert_eq!(code_of(&answer), "name_taken", "{name}");
        }
    }
    // Words the site keeps for itself, and names with nothing to keep.
    for name in ["Login", "v1", "assets", "Sample", "!!!", "日本"] {
        let (status, answer) = post(server, &grace, "/v1/organisations", json!({ "name": name }))?;
        assert_eq!(status, 422, "{name}: {answer}");
        assert_eq!(code_of(&answer), "name_unusable", "{name}");
    }
    assert_eq!(organisations_of(server, &ada)?, 1);
    assert_eq!(organisations_of(server, &grace)?, 0);

    // Another name is free.
    let (status, other) = post(
        server,
        &grace,
        "/v1/organisations",
        json!({ "name": "Café du Port" }),
    )?;
    assert_eq!(status, 200, "{other}");
    assert_eq!(other["address"], "cafe-du-port");
    Ok(())
}

fn a_projects_address_is_its_own_in_its_organisation(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let engines = server.new_organisation(&ada, "Engines")?;
    let compilers = server.new_organisation(&ada, "Compilers")?;
    let projects = |organisation: u64| format!("/v1/organisations/{organisation}/projects");

    let (status, web) = post(
        server,
        &ada,
        &projects(engines),
        json!({ "name": "Web App" }),
    )?;
    assert_eq!(status, 200, "{web}");
    assert_eq!(web["address"], "web-app");

    // Taken in this organisation, free in another.
    for name in ["Web App", "web-app", "WEB  APP"] {
        let (status, answer) = post(server, &ada, &projects(engines), json!({ "name": name }))?;
        assert_eq!(status, 409, "{name}: {answer}");
        assert_eq!(code_of(&answer), "name_taken", "{name}");
    }
    let (status, elsewhere) = post(
        server,
        &ada,
        &projects(compilers),
        json!({ "name": "Web App" }),
    )?;
    assert_eq!(status, 200, "{elsewhere}");
    assert_eq!(elsewhere["address"], "web-app");

    // Behind its organisation a project can be called what an organisation
    // cannot, but not what the organisation's own pages are called.
    let (status, login) = post(server, &ada, &projects(engines), json!({ "name": "login" }))?;
    assert_eq!(status, 200, "{login}");
    let (status, answer) = post(
        server,
        &ada,
        &projects(engines),
        json!({ "name": "People" }),
    )?;
    assert_eq!(status, 422, "{answer}");
    assert_eq!(code_of(&answer), "name_unusable");

    // A project moved from a local database is named like any other.
    let import = format!("{}/import", projects(engines));
    let (status, answer) = post(
        server,
        &ada,
        &import,
        json!({ "name": "web app", "archive": {} }),
    )?;
    assert_eq!(status, 409, "{answer}");
    let (status, moved) = post(
        server,
        &ada,
        &import,
        json!({ "name": "Moved", "archive": {} }),
    )?;
    assert_eq!(status, 200, "{moved}");
    assert_eq!(moved["address"], "moved");

    let (_, listed) = get(server, &ada, &projects(engines))?;
    let addresses: Vec<&str> = listed
        .as_array()
        .map(|all| all.iter().filter_map(|p| p["address"].as_str()).collect())
        .unwrap_or_default();
    assert_eq!(addresses, ["web-app", "login", "moved"]);
    Ok(())
}

fn an_address_leads_to_its_place_for_members_only(server: &Server) -> TestResult {
    let ada = server.sign_in("ada@example.org")?;
    let grace = server.sign_in("grace@example.org")?;
    let engines = server.new_organisation(&ada, "Analytical Engines")?;
    let (_, web) = post(
        server,
        &ada,
        &format!("/v1/organisations/{engines}/projects"),
        json!({ "name": "Web App" }),
    )?;

    let (status, place) = get(server, &ada, "/v1/addresses/analytical-engines")?;
    assert_eq!(status, 200, "{place}");
    assert_eq!(
        place,
        json!({ "membership": {
            "organisation": {
                "id": engines, "name": "Analytical Engines", "address": "analytical-engines"
            },
            "role": "owner"
        } })
    );
    let (status, place) = get(server, &ada, "/v1/addresses/analytical-engines/web-app")?;
    assert_eq!(status, 200, "{place}");
    assert_eq!(place["project"], web);
    assert_eq!(place["membership"]["role"], "owner");
    // A token reads addresses too: the binary may show them.
    let token = server.token(&ada)?;
    let (status, _) = get(server, &token, "/v1/addresses/analytical-engines/web-app")?;
    assert_eq!(status, 200);

    // Someone who is not a member cannot tell a real address from none.
    let (status, hidden) = get(server, &grace, "/v1/addresses/analytical-engines")?;
    let (_, absent) = get(server, &grace, "/v1/addresses/no-such-place")?;
    assert_eq!(status, 404);
    assert_eq!(hidden, absent);
    let (status, hidden) = get(server, &grace, "/v1/addresses/analytical-engines/web-app")?;
    assert_eq!(status, 404);
    assert_eq!(hidden, absent);
    // A member is told when the project is not there.
    let (status, answer) = get(server, &ada, "/v1/addresses/analytical-engines/nothing")?;
    assert_eq!(status, 404, "{answer}");
    // Without a credential, nothing.
    let (status, _) = raw(
        None,
        "GET",
        &server.url("/v1/addresses/analytical-engines"),
        None,
    )?;
    assert_eq!(status, 401);

    // Once invited, the same address opens.
    post(
        server,
        &ada,
        &format!("/v1/organisations/{engines}/members"),
        json!({ "email": "grace@example.org" }),
    )?;
    let (status, place) = get(server, &grace, "/v1/addresses/analytical-engines/web-app")?;
    assert_eq!(status, 200, "{place}");
    assert_eq!(place["membership"]["role"], "member");
    Ok(())
}

macro_rules! in_memory_and_in_postgres {
    ($($case:ident: $memory:ident, $postgres:ident, $tag:literal;)*) => {$(
        #[test]
        fn $memory() -> TestResult {
            $case(&Server::start()?)
        }

        #[test]
        #[ignore = "needs Postgres: set TRAMED_TEST_POSTGRES_URL"]
        fn $postgres() -> TestResult {
            let db = TestDb::migrated($tag)?;
            $case(&Server::on(Arc::new(db.database()?))?)
        }
    )*};
}

in_memory_and_in_postgres! {
    an_organisations_address_is_its_own:
        an_organisations_address_is_its_own_in_memory,
        an_organisations_address_is_its_own_in_postgres, "addr_org";
    a_projects_address_is_its_own_in_its_organisation:
        a_projects_address_is_its_own_in_its_organisation_in_memory,
        a_projects_address_is_its_own_in_its_organisation_in_postgres, "addr_project";
    an_address_leads_to_its_place_for_members_only:
        an_address_leads_to_its_place_for_members_only_in_memory,
        an_address_leads_to_its_place_for_members_only_in_postgres, "addr_place";
}
