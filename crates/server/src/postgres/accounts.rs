//! Accounts and credentials in Postgres.

use tramed_core::StoreError;

use super::{Database, backend, from_db, get, to_db};
use crate::accounts::{
    Accounts, CODE_MINUTES, Caller, Digest, MAX_WAITING_CODES, Person, SESSION_DAYS, first_name_for,
};

impl Accounts for Database {
    fn keep_sign_in_code(&self, email: &str, code: &Digest) -> Result<bool, StoreError> {
        let mut client = self.connect()?;
        let mut tx = client.transaction().map_err(backend)?;
        // Codes nobody used are not kept.
        tx.execute("DELETE FROM sign_in_codes WHERE expires_at <= now()", &[])
            .map_err(backend)?;
        // Two requests at once may both pass this count: the limit is
        // against a flood, not an exact quota.
        let waiting: i64 = get(
            &tx.query_one(
                "SELECT count(*) FROM sign_in_codes WHERE email = $1",
                &[&email],
            )
            .map_err(backend)?,
            0,
        )?;
        if usize::try_from(waiting).unwrap_or(usize::MAX) >= MAX_WAITING_CODES {
            return Ok(false);
        }
        tx.execute(
            &format!(
                "INSERT INTO sign_in_codes (digest, email, expires_at)
                 VALUES ($1, $2, now() + interval '{CODE_MINUTES} minutes')"
            ),
            &[&code.as_bytes(), &email],
        )
        .map_err(backend)?;
        tx.commit().map_err(backend)?;
        Ok(true)
    }

    fn redeem_sign_in_code(
        &self,
        code: &Digest,
        session: &Digest,
    ) -> Result<Option<Person>, StoreError> {
        let mut client = self.connect()?;
        let mut tx = client.transaction().map_err(backend)?;
        // Removing the row is what makes a code usable once: of two
        // requests with the same code, only one gets the row back.
        let used = tx
            .query_opt(
                "DELETE FROM sign_in_codes WHERE digest = $1
                 RETURNING email, expires_at > now()",
                &[&code.as_bytes()],
            )
            .map_err(backend)?;
        let Some(used) = used else {
            return Ok(None);
        };
        let (email, in_time): (String, bool) = (get(&used, 0)?, get(&used, 1)?);
        if !in_time {
            tx.commit().map_err(backend)?;
            return Ok(None);
        }
        // The update that changes nothing is there so that the row comes
        // back whether the account is new or not.
        let row = tx
            .query_one(
                "INSERT INTO users (email, name) VALUES ($1, $2)
                 ON CONFLICT (email) DO UPDATE SET email = EXCLUDED.email
                 RETURNING id, name, email",
                &[&email, &first_name_for(&email)],
            )
            .map_err(backend)?;
        let person = Person {
            id: from_db(get(&row, 0)?)?,
            name: get(&row, 1)?,
            email: get(&row, 2)?,
        };
        tx.execute(
            &format!(
                "INSERT INTO credentials (digest, user_id, kind, expires_at)
                 VALUES ($1, $2, 'session', now() + interval '{SESSION_DAYS} days')"
            ),
            &[&session.as_bytes(), &to_db(person.id)?],
        )
        .map_err(backend)?;
        tx.commit().map_err(backend)?;
        Ok(Some(person))
    }

    fn add_token(&self, person: u64, label: &str, token: &Digest) -> Result<(), StoreError> {
        self.connect()?
            .execute(
                "INSERT INTO credentials (digest, user_id, kind, label)
                 VALUES ($1, $2, 'token', $3)",
                &[&token.as_bytes(), &to_db(person)?, &label],
            )
            .map(drop)
            .map_err(backend)
    }

    fn caller(&self, credential: &Digest) -> Result<Option<Caller>, StoreError> {
        let row = self
            .connect()?
            .query_opt(
                "SELECT c.kind, u.id, u.name, u.email
                 FROM credentials c JOIN users u ON u.id = c.user_id
                 WHERE c.digest = $1
                   AND c.revoked_at IS NULL
                   AND (c.expires_at IS NULL OR c.expires_at > now())",
                &[&credential.as_bytes()],
            )
            .map_err(backend)?;
        let Some(row) = row else {
            return Ok(None);
        };
        let kind: String = get(&row, 0)?;
        let person = Person {
            id: from_db(get(&row, 1)?)?,
            name: get(&row, 2)?,
            email: get(&row, 3)?,
        };
        match kind.as_str() {
            "session" => Ok(Some(Caller::Session(person))),
            "token" => Ok(Some(Caller::Token(person))),
            other => Err(StoreError::Corrupt(format!(
                "unknown kind of credential `{other}`"
            ))),
        }
    }

    fn revoke(&self, credential: &Digest) -> Result<(), StoreError> {
        self.connect()?
            .execute(
                "UPDATE credentials SET revoked_at = now()
                 WHERE digest = $1 AND revoked_at IS NULL",
                &[&credential.as_bytes()],
            )
            .map(drop)
            .map_err(backend)
    }
}
