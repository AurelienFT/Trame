//! The first page: which project to open.

use trame_api::organisation::Role;

use crate::data::server::Workspace;

/// A project the person can open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Its number on the server.
    pub id: u64,
    /// Its name.
    pub name: String,
}

/// An organisation and the projects to choose from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    /// The organisation's name.
    pub organisation: String,
    /// The person's part in it, in plain words.
    pub role: &'static str,
    /// Its projects, by name.
    pub projects: Vec<Choice>,
}

/// The organisations the person belongs to, by name, each with its
/// projects by name. An organisation without a project is kept: it is
/// where a first project will go.
pub fn groups(workspaces: &[Workspace]) -> Vec<Group> {
    let mut groups: Vec<Group> = workspaces
        .iter()
        .map(|workspace| {
            let mut projects: Vec<Choice> = workspace
                .projects
                .iter()
                .map(|project| Choice {
                    id: project.id,
                    name: project.name.clone(),
                })
                .collect();
            projects.sort_by_key(|project| (project.name.to_lowercase(), project.id));
            Group {
                organisation: workspace.membership.organisation.name.clone(),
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

/// What to say when there is nothing to open. `None` when there is.
pub fn nothing_to_open(groups: &[Group]) -> Option<&'static str> {
    if groups.is_empty() {
        Some(
            "You are not in any organisation yet. Ask someone to invite the address you \
             signed in with.",
        )
    } else if groups.iter().all(|group| group.projects.is_empty()) {
        Some("There is no project yet. Creating one from here is not possible yet.")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use trame_api::organisation::{Membership, Organisation, Project};

    use super::*;

    fn workspace(id: u64, name: &str, role: Role, projects: &[(u64, &str)]) -> Workspace {
        Workspace {
            membership: Membership {
                organisation: Organisation {
                    id,
                    name: name.to_owned(),
                },
                role,
            },
            projects: projects
                .iter()
                .map(|(project, name)| Project {
                    id: *project,
                    name: (*name).to_owned(),
                    organisation: id,
                })
                .collect(),
        }
    }

    #[test]
    fn organisations_and_projects_are_listed_by_name() {
        let listed = groups(&[
            workspace(2, "zeta", Role::Member, &[(7, "web"), (3, "API")]),
            workspace(1, "Alpha", Role::Owner, &[]),
        ]);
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
    fn an_empty_list_says_why_and_what_to_do() {
        let none = nothing_to_open(&[]).unwrap_or_default();
        assert!(none.contains("not in any organisation"), "{none}");
        let empty = groups(&[workspace(1, "Alpha", Role::Owner, &[])]);
        let no_project = nothing_to_open(&empty).unwrap_or_default();
        assert!(no_project.contains("no project yet"), "{no_project}");
    }
}
