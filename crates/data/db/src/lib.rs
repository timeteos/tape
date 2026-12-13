//! Toasty on Tape's pinned Turso engine. The upstream driver targets Turso 0.8.
//! Models use SQLite's integer, text and blob storage classes. Native SQL can
//! use the same database for Turso-specific views, indexes and bulk operations.
//! Tables are `STRICT`; `bool` columns are declared `INTEGER` with a 0/1 CHECK.

use async_trait::async_trait;
use std::{borrow::Cow, sync::Arc};
use toasty::{Db, Error, ModelSet, Result};
pub use toasty_core::driver::operation::TransactionMode;
use toasty_core::{
    Schema,
    driver::{self, Capability, ConnectContext, ExecResponse, Operation, operation::RawSqlRet},
    schema::db::{AppliedMigration, Migration, Type},
    stmt::{Value, ValueRecord, ValueStream},
};
use toasty_sql::{Serializer, Statement};
use turso::Connection;

// SQLite's INTEGER PRIMARY KEY is a signed 64-bit rowid. Toasty uses
// width 4 to spell INTEGER in DDL, but the query types must stay 64-bit.
const CAPABILITY: Capability = Capability {
    max_auto_increment_integer_width: None,
    ..Capability::TURSO
};

pub async fn attach(conn: Arc<Connection>, models: ModelSet) -> Result<Db> {
    Db::builder()
        .models(models)
        .pool_health_check_interval(None)
        .build(Session(conn))
        .await
}

/// Create the model tables and ordinary indexes on the caller's transaction.
pub async fn create_tables(
    conn: &Connection,
    db: &Db,
    check: impl Fn(&str) -> Option<&'static str>,
) -> turso::Result<()> {
    let schema = &db.schema().db;
    let sql = Serializer::sqlite(schema);
    for table in &schema.tables {
        let mut create = Statement::create_table(table, &CAPABILITY);
        // STRICT tables have no BOOLEAN: store 0 or 1 in an INTEGER.
        let mut checks = Vec::new();
        if let Statement::CreateTable(ref mut create) = create {
            if let [key] = table.primary_key.columns.as_slice()
                && let Some(column) = create.columns.get_mut(key.index)
                && column.ty == Type::Integer(8)
            {
                column.ty = Type::Integer(4);
            }
            for column in &mut create.columns {
                if column.ty == Type::Boolean {
                    column.ty = Type::Integer(4);
                    checks.push(format!("\"{}\" IN (0, 1)", column.name));
                }
            }
        }
        let mut ddl = sql.serialize(&create);
        // Toasty's table model currently has no SQL CHECK constraints.
        checks.extend(check(&table.name).map(str::to_owned));
        let end = ddl.rfind(')').expect("CREATE TABLE column list");
        for predicate in checks {
            ddl.insert_str(end, &format!(", CHECK ({predicate})"));
        }
        let end = ddl.rfind(')').expect("CREATE TABLE column list") + 1;
        ddl.insert_str(end, " STRICT");
        conn.execute(&ddl, ()).await?;
        for index in table.indices.iter().filter(|index| !index.primary_key) {
            conn.execute(&sql.serialize(&Statement::create_index(index)), ())
                .await?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct Session(Arc<Connection>);

#[async_trait]
impl driver::Driver for Session {
    fn url(&self) -> Cow<'_, str> {
        "turso:".into()
    }
    fn capability(&self) -> &'static Capability {
        &CAPABILITY
    }
    fn max_connections(&self) -> Option<usize> {
        Some(1)
    }

    async fn connect(&self, _: &ConnectContext) -> Result<Box<dyn driver::Connection>> {
        Ok(Box::new(self.clone()))
    }

    async fn reset_db(&self) -> Result<()> {
        Err(no_migrations())
    }
}

#[async_trait]
impl driver::Connection for Session {
    async fn exec(&mut self, schema: &Arc<Schema>, op: Operation) -> Result<ExecResponse> {
        let serializer = Serializer::sqlite(&schema.db);
        let (sql, params, returns_rows) = match op {
            Operation::Insert(op) => {
                let statement = Statement::from(op.stmt);
                (
                    serializer.serialize(&statement),
                    op.params,
                    statement.returning_len().is_some(),
                )
            }
            Operation::QuerySql(op) => {
                let statement = Statement::from(op.stmt);
                (
                    serializer.serialize(&statement),
                    op.params,
                    statement.returning_len().is_some(),
                )
            }
            Operation::RawSql(op) => (op.sql, op.params, !matches!(op.ret, RawSqlRet::None)),
            Operation::Transaction(op) => (serializer.serialize_transaction(&op), vec![], false),
            _ => {
                return Err(Error::unsupported_feature(
                    "operation requires a SQL backend",
                ));
            }
        };
        let params = params
            .into_iter()
            .map(|param| match param.value {
                Value::Null => Ok(turso::Value::Null),
                Value::Bool(v) => Ok(turso::Value::Integer(i64::from(v))),
                Value::I64(v) => Ok(turso::Value::Integer(v)),
                Value::String(v) => Ok(turso::Value::Text(v)),
                Value::Bytes(v) => Ok(turso::Value::Blob(v)),
                _ => Err(Error::unsupported_feature(
                    "unsupported Tape model parameter type",
                )),
            })
            .collect::<Result<Vec<_>>>()?;
        let mut stmt = self
            .0
            .prepare_cached(&sql)
            .await
            .map_err(Error::driver_operation_failed)?;
        if !returns_rows {
            let count = stmt
                .execute(params)
                .await
                .map_err(Error::driver_operation_failed)?;
            return Ok(ExecResponse::count(count));
        }
        let mut rows = stmt
            .query(params)
            .await
            .map_err(Error::driver_operation_failed)?;
        let mut values = Vec::new();
        while let Some(row) = rows.next().await.map_err(Error::driver_operation_failed)? {
            let fields = (0..row.column_count())
                .map(|index| {
                    Ok(
                        match row
                            .get_value(index)
                            .map_err(Error::driver_operation_failed)?
                        {
                            turso::Value::Null => Value::Null,
                            turso::Value::Integer(v) => Value::I64(v),
                            turso::Value::Real(v) => Value::F64(v),
                            turso::Value::Text(v) => Value::String(v),
                            turso::Value::Blob(v) => Value::Bytes(v),
                        },
                    )
                })
                .collect::<Result<Vec<_>>>()?;
            values.push(ValueRecord::from_vec(fields).into());
        }
        Ok(ExecResponse::value_stream(ValueStream::from_vec(values)))
    }

    async fn push_schema(&mut self, _: &Schema) -> Result<()> {
        Err(no_migrations())
    }
    async fn applied_migrations(&mut self) -> Result<Vec<AppliedMigration>> {
        Err(no_migrations())
    }
    async fn apply_migration(&mut self, _: u64, _: &str, _: &Migration) -> Result<()> {
        Err(no_migrations())
    }
}

fn no_migrations() -> Error {
    Error::unsupported_feature("Tape initializes new databases and checks their schema version")
}

/// Initialize an empty file, or check that it belongs to this schema version.
pub async fn initialize(conn: &Connection, db: &Db, version: i64) -> Result<()> {
    let err = Error::driver_operation_failed;
    let tx = turso::transaction::Transaction::new_unchecked(
        conn,
        turso::transaction::TransactionBehavior::Immediate,
    )
    .await
    .map_err(err)?;
    let mut rows = tx.query("PRAGMA user_version", ()).await.map_err(err)?;
    let found: i64 = rows
        .next()
        .await
        .map_err(err)?
        .expect("user_version row")
        .get(0)
        .map_err(err)?;
    drop(rows);
    // SQLite also reports zero for a new file. Inspect its schema before
    // accepting version zero, including when opening a different Tape database.
    let mut empty = false;
    if found == 0 {
        let mut rows = tx
            .query("SELECT type, name FROM sqlite_schema", ())
            .await
            .map_err(err)?;
        let mut tables = Vec::new();
        empty = true;
        while let Some(row) = rows.next().await.map_err(err)? {
            empty = false;
            if row.get::<String>(0).map_err(err)? == "table" {
                tables.push(row.get::<String>(1).map_err(err)?);
            }
        }
        if !empty && version == 0 {
            for table in &db.schema().db.tables {
                if !tables.contains(&table.name) {
                    return Err(Error::driver_operation_failed(std::io::Error::other(
                        format!(
                            "unsupported database schema version 0: missing table {}",
                            table.name
                        ),
                    )));
                }
            }
        }
    }
    if empty {
        create_tables(&tx, db, |_| None).await.map_err(err)?;
        tx.execute(format!("PRAGMA user_version = {version}"), ())
            .await
            .map_err(err)?;
    } else if found != version {
        return Err(Error::driver_operation_failed(std::io::Error::other(
            format!("unsupported database schema version {found}, expected {version}"),
        )));
    }
    tx.commit().await.map_err(err)?;
    Ok(())
}
