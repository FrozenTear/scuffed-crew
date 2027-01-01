//! Every row of every table as stored, for the vacuum copy. Nothing is read
//! into this version's types, so the copy keeps the fields, rows and tables
//! of a later version, and rows this version cannot read.

use std::collections::BTreeMap;

use surrealdb_types::Value;

use super::LocalStore;

/// The rows of each table that has any, by table name.
#[cfg_attr(test, derive(Debug, PartialEq))]
pub(super) struct RawRows(BTreeMap<String, Vec<Value>>);

impl RawRows {
    pub(super) fn count(&self, table: &str) -> usize {
        self.0.get(table).map_or(0, Vec::len)
    }

    /// Row count per table: what a copy is checked against.
    pub(super) fn counts(&self) -> BTreeMap<&str, usize> {
        self.0
            .iter()
            .map(|(table, rows)| (table.as_str(), rows.len()))
            .collect()
    }

    pub(super) fn rows(&self) -> impl Iterator<Item = &Value> {
        self.0.values().flatten()
    }
}

impl LocalStore {
    pub(super) async fn raw_rows(
        &self,
    ) -> Result<RawRows, Box<dyn std::error::Error + Send + Sync>> {
        let mut info = self.db().await.query("INFO FOR DB").await?.check()?;
        let info: Value = info.take(0)?;
        let Value::Object(tables) = info.get("tables") else {
            return Err("the store did not list its tables".into());
        };
        let mut out = BTreeMap::new();
        for table in tables.keys() {
            let rows: Vec<Value> = self
                .db()
                .await
                .query("SELECT * FROM type::table($table)")
                .bind(("table", table.clone()))
                .await?
                .take(0)?;
            if !rows.is_empty() {
                out.insert(table.clone(), rows);
            }
        }
        Ok(RawRows(out))
    }

    /// Store one copied row under its own record id, so `mark_synced` and
    /// `UPDATE $id` still hit the same row after a swap. A table this version
    /// does not know is created with its first row.
    pub(super) async fn put_raw_row(
        &self,
        row: &Value,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let _rev = self.rev_guard();
        let mut row = row.clone();
        let id @ Value::RecordId(_) = row.remove("id") else {
            return Err("compact copy: a row has no record id".into());
        };
        self.write("UPSERT $rid CONTENT $row RETURN NONE")
            .bind(("rid", id))
            .bind(("row", row))
            .await?;
        Ok(())
    }
}
