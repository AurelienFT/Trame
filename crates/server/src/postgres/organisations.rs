//! Organisations, members and the projects of an organisation in Postgres.

use postgres::Row;
use tramed_core::{Moment, StoreError};

use super::{Database, backend, from_db, get, to_db};
use crate::organisations::{
    DEFAULT_MAIN_BRANCH, DEFAULT_PLAY_AGAIN_AFTER_DAYS, Import, Member, Organisation,
    Organisations, ProjectInfo, Removal, Role,
};

fn role_code(role: Role) -> &'static str {
    match role {
        Role::Owner => "owner",
        Role::Member => "member",
    }
}

fn role_at(row: &Row, index: usize) -> Result<Role, StoreError> {
    match get::<String>(row, index)?.as_str() {
        "owner" => Ok(Role::Owner),
        "member" => Ok(Role::Member),
        other => Err(StoreError::Corrupt(format!("unknown role `{other}`"))),
    }
}

/// What [`project_at`] reads, and from where: a project and, if it was
/// moved here from a local database, by whom and when.
pub(super) const PROJECT_COLUMNS: &str = "p.id, n.name, p.organisation, i.imported_by,
     floor(extract(epoch FROM i.imported_at))::bigint, n.address, n.main_branch, n.play_again_after_days
     FROM projects p JOIN project_names n ON n.project = p.id
     LEFT JOIN project_imports i ON i.project = p.id";

/// Whether the database refused a row because its address is taken.
pub(super) fn address_taken(error: &postgres::Error) -> bool {
    error.code() == Some(&postgres::error::SqlState::UNIQUE_VIOLATION)
        && error
            .as_db_error()
            .and_then(postgres::error::DbError::constraint)
            .is_some_and(|constraint| constraint.ends_with("_address_unique"))
}

pub(super) fn project_at(row: &Row) -> Result<ProjectInfo, StoreError> {
    let by: Option<String> = get(row, 3)?;
    let at: Option<i64> = get(row, 4)?;
    let imported = match (by, at) {
        (Some(by), Some(at)) => Some(Import {
            by,
            at: Moment::from_unix_seconds(from_db(at)?),
        }),
        _ => None,
    };
    Ok(ProjectInfo {
        id: from_db(get(row, 0)?)?,
        name: get(row, 1)?,
        organisation: from_db(get(row, 2)?)?,
        address: get(row, 5)?,
        main_branch: get(row, 6)?,
        play_again_after_days: get::<Option<i32>>(row, 7)?
            .map(u32::try_from)
            .transpose()
            .map_err(|_| StoreError::Corrupt("a negative number of days".into()))?,
        imported,
    })
}

impl Organisations for Database {
    fn create(
        &self,
        name: &str,
        address: &str,
        owner: &str,
    ) -> Result<Option<Organisation>, StoreError> {
        let mut client = self.connect()?;
        let mut tx = client.transaction().map_err(backend)?;
        let row = match tx.query_one(
            "INSERT INTO organisations (name, address) VALUES ($1, $2)
             RETURNING id, name, address",
            &[&name, &address],
        ) {
            Ok(row) => row,
            Err(e) if address_taken(&e) => return Ok(None),
            Err(e) => return Err(backend(e)),
        };
        let id: i64 = get(&row, 0)?;
        tx.execute(
            "INSERT INTO memberships (organisation, email, role) VALUES ($1, $2, 'owner')",
            &[&id, &owner],
        )
        .map_err(backend)?;
        tx.commit().map_err(backend)?;
        Ok(Some(Organisation {
            id: from_db(id)?,
            name: get(&row, 1)?,
            address: get(&row, 2)?,
        }))
    }

    fn of(&self, email: &str) -> Result<Vec<(Organisation, Role)>, StoreError> {
        self.connect()?
            .query(
                "SELECT o.id, o.name, m.role, o.address
                 FROM memberships m JOIN organisations o ON o.id = m.organisation
                 WHERE m.email = $1 ORDER BY o.id",
                &[&email],
            )
            .map_err(backend)?
            .iter()
            .map(|row| {
                let organisation = Organisation {
                    id: from_db(get(row, 0)?)?,
                    name: get(row, 1)?,
                    address: get(row, 3)?,
                };
                Ok((organisation, role_at(row, 2)?))
            })
            .collect()
    }

    fn role(&self, organisation: u64, email: &str) -> Result<Option<Role>, StoreError> {
        self.connect()?
            .query_opt(
                "SELECT role FROM memberships WHERE organisation = $1 AND email = $2",
                &[&to_db(organisation)?, &email],
            )
            .map_err(backend)?
            .map(|row| role_at(&row, 0))
            .transpose()
    }

    fn members(&self, organisation: u64) -> Result<Vec<Member>, StoreError> {
        self.connect()?
            .query(
                "SELECT m.email, m.role, u.name
                 FROM memberships m LEFT JOIN users u ON u.email = m.email
                 WHERE m.organisation = $1
                 ORDER BY (m.role = 'owner') DESC, m.email",
                &[&to_db(organisation)?],
            )
            .map_err(backend)?
            .iter()
            .map(|row| {
                Ok(Member {
                    email: get(row, 0)?,
                    role: role_at(row, 1)?,
                    name: get(row, 2)?,
                })
            })
            .collect()
    }

    fn invite(&self, organisation: u64, email: &str) -> Result<(), StoreError> {
        self.connect()?
            .execute(
                "INSERT INTO memberships (organisation, email, role) VALUES ($1, $2, $3)
                 ON CONFLICT (organisation, email) DO NOTHING",
                &[&to_db(organisation)?, &email, &role_code(Role::Member)],
            )
            .map(drop)
            .map_err(backend)
    }

    fn remove(&self, organisation: u64, email: &str) -> Result<Removal, StoreError> {
        let organisation = to_db(organisation)?;
        let mut client = self.connect()?;
        let mut tx = client.transaction().map_err(backend)?;
        // Two owners removing each other at the same moment take turns
        // here, so one of them finds they are the last.
        tx.execute(
            "SELECT 1 FROM organisations WHERE id = $1 FOR UPDATE",
            &[&organisation],
        )
        .map_err(backend)?;
        let found = tx
            .query_opt(
                "SELECT role FROM memberships WHERE organisation = $1 AND email = $2",
                &[&organisation, &email],
            )
            .map_err(backend)?;
        let Some(found) = found else {
            return Ok(Removal::NotAMember);
        };
        if role_at(&found, 0)? == Role::Owner {
            let owners: i64 = get(
                &tx.query_one(
                    "SELECT COUNT(*) FROM memberships
                     WHERE organisation = $1 AND role = 'owner'",
                    &[&organisation],
                )
                .map_err(backend)?,
                0,
            )?;
            if owners <= 1 {
                return Ok(Removal::LastOwner);
            }
        }
        tx.execute(
            "DELETE FROM memberships WHERE organisation = $1 AND email = $2",
            &[&organisation, &email],
        )
        .map_err(backend)?;
        tx.commit().map_err(backend)?;
        Ok(Removal::Removed)
    }
}

impl Database {
    /// Adds an empty project to an organisation.
    pub fn create_project_in(
        &self,
        organisation: u64,
        name: &str,
        address: &str,
    ) -> Result<Option<ProjectInfo>, StoreError> {
        let organisation = to_db(organisation)?;
        let mut client = self.connect()?;
        let mut client = client.transaction().map_err(backend)?;
        let known = client
            .query_opt(
                "SELECT 1 FROM organisations WHERE id = $1",
                &[&organisation],
            )
            .map_err(backend)?;
        if known.is_none() {
            return Err(StoreError::NotFound {
                what: "organisation",
                id: from_db(organisation)?,
            });
        }
        let row = client
            .query_one(
                "INSERT INTO projects (organisation, name) VALUES ($1, $2) RETURNING id",
                &[&organisation, &name],
            )
            .map_err(backend)?;
        let id: i64 = get(&row, 0)?;
        match client.execute(
            "INSERT INTO project_names (project, organisation, name, address)
             VALUES ($1, $2, $3, $4)",
            &[&id, &organisation, &name, &address],
        ) {
            Ok(_) => {}
            // The project's row goes away with the transaction.
            Err(e) if address_taken(&e) => return Ok(None),
            Err(e) => return Err(backend(e)),
        }
        client.commit().map_err(backend)?;
        Ok(Some(ProjectInfo {
            id: from_db(id)?,
            name: name.to_owned(),
            organisation: from_db(organisation)?,
            address: address.to_owned(),
            main_branch: DEFAULT_MAIN_BRANCH.to_owned(),
            play_again_after_days: Some(DEFAULT_PLAY_AGAIN_AFTER_DAYS),
            imported: None,
        }))
    }

    /// Says after how many days a proof is due to be played again.
    pub fn set_play_again_after_of(
        &self,
        project: u64,
        days: Option<u32>,
    ) -> Result<(), StoreError> {
        let days = days
            .map(i32::try_from)
            .transpose()
            .map_err(|_| StoreError::Corrupt("too many days".into()))?;
        let changed = self
            .connect()?
            .execute(
                "UPDATE project_names SET play_again_after_days = $2 WHERE project = $1",
                &[&to_db(project)?, &days],
            )
            .map_err(backend)?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                what: "project",
                id: project,
            });
        }
        Ok(())
    }

    /// Says which branch decides the state of the project's criteria.
    pub fn set_main_branch_of(&self, project: u64, branch: &str) -> Result<(), StoreError> {
        let changed = self
            .connect()?
            .execute(
                "UPDATE project_names SET main_branch = $2 WHERE project = $1",
                &[&to_db(project)?, &branch],
            )
            .map_err(backend)?;
        if changed == 0 {
            return Err(StoreError::NotFound {
                what: "project",
                id: project,
            });
        }
        Ok(())
    }

    /// The projects of an organisation, oldest first.
    pub fn projects_in(&self, organisation: u64) -> Result<Vec<ProjectInfo>, StoreError> {
        self.connect()?
            .query(
                &format!("SELECT {PROJECT_COLUMNS} WHERE p.organisation = $1 ORDER BY p.id"),
                &[&to_db(organisation)?],
            )
            .map_err(backend)?
            .iter()
            .map(project_at)
            .collect()
    }

    /// The project, if it exists and belongs to an organisation.
    pub fn find_project(&self, project: u64) -> Result<Option<ProjectInfo>, StoreError> {
        self.connect()?
            .query_opt(
                &format!("SELECT {PROJECT_COLUMNS} WHERE p.id = $1"),
                &[&to_db(project)?],
            )
            .map_err(backend)?
            .map(|row| project_at(&row))
            .transpose()
    }
}
