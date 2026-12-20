//! Minimal DB helper for M0-05 verify branch (DO NOT MERGE).

use std::future::Future;
use std::pin::Pin;

use kernel::AppError;
use sqlx::{PgConnection, PgPool};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Clone, Debug)]
pub struct Db(PgPool);

impl Db {
    pub fn from_pool(pool: PgPool) -> Self {
        Self(pool)
    }

    pub fn pool(&self) -> &PgPool {
        &self.0
    }
}

pub async fn with_tx<T, F>(db: &Db, f: F) -> Result<T, AppError>
where
    F: for<'c> FnOnce(&'c mut PgConnection) -> BoxFuture<'c, Result<T, AppError>>,
{
    let mut tx = db
        .0
        .begin()
        .await
        .map_err(|e| AppError::internal(e.into()))?;
    match f(&mut tx).await {
        Ok(val) => {
            tx.commit()
                .await
                .map_err(|e| AppError::internal(e.into()))?;
            Ok(val)
        }
        Err(err) => {
            let _ = tx.rollback().await;
            Err(err)
        }
    }
}
