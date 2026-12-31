pub struct StoredData;

impl StoredData {
    pub fn is_script(file: &str) -> bool {
        std::path::Path::new(file)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("sql"))
            && file.split('/').any(|part| part.contains("migration"))
    }

    pub fn changed_by<'a>(scripts: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<&'a str> {
        scripts
            .into_iter()
            .filter(|(file, sql)| Self::is_script(file) && deletes_or_converts(sql))
            .map(|(file, _)| file)
            .collect()
    }
}

fn deletes_or_converts(sql: &str) -> bool {
    let without_comments: String = sql
        .lines()
        .map(|line| line.split("--").next().unwrap_or(line))
        .collect::<Vec<_>>()
        .join(" ");
    without_comments
        .split(';')
        .map(|statement| {
            statement
                .split_whitespace()
                .map(str::to_lowercase)
                .collect::<Vec<_>>()
                .join(" ")
        })
        .any(|statement| deletes_or_converts_one(&statement))
}

fn deletes_or_converts_one(statement: &str) -> bool {
    const BEGINNINGS: [&str; 6] = [
        "drop table",
        "drop schema",
        "drop database",
        "delete from",
        "truncate",
        "update ",
    ];
    BEGINNINGS
        .iter()
        .any(|beginning| statement.starts_with(beginning))
        || statement.contains(" drop column ")
        || (statement.starts_with("alter table")
            && statement.contains(" alter column ")
            && statement.contains(" type "))
}

#[cfg(test)]
mod tests {
    use super::StoredData;

    const MIGRATION: &str = "crates/backend/adapters/sqlite/migrations/0045_x.sql";

    fn changed(sql: &str) -> Vec<&str> {
        StoredData::changed_by([(MIGRATION, sql)])
    }

    #[test]
    fn work_that_only_adds_to_stored_data_changes_none() {
        assert_eq!(
            changed(
                "CREATE TABLE notes (id TEXT PRIMARY KEY);\n\
                 ALTER TABLE items ADD COLUMN note TEXT;\n\
                 CREATE INDEX notes_id ON notes (id);\n\
                 INSERT INTO notes (id) VALUES ('a');"
            ),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn work_that_deletes_or_converts_stored_data_is_found() {
        for sql in [
            "DROP TABLE notes;",
            "ALTER TABLE items DROP COLUMN note;",
            "alter table items\n  drop column note;",
            "DELETE FROM items WHERE done = 1;",
            "TRUNCATE notes;",
            "UPDATE items SET level = 'standard';",
            "ALTER TABLE items ALTER COLUMN at TYPE BIGINT;",
            "CREATE TABLE a (id TEXT);\nDROP TABLE b;",
        ] {
            assert_eq!(changed(sql), [MIGRATION], "{sql}");
        }
    }

    #[test]
    fn a_comment_or_a_file_that_is_no_migration_says_nothing() {
        assert_eq!(
            changed("-- DROP TABLE notes;\nCREATE TABLE a (id TEXT);"),
            Vec::<&str>::new()
        );
        assert_eq!(
            StoredData::changed_by([("docs/example.sql", "DROP TABLE a;")]),
            Vec::<&str>::new()
        );
        assert_eq!(
            StoredData::changed_by([("db/migrations/readme.txt", "DROP TABLE a;")]),
            Vec::<&str>::new()
        );
    }
}
