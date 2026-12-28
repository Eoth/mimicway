// The data tables of a service: rows of texts under named columns, which a rule looks a value of the request up in
// (`Operator::InTable`) and answers with (`{{row.name}}`).
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Table {
    pub name: String,
    pub columns: Vec<String>,
    /// A row may be shorter than the columns: the cells it lacks are empty.
    #[serde(default)]
    pub rows: Vec<Vec<String>>,
    #[serde(skip)]
    index: Index,
}

/// For each column, the first row of each value, read once a rule asks for it: a request does not read every row.
#[derive(Debug, Default)]
struct Index(OnceLock<Vec<OnceLock<HashMap<String, usize>>>>);

/// The same table whether it was asked or not.
impl PartialEq for Index {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// Of a copy, which may be changed before it is asked.
impl Clone for Index {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// A row that a rule answers with.
#[derive(Debug, Clone, Copy)]
pub struct Row<'a> {
    table: &'a Table,
    at: usize,
}

impl<'a> Row<'a> {
    /// The cell under a column, empty when there is none.
    pub fn get(&self, column: &str) -> &'a str {
        let at = self.table.columns.iter().position(|name| name == column);
        at.map_or("", |at| self.table.cell(self.at, at))
    }
}

impl Table {
    pub fn new(name: &str, columns: Vec<String>, rows: Vec<Vec<String>>) -> Self {
        Self {
            name: name.to_string(),
            columns,
            rows,
            index: Index::default(),
        }
    }

    fn cell(&self, row: usize, column: usize) -> &str {
        self.rows[row].get(column).map_or("", String::as_str)
    }

    /// The first row whose cell under `column` is `value`.
    pub fn row(&self, column: &str, value: &str) -> Option<Row<'_>> {
        let column = self.columns.iter().position(|name| name == column)?;
        let of_columns = &self.index.0;
        let of_columns = of_columns.get_or_init(|| vec![OnceLock::new(); self.columns.len()]);
        let first = of_columns[column].get_or_init(|| {
            let mut first = HashMap::with_capacity(self.rows.len());
            for row in 0..self.rows.len() {
                let cell = self.cell(row, column);
                if !first.contains_key(cell) {
                    first.insert(cell.to_string(), row);
                }
            }
            first
        });
        let at = *first.get(value)?;
        Some(Row { table: self, at })
    }
}

/// The tables of a service, shared by its copies and by the requests that read them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tables(Arc<Vec<Table>>);

impl Tables {
    pub fn named(&self, name: &str) -> Option<&Table> {
        self.iter().find(|table| table.name == name)
    }
}

impl std::ops::Deref for Tables {
    type Target = [Table];

    fn deref(&self) -> &[Table] {
        &self.0
    }
}

impl From<Vec<Table>> for Tables {
    fn from(tables: Vec<Table>) -> Self {
        Self(Arc::new(tables))
    }
}

impl Serialize for Tables {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Tables {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(test)]
mod tests;
