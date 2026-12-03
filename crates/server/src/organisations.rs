//! Organisations: who may reach which project.
//!
//! A project belongs to one organisation. A member of the organisation can
//! do everything in its projects; an owner can also invite and remove
//! people (decision 0006). Finer roles come later.
//!
//! **A member is an email address.** A person proves an address is theirs
//! by signing in with it, so inviting someone is adding their address:
//! they are a member from then on, whether or not they have an account
//! yet. Nothing has to happen when they first sign in.

use tramed_api::organisation as wire;
use tramed_core::Moment;
use tramed_core::StoreError;

/// What a member may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Everything a member can, and inviting and removing people.
    Owner,
    /// Everything in the organisation's projects.
    Member,
}

impl From<Role> for wire::Role {
    fn from(role: Role) -> Self {
        match role {
            Role::Owner => Self::Owner,
            Role::Member => Self::Member,
        }
    }
}

/// An organisation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Organisation {
    /// Its number.
    pub id: u64,
    /// Its name.
    pub name: String,
    /// Its name in an address. No two organisations share one.
    pub address: String,
}

impl From<&Organisation> for wire::Organisation {
    fn from(organisation: &Organisation) -> Self {
        Self {
            id: organisation.id,
            name: organisation.name.clone(),
            address: organisation.address.clone(),
        }
    }
}

/// Someone in an organisation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Their email address.
    pub email: String,
    /// What they may do.
    pub role: Role,
    /// The name of their account, if they ever signed in.
    pub name: Option<String>,
}

impl From<&Member> for wire::Member {
    fn from(member: &Member) -> Self {
        Self {
            email: member.email.clone(),
            role: member.role.into(),
            name: member.name.clone(),
        }
    }
}

/// What happened when someone was to be removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// They are no longer a member.
    Removed,
    /// They were not a member.
    NotAMember,
    /// They are the only owner, and stay: an organisation nobody can
    /// manage would be stuck.
    LastOwner,
}

/// After how many days a new project's proofs are due to be played again.
pub const DEFAULT_PLAY_AGAIN_AFTER_DAYS: u32 = 30;

/// The branch a new project takes as the one that decides.
pub const DEFAULT_MAIN_BRANCH: &str = "main";

/// A project, as the organisation sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInfo {
    /// Its number.
    pub id: u64,
    /// Its name.
    pub name: String,
    /// The organisation it belongs to.
    pub organisation: u64,
    /// Its name in an address. No two projects of one organisation share
    /// one.
    pub address: String,
    /// The branch that decides the state of its criteria.
    pub main_branch: String,
    /// After how many days a proof behind a "Done" is due to be played
    /// again. `None`: no reminder.
    pub play_again_after_days: Option<u32>,
    /// Set when the project was moved here from a local database.
    pub imported: Option<Import>,
}

/// A project was moved here from a local database: its facts carry the
/// authors and the dates they had there, not ones the server set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Import {
    /// The name of the person who moved it.
    pub by: String,
    /// When.
    pub at: Moment,
}

impl From<&ProjectInfo> for wire::Project {
    fn from(project: &ProjectInfo) -> Self {
        Self {
            id: project.id,
            name: project.name.clone(),
            organisation: project.organisation,
            address: project.address.clone(),
            main_branch: project.main_branch.clone(),
            play_again_after_days: project.play_again_after_days,
            imported: project.imported.as_ref().map(|import| wire::Import {
                by: import.by.clone(),
                at: import.at.unix_seconds(),
            }),
        }
    }
}

/// Where the server keeps organisations and their members. Email addresses
/// are given trimmed and in lower case.
pub trait Organisations: Send + Sync + 'static {
    /// Adds an organisation whose first owner is `owner`. `None`, and
    /// nothing added, when another organisation has this address.
    fn create(
        &self,
        name: &str,
        address: &str,
        owner: &str,
    ) -> Result<Option<Organisation>, StoreError>;

    /// The organisations `email` belongs to, oldest first.
    fn of(&self, email: &str) -> Result<Vec<(Organisation, Role)>, StoreError>;

    /// What `email` may do in the organisation. `None` when they are not a
    /// member, or when there is no such organisation.
    fn role(&self, organisation: u64, email: &str) -> Result<Option<Role>, StoreError>;

    /// The members, owners first, then by address.
    fn members(&self, organisation: u64) -> Result<Vec<Member>, StoreError>;

    /// Makes `email` a member. Changes nothing if they already are one.
    fn invite(&self, organisation: u64, email: &str) -> Result<(), StoreError>;

    /// Removes `email`, unless they are the only owner.
    fn remove(&self, organisation: u64, email: &str) -> Result<Removal, StoreError>;
}
