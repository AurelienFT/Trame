//! The first page: which project to open.

use tramed_api::organisation::{Member, Role};
use tramed_core::Moment;

use crate::data::server::Workspace;

/// A project the person can open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Its number on the server.
    pub id: u64,
    /// Its name.
    pub name: String,
    /// Its name in its address, after its organisation's.
    pub address: String,
    /// Said under the name when the project was moved to the server from a
    /// local database: its facts carry the authors and dates they had
    /// there.
    pub moved: Option<String>,
}

/// An organisation and the projects to choose from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The organisation's number on the server.
    pub id: u64,
    /// The organisation's name.
    pub organisation: String,
    /// The organisation's name in an address.
    pub address: String,
    /// The person's part in it, in plain words.
    pub role: &'static str,
    /// Its projects, by name.
    pub projects: Vec<Choice>,
}

/// The organisations the person belongs to, by name, each with its
/// projects by name. An organisation without a project is kept: it is
/// where a first project will go.
pub fn groups(workspaces: &[Workspace], now: Moment) -> Vec<Group> {
    let mut groups: Vec<Group> = workspaces
        .iter()
        .map(|workspace| {
            let mut projects: Vec<Choice> = workspace
                .projects
                .iter()
                .map(|project| Choice {
                    id: project.id,
                    name: project.name.clone(),
                    address: project.address.clone(),
                    moved: project.imported.as_ref().map(|import| {
                        format!(
                            "Moved from a local database by {}, {}",
                            import.by,
                            Moment::from_unix_seconds(import.at).ago(now)
                        )
                    }),
                })
                .collect();
            projects.sort_by_key(|project| (project.name.to_lowercase(), project.id));
            Group {
                id: workspace.membership.organisation.id,
                organisation: workspace.membership.organisation.name.clone(),
                address: workspace.membership.organisation.address.clone(),
                role: match workspace.membership.role {
                    Role::Owner => "You own it",
                    Role::Member => "You are a member",
                },
                projects,
            }
        })
        .collect();
    groups.sort_by_key(|group| group.organisation.to_lowercase());
    groups
}

/// What to say under a name being typed: the address it will have, or why
/// it cannot be used. Nothing while nothing is typed. Whether the name is
/// free is only known to the server.
pub fn address_hint(
    name: &str,
    address: fn(&str) -> Result<String, tramed_api::address::Unusable>,
    before: &str,
) -> Option<String> {
    if name.trim().is_empty() {
        return None;
    }
    Some(match address(name) {
        Ok(address) => format!("Its address will be {before}/{address}"),
        Err(why) => {
            let mut why = why.to_string();
            if let Some(first) = why.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            format!("{why}.")
        }
    })
}

/// What to say when there is nothing to open. `None` when there is.
pub fn nothing_to_open(groups: &[Group]) -> Option<&'static str> {
    if groups.is_empty() {
        Some(
            "You are not in any organisation yet. Create one below, or ask someone to invite \
             the address you signed in with.",
        )
    } else if groups.iter().all(|group| group.projects.is_empty()) {
        Some("There is no project yet. Create one below, in the organisation it belongs to.")
    } else {
        None
    }
}

/// Someone in an organisation, as its people page lists them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonRow {
    /// Their address: what they are invited and removed by.
    pub email: String,
    /// Their name, or that they have not signed in yet.
    pub line: String,
    /// Their part, in plain words.
    pub role: &'static str,
    /// Whether the person looking may remove them.
    pub can_remove: bool,
    /// Whether this is the person looking.
    pub you: bool,
}

/// The people of an organisation, owners first, then by address.
///
/// Only an owner removes someone. The only owner cannot be removed: the
/// server refuses it, so the button is not offered.
pub fn people(members: &[Member], my_email: &str, my_role: Role) -> Vec<PersonRow> {
    let owners = members
        .iter()
        .filter(|member| member.role == Role::Owner)
        .count();
    let mut rows: Vec<PersonRow> = members
        .iter()
        .map(|member| {
            let only_owner = member.role == Role::Owner && owners == 1;
            PersonRow {
                email: member.email.clone(),
                line: match &member.name {
                    Some(name) => name.clone(),
                    None => "Invited, has not signed in yet".to_owned(),
                },
                role: match member.role {
                    Role::Owner => "Owner",
                    Role::Member => "Member",
                },
                can_remove: my_role == Role::Owner && !only_owner,
                you: member.email == my_email,
            }
        })
        .collect();
    rows.sort_by_key(|row| (row.role != "Owner", row.email.clone()));
    rows
}

/// The sign-in code that the link in the sign-in email carries, from what
/// follows `#` in the page's address (`#code=tramed_code_…`). `None` when
/// the address carries no code.
pub fn code_in_fragment(fragment: &str) -> Option<String> {
    let code = fragment.strip_prefix('#').unwrap_or(fragment);
    let code = code.strip_prefix("code=")?;
    let plausible = !code.is_empty() && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    plausible.then(|| code.to_owned())
}

/// The letter that stands for a person where there is no picture: the
/// first letter or digit of their name, in upper case. `?` when the name
/// has none.
pub fn initial(name: &str) -> String {
    name.chars()
        .find(|c| c.is_alphanumeric())
        .map_or_else(|| "?".to_owned(), |c| c.to_uppercase().collect())
}

#[cfg(test)]
mod tests {
    use tramed_api::organisation::{Membership, Organisation, Project};

    use super::*;

    #[test]
    fn a_person_without_a_picture_is_shown_by_their_initial() {
        assert_eq!(initial("ada"), "A");
        assert_eq!(initial("  grace hopper"), "G");
        assert_eq!(initial(".élise"), "É");
        assert_eq!(initial("42"), "4");
        assert_eq!(initial(""), "?");
        assert_eq!(initial("-_."), "?");
    }

    #[test]
    fn the_link_in_the_email_carries_the_code_after_the_hash() {
        assert_eq!(
            code_in_fragment("#code=tramed_code_0a1b"),
            Some("tramed_code_0a1b".to_owned())
        );
        assert_eq!(
            code_in_fragment("code=tramed_code_0a1b"),
            Some("tramed_code_0a1b".to_owned())
        );
        for fragment in [
            "",
            "#",
            "#code=",
            "#other=tramed_code_0a1b",
            "#code=tramed_code_0a1b&next=/x",
            "#code=<script>",
        ] {
            assert_eq!(code_in_fragment(fragment), None, "{fragment}");
        }
    }

    fn workspace(id: u64, name: &str, role: Role, projects: &[(u64, &str)]) -> Workspace {
        Workspace {
            membership: Membership {
                organisation: Organisation {
                    id,
                    name: name.to_owned(),
                    address: tramed_api::address::plain(name),
                },
                role,
            },
            projects: projects
                .iter()
                .map(|(project, name)| Project {
                    id: *project,
                    name: (*name).to_owned(),
                    organisation: id,
                    address: tramed_api::address::plain(name),
                    main_branch: "main".to_owned(),
                    play_again_after_days: Some(30),
                    imported: None,
                })
                .collect(),
        }
    }

    #[test]
    fn organisations_and_projects_are_listed_by_name() {
        let listed = groups(
            &[
                workspace(2, "zeta", Role::Member, &[(7, "web"), (3, "API")]),
                workspace(1, "Alpha", Role::Owner, &[]),
            ],
            Moment::from_unix_seconds(0),
        );
        let names: Vec<&str> = listed.iter().map(|g| g.organisation.as_str()).collect();
        assert_eq!(names, ["Alpha", "zeta"]);
        assert_eq!(listed[0].role, "You own it");
        assert_eq!(listed[1].role, "You are a member");
        let projects: Vec<(u64, &str)> = listed[1]
            .projects
            .iter()
            .map(|p| (p.id, p.name.as_str()))
            .collect();
        assert_eq!(projects, [(3, "API"), (7, "web")]);
        assert_eq!(nothing_to_open(&listed), None);
    }

    #[test]
    fn a_project_moved_from_a_local_database_says_so() {
        let mut moved = workspace(1, "Alpha", Role::Owner, &[(1, "engine"), (2, "web")]);
        let day = 24 * 60 * 60;
        moved.projects[0].imported = Some(tramed_api::organisation::Import {
            by: "ada".to_owned(),
            at: 10 * day,
        });
        let listed = groups(&[moved], Moment::from_unix_seconds(13 * day));
        assert_eq!(
            listed[0].projects[0].moved.as_deref(),
            Some("Moved from a local database by ada, 3 days ago")
        );
        assert_eq!(listed[0].projects[1].moved, None);
    }

    #[test]
    fn projects_and_organisations_carry_their_address() {
        let listed = groups(
            &[workspace(1, "Café du Coin", Role::Owner, &[(3, "Web App")])],
            Moment::from_unix_seconds(0),
        );
        assert_eq!(listed[0].address, "cafe-du-coin");
        assert_eq!(listed[0].projects[0].address, "web-app");
    }

    #[test]
    fn a_name_being_typed_shows_its_address_or_why_it_cannot_be_used() {
        use tramed_api::address::{of_organisation, of_project};
        assert_eq!(address_hint("  ", of_organisation, ""), None);
        assert_eq!(
            address_hint("Café du Coin", of_organisation, "").as_deref(),
            Some("Its address will be /cafe-du-coin")
        );
        assert_eq!(
            address_hint("Web App", of_project, "/cafe-du-coin").as_deref(),
            Some("Its address will be /cafe-du-coin/web-app")
        );
        assert_eq!(
            address_hint("Login", of_organisation, "").as_deref(),
            Some("This name is kept for Tramed's own pages.")
        );
        assert_eq!(
            address_hint("!!!", of_project, "/acme").as_deref(),
            Some("A name needs at least one letter or digit.")
        );
    }

    #[test]
    fn an_empty_list_says_why_and_what_to_do() {
        let none = nothing_to_open(&[]).unwrap_or_default();
        assert!(none.contains("not in any organisation"), "{none}");
        assert!(none.contains("Create one below"), "{none}");
        let empty = groups(
            &[workspace(1, "Alpha", Role::Owner, &[])],
            Moment::from_unix_seconds(0),
        );
        let no_project = nothing_to_open(&empty).unwrap_or_default();
        assert!(no_project.contains("no project yet"), "{no_project}");
    }

    fn member(email: &str, role: Role, name: Option<&str>) -> Member {
        Member {
            email: email.to_owned(),
            role,
            name: name.map(str::to_owned),
        }
    }

    #[test]
    fn an_owner_may_remove_anyone_but_the_only_owner() {
        let members = [
            member("zoe@example.org", Role::Member, None),
            member("ada@example.org", Role::Owner, Some("ada")),
            member("bob@example.org", Role::Member, Some("bob")),
        ];
        let rows = people(&members, "ada@example.org", Role::Owner);
        let shown: Vec<(&str, &str, bool, bool)> = rows
            .iter()
            .map(|row| (row.email.as_str(), row.role, row.can_remove, row.you))
            .collect();
        assert_eq!(
            shown,
            [
                ("ada@example.org", "Owner", false, true),
                ("bob@example.org", "Member", true, false),
                ("zoe@example.org", "Member", true, false),
            ]
        );
        assert_eq!(rows[2].line, "Invited, has not signed in yet");
        assert_eq!(rows[1].line, "bob");
    }

    #[test]
    fn with_two_owners_either_can_be_removed_and_a_member_removes_nobody() {
        let members = [
            member("ada@example.org", Role::Owner, Some("ada")),
            member("grace@example.org", Role::Owner, Some("grace")),
            member("bob@example.org", Role::Member, Some("bob")),
        ];
        assert!(
            people(&members, "ada@example.org", Role::Owner)
                .iter()
                .all(|row| row.can_remove)
        );
        assert!(
            people(&members, "bob@example.org", Role::Member)
                .iter()
                .all(|row| !row.can_remove)
        );
    }
}
