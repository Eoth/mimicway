// The data tables of a service, or of a group for all its services: rows of texts under named columns, which a rule looks a value of the request up in
// (`Operator::InTable`) and answers with (`{{row.name}}`).
use super::{Group, MockConfig, Service};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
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

    /// An object of texts, one for each column.
    pub fn object(&self) -> serde_json::Map<String, serde_json::Value> {
        let cells = self.table.columns.iter().enumerate();
        cells
            .map(|(at, column)| (column.clone(), self.table.cell(self.at, at).into()))
            .collect()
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

    /// Each row, and what it says under `column`: an empty cell says nothing.
    pub fn rows_from(&self, column: &str) -> impl Iterator<Item = (Option<&str>, Row<'_>)> {
        let column = self.columns.iter().position(|name| name == column);
        (0..self.rows.len()).map(move |at| {
            let said = column.map(|column| self.cell(at, column));
            (
                said.filter(|cell| !cell.is_empty()),
                Row { table: self, at },
            )
        })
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
#[cfg_attr(test, derive(schemars::JsonSchema))]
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

/// The tables that a service reads: its own, then those of its group. One of its own hides one of the same name.
#[derive(Debug, Clone, Default)]
pub struct TablesInReach([Tables; 2]);

impl TablesInReach {
    pub fn new(service: &Service, group: Option<&Group>) -> Self {
        let of_group = group.map(|group| group.tables.clone());
        Self([service.tables.clone(), of_group.unwrap_or_default()])
    }

    /// Of a service in the configuration it is read from.
    pub fn of(service: &Service, config: &MockConfig) -> Self {
        let mut groups = config.groups.iter();
        let is_its_own = |group: &&Group| Some(&group.name) == service.group_name.as_ref();
        Self::new(service, groups.find(is_its_own))
    }

    /// Whether the table of that name is the one the service reads in another configuration: shared by both, as every
    /// change of something else leaves it.
    pub fn is_still(&self, name: &str, service: &Service, config: &MockConfig) -> bool {
        match (self.named(name), Self::of(service, config).named(name)) {
            (Some(was), Some(is)) => std::ptr::eq(was, is) || was == is,
            (was, is) => was.is_none() && is.is_none(),
        }
    }

    pub fn named(&self, name: &str) -> Option<&Table> {
        self.0.iter().find_map(|tables| tables.named(name))
    }
}

/// The tables a call of the rule tester comes with.
impl From<Tables> for TablesInReach {
    fn from(tables: Tables) -> Self {
        Self([tables, Tables::default()])
    }
}

#[cfg(test)]
mod tests;
