//! `StateStore` on Postgres: the state service's documents.
//!
//! Adapter crate: implements ports and holds no business rules.
#![forbid(unsafe_code)]

use std::error::Error;

use native_tls::TlsConnector;
use postgres_native_tls::MakeTlsConnector;
use qordia_core::describe;
use qordia_types::state_v1::StateDocument;
use qordia_workspace::{Etag, Expected, Key, Page, Place, StateStore, StoreError, Stored, encode};
use r2d2_postgres::PostgresConnectionManager;
use r2d2_postgres::r2d2::{Pool, PooledConnection};

type Manager = PostgresConnectionManager<MakeTlsConnector>;

/// Creates the table. Keys sort by their bytes, as the port asks.
const TABLE: &str = r#"
    CREATE TABLE IF NOT EXISTS documents (
        place text COLLATE "C" NOT NULL,
        key text COLLATE "C" NOT NULL,
        etag text NOT NULL,
        document text NOT NULL,
        PRIMARY KEY (place, key)
    )"#;

/// Documents in a Postgres database.
#[derive(Clone)]
pub struct PostgresStore(Pool<Manager>);

impl PostgresStore {
    /// The store in the database at `url`, such as `postgres://user:password@host/database`.
    ///
    /// # Errors
    ///
    /// [`StoreError::Unavailable`] when the database cannot be reached, or the table not made.
    pub fn open(url: &str) -> Result<Self, StoreError> {
        let config = url.parse().map_err(|error| unavailable(&error))?;
        let tls = TlsConnector::new().map_err(|error| unavailable(&error))?;
        let manager = Manager::new(config, MakeTlsConnector::new(tls));
        let store = Self(Pool::new(manager).map_err(|error| unavailable(&error))?);
        let made = store.connection()?.batch_execute(TABLE);
        made.map_err(|error| unavailable(&error))?;
        Ok(store)
    }

    fn connection(&self) -> Result<PooledConnection<Manager>, StoreError> {
        self.0.get().map_err(|error| unavailable(&error))
    }
}

fn unavailable(error: &(dyn Error + 'static)) -> StoreError {
    StoreError::Unavailable(describe(error))
}

impl StateStore for PostgresStore {
    fn write(
        &self,
        place: &Place,
        key: &Key,
        document: &StateDocument,
        expected: &Expected,
    ) -> Result<Etag, StoreError> {
        const CREATE: &str = "
            INSERT INTO documents (place, key, etag, document)
            VALUES ($1, $2, gen_random_uuid(), $3)
            ON CONFLICT DO NOTHING RETURNING etag";
        const REPLACE: &str = "
            UPDATE documents SET etag = gen_random_uuid(), document = $3
            WHERE place = $1 AND key = $2 AND etag = $4 RETURNING etag";
        let (place, document) = (place.to_string(), encode(document)?);
        let mut connection = self.connection()?;
        let row = match expected {
            Expected::Absent => connection.query_opt(CREATE, &[&place, &key.as_str(), &document]),
            Expected::Is(Etag(etag)) => {
                connection.query_opt(REPLACE, &[&place, &key.as_str(), &document, etag])
            }
        };
        let row = row.map_err(|error| unavailable(&error))?;
        let etag = row.map(|row| Etag(row.get(0)));
        etag.ok_or(StoreError::Stale)
    }

    fn read(&self, place: &Place, key: &Key) -> Result<Option<Stored>, StoreError> {
        const SQL: &str = "SELECT etag, document FROM documents WHERE place = $1 AND key = $2";
        let row = self
            .connection()?
            .query_opt(SQL, &[&place.to_string(), &key.as_str()])
            .map_err(|error| unavailable(&error))?;
        row.map(|row| Stored::read(Etag(row.get(0)), row.get::<_, &str>(1).as_bytes()))
            .transpose()
    }

    fn remove(&self, place: &Place, key: &Key, expected: &Etag) -> Result<(), StoreError> {
        const SQL: &str = "DELETE FROM documents WHERE place = $1 AND key = $2 AND etag = $3";
        let removed = self
            .connection()?
            .execute(SQL, &[&place.to_string(), &key.as_str(), &expected.0])
            .map_err(|error| unavailable(&error))?;
        if removed == 0 {
            return Err(StoreError::Stale);
        }
        Ok(())
    }

    fn list(&self, place: &Place, after: Option<&Key>) -> Result<Page, StoreError> {
        const SQL: &str = "
            SELECT key, etag FROM documents WHERE place = $1 AND key > $2 ORDER BY key LIMIT $3";
        let after = after.map_or("", Key::as_str);
        let rows = self
            .connection()?
            .query(SQL, &[&place.to_string(), &after, &Page::rows()])
            .map_err(|error| unavailable(&error))?;
        let entries = rows
            .iter()
            .map(|row| Ok((Key::stored(row.get(0))?, Etag(row.get(1)))));
        Ok(Page::cut(entries.collect::<Result<_, StoreError>>()?))
    }
}

#[cfg(test)]
mod tests {
    use qordia_workspace::PlatformId;
    use qordia_workspace::fakes::check_store;

    use super::*;

    /// Needs a database, at `QORDIA_TEST_DATABASE`. Without one, only the CI job for the state
    /// service runs it.
    #[test]
    #[ignore = "needs a Postgres database"]
    fn a_database_is_a_store() {
        let url = std::env::var("QORDIA_TEST_DATABASE").unwrap();
        let store = PostgresStore::open(&url).unwrap();
        let mut connection = store.connection().unwrap();
        connection
            .batch_execute("DELETE FROM documents WHERE place LIKE 'test/%'")
            .unwrap();
        check_store(&store, &PlatformId::parse("test").unwrap()).unwrap();
    }

    #[test]
    fn a_database_that_is_not_there_is_an_error() {
        let error = PostgresStore::open("not a url").err().unwrap();
        assert!(matches!(error, StoreError::Unavailable(_)));
    }
}
