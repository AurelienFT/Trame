//! Organisations, their members and their projects.
//!
//! A project belongs to one organisation. Whoever is a member of the
//! organisation can read and change its projects; nobody else can tell
//! that they exist.

use serde::{Deserialize, Serialize};

/// What a member may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Everything a member can, and inviting and removing people.
    Owner,
    /// Everything in the organisation's projects.
    Member,
}

/// Creates an organisation. Whoever creates it is its first owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewOrganisation {
    /// Its name.
    pub name: String,
}

/// An organisation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Organisation {
    /// Its number.
    pub id: u64,
    /// Its name.
    pub name: String,
    /// Its name in an address: `/<address>`. No two organisations share
    /// one. See [`crate::address`].
    pub address: String,
}

/// An organisation the caller belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Membership {
    /// The organisation.
    pub organisation: Organisation,
    /// What the caller may do in it.
    pub role: Role,
}

/// Someone in an organisation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    /// Their email address.
    pub email: String,
    /// What they may do.
    pub role: Role,
    /// The name of their account. Absent while they have never signed in:
    /// they were invited and have not come yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Names a person by their email address, to invite or remove them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByEmail {
    /// The address.
    pub email: String,
}

/// Creates a project in an organisation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewProject {
    /// Its name.
    pub name: String,
}

/// A project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// Its number.
    pub id: u64,
    /// Its name.
    pub name: String,
    /// The organisation it belongs to.
    pub organisation: u64,
    /// Its name in an address, after its organisation's:
    /// `/<organisation>/<address>`. No two projects of one organisation
    /// share one.
    pub address: String,
    /// The branch that decides the state of its criteria: only a test run
    /// on it records proofs.
    pub main_branch: String,
    /// After how many days a proof behind a "Done" is due to be played
    /// again. Absent when the project asks for no such reminder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub play_again_after_days: Option<u32>,
    /// Present when the project was moved to the server from a local
    /// database.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported: Option<Import>,
}

/// A project was moved to the server from a local database. Its facts
/// carry the authors and the dates they had there, not ones the server set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Import {
    /// The name of the person who moved it.
    pub by: String,
    /// When, in seconds since 1970.
    pub at: u64,
}

/// Where an address leads: `/<organisation>` or `/<organisation>/<project>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// The organisation, and what the caller may do in it.
    pub membership: Membership,
    /// The project, when the address names one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<Project>,
}
