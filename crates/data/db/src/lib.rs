//! Toasty on Tape's pinned Turso engine. The upstream driver targets Turso 0.7.
//! Models use SQLite's integer, text and blob storage classes. Native SQL can
//! use the same database for Turso-specific views, indexes and bulk operations.

use async_trait::async_trait;
use std::{borrow::Cow, sync::Arc};
use toasty::{Db, Error, ModelSet, Result};
pub use toasty_core::driver::operation::TransactionMode;
use toasty_core::{
    Schema,
    driver::{self, Capability, ConnectContext, ExecResponse, Operation, operation::RawSqlRet},
    schema::{
        db::{AppliedMigration, Migration, Type},
        diff,
    },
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
        create_table_ddl(conn, &sql, table, &check).await?;
    }
    Ok(())
}

/// Create one named model table and its ordinary indexes on the caller's
/// transaction, skipping any table or index that already exists.
pub async fn create_table_if_missing(
    conn: &Connection,
    db: &Db,
    name: &str,
    check: impl Fn(&str) -> Option<&'static str>,
) -> turso::Result<()> {
    let schema = &db.schema().db;
    let table = schema
        .tables
        .iter()
        .find(|table| table.name == name)
        .ok_or_else(|| turso::Error::Misuse(format!("unknown model table {name}")))?;
    let sql = Serializer::sqlite(schema);
    if !schema_object_exists(conn, "table", &table.name).await? {
        conn.execute(&table_create_ddl(&sql, table, &check), ())
            .await?;
    }
    for index in table.indices.iter().filter(|index| !index.primary_key) {
        if !schema_object_exists(conn, "index", &index.name).await? {
            conn.execute(&sql.serialize(&Statement::create_index(index)), ())
                .await?;
        }
    }
    Ok(())
}

async fn create_table_ddl(
    conn: &Connection,
    sql: &Serializer<'_>,
    table: &toasty_core::schema::db::Table,
    check: &impl Fn(&str) -> Option<&'static str>,
) -> turso::Result<()> {
    conn.execute(&table_create_ddl(sql, table, check), ())
        .await?;
    for index in table.indices.iter().filter(|index| !index.primary_key) {
        conn.execute(&sql.serialize(&Statement::create_index(index)), ())
            .await?;
    }
    Ok(())
}

fn table_create_ddl(
    sql: &Serializer<'_>,
    table: &toasty_core::schema::db::Table,
    check: &impl Fn(&str) -> Option<&'static str>,
) -> String {
    let mut create = Statement::create_table(table, &CAPABILITY);
    if let [key] = table.primary_key.columns.as_slice()
        && let Statement::CreateTable(ref mut create) = create
        && let Some(column) = create.columns.get_mut(key.index)
        && column.ty == Type::Integer(8)
    {
        column.ty = Type::Integer(4);
    }
    let mut ddl = sql.serialize(&create);
    // Toasty's table model currently has no SQL CHECK constraints.
    if let Some(predicate) = check(&table.name) {
        let end = ddl.rfind(')').expect("CREATE TABLE column list");
        ddl.insert_str(end, &format!(", CHECK ({predicate})"));
    }
    ddl
}

async fn schema_object_exists(conn: &Connection, kind: &str, name: &str) -> turso::Result<bool> {
    let mut rows = conn
        .query(
            "SELECT 1 FROM sqlite_schema WHERE type = ?1 AND name = ?2 LIMIT 1",
            [kind, name],
        )
        .await?;
    Ok(rows.next().await?.is_some())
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

    fn generate_migration(&self, diff: &diff::Schema<'_>) -> Migration {
        let statements = toasty_sql::MigrationStatement::from_diff(diff, &Capability::SQLITE);
        let sql = statements
            .iter()
            .map(|stmt| Serializer::sqlite(stmt.schema()).serialize(stmt.statement()))
            .collect::<Vec<_>>();
        Migration::new_sql_with_breakpoints(&sql)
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
    if found != version {
        let mut objects = tx
            .query("SELECT 1 FROM sqlite_schema LIMIT 1", ())
            .await
            .map_err(err)?;
        if found != 0 || objects.next().await.map_err(err)?.is_some() {
            return Err(Error::driver_operation_failed(std::io::Error::other(
                format!("unsupported database schema version {found}, expected {version}"),
            )));
        }
        drop(objects);
        create_tables(&tx, db, |_| None).await.map_err(err)?;
        tx.execute(format!("PRAGMA user_version = {version}"), ())
            .await
            .map_err(err)?;
    }
    tx.commit().await.map_err(err)?;
    Ok(())
}
