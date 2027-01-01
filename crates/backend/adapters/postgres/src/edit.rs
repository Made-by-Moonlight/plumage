use plumage_kernel::{FieldChange, ItemEdit, ItemField};
use plumage_kernel::{PlumeName, UnixMillis};

use crate::row::{CorruptRow, bad_name};

#[derive(Debug, sqlx::FromRow)]
pub struct EditRow {
    item: String,
    number: i64,
    by_name: String,
    at: i64,
    field: String,
    was: String,
}

pub struct EditColumns<'a> {
    pub position: i64,
    pub field: &'static str,
    pub was: String,
    pub by: &'a str,
    pub at: i64,
}

pub fn field_column(field: ItemField) -> &'static str {
    match field {
        ItemField::Outcome => "outcome",
        ItemField::Checks => "checks",
        ItemField::Needs => "needs",
        ItemField::Paths => "paths",
        ItemField::OutOfScope => "out_of_scope",
        ItemField::Tags => "tags",
        ItemField::Reads => "reads",
        ItemField::Repo => "repo",
        ItemField::Level => "level",
        ItemField::Priority => "priority",
        ItemField::HoldForApproval => "hold_for_approval",
        ItemField::Project => "project",
    }
}

fn field_of(row: &str, raw: &str) -> Result<ItemField, CorruptRow> {
    match raw {
        "outcome" => Ok(ItemField::Outcome),
        "checks" => Ok(ItemField::Checks),
        "needs" => Ok(ItemField::Needs),
        "paths" => Ok(ItemField::Paths),
        "out_of_scope" => Ok(ItemField::OutOfScope),
        "tags" => Ok(ItemField::Tags),
        "reads" => Ok(ItemField::Reads),
        "repo" => Ok(ItemField::Repo),
        "level" => Ok(ItemField::Level),
        "priority" => Ok(ItemField::Priority),
        "hold_for_approval" => Ok(ItemField::HoldForApproval),
        "project" => Ok(ItemField::Project),
        other => Err(CorruptRow::EditField {
            row: row.to_owned(),
            field: other.to_owned(),
        }),
    }
}

impl<'a> EditColumns<'a> {
    pub fn of(edit: &'a ItemEdit) -> impl Iterator<Item = EditColumns<'a>> {
        (0_i64..)
            .zip(&edit.changes)
            .map(|(position, change)| EditColumns {
                position,
                field: field_column(change.field),
                was: match change.field {
                    ItemField::Outcome
                    | ItemField::Repo
                    | ItemField::Level
                    | ItemField::Priority
                    | ItemField::HoldForApproval
                    | ItemField::Project => change.was.concat(),
                    ItemField::Checks
                    | ItemField::Needs
                    | ItemField::Paths
                    | ItemField::OutOfScope
                    | ItemField::Tags
                    | ItemField::Reads => change.was.join("\n"),
                },
                by: edit.by.as_str(),
                at: edit.at.get(),
            })
    }
}

fn was_of(field: ItemField, raw: String) -> Vec<String> {
    if raw.is_empty() {
        return Vec::new();
    }
    match field {
        ItemField::Outcome
        | ItemField::Repo
        | ItemField::Level
        | ItemField::Priority
        | ItemField::HoldForApproval
        | ItemField::Project => vec![raw],
        ItemField::Checks
        | ItemField::Needs
        | ItemField::Paths
        | ItemField::OutOfScope
        | ItemField::Tags
        | ItemField::Reads => raw.split('\n').map(str::to_owned).collect(),
    }
}

pub fn into_edits(rows: Vec<EditRow>) -> Result<Vec<ItemEdit>, CorruptRow> {
    let mut edits: Vec<(i64, ItemEdit)> = Vec::new();
    for row in rows {
        let field = field_of(&row.item, &row.field)?;
        let change = FieldChange {
            field,
            was: was_of(field, row.was),
        };
        match edits.last_mut() {
            Some((number, edit)) if *number == row.number => edit.changes.push(change),
            Some(_) | None => edits.push((
                row.number,
                ItemEdit {
                    by: PlumeName::parse(&row.by_name).map_err(bad_name(&row.item, "by_name"))?,
                    at: UnixMillis::new(row.at),
                    changes: vec![change],
                },
            )),
        }
    }
    Ok(edits.into_iter().map(|(_, edit)| edit).collect())
}
