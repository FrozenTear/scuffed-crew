//! Tests of [`LocalStore::write`]: the error it returns, one transaction for
//! all its statements, the retry of a lost commit, and the guard that every
//! write in the crate goes through it.

use std::path::{Path, PathBuf};

use super::tests::snap;
use super::*;

async fn store_with_row() -> (tempfile::TempDir, LocalStore, surrealdb_types::RecordId) {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = LocalStore::open(dir.path()).await.expect("open store");
    store.insert_match(snap("s1", 1)).await.unwrap();
    let id = store.get_all_matches().await.unwrap()[0]
        .id
        .clone()
        .unwrap();
    (dir, store, id)
}

#[tokio::test]
async fn a_failed_statement_fails_the_whole_write_with_its_own_message() {
    let (_dir, store, id) = store_with_row().await;
    let sql = "UPDATE $id SET hero = 'Ana'; THROW 'disk trouble'; UPDATE $id SET hero = 'Mercy'";
    // What the callers did before: no error to see.
    assert!(store.db().await.query("THROW 'disk trouble'").await.is_ok());
    let err = store
        .write(sql)
        .bind(("id", id))
        .await
        .expect_err("the write failed");
    assert!(err.to_string().contains("disk trouble"), "{err}");
    let rows = store.get_all_matches().await.unwrap();
    assert_eq!(rows[0].hero, "Test", "the first statement is undone");
}

#[tokio::test]
async fn take_one_is_the_first_statement() {
    let (_dir, store, id) = store_with_row().await;
    let mut response = store
        .write("UPDATE $id SET hero = $hero RETURN VALUE hero;")
        .bind(("id", id))
        .bind(("hero", "Ana".to_string()))
        .await
        .unwrap();
    let heroes: Vec<String> = response.take(1).unwrap();
    assert_eq!(heroes, ["Ana"]);
}

/// The sync task, a capture and the event loop write the same rows. The
/// engine lets one of two commits win and refuses the other; without the
/// retry these increments are lost.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn writes_that_collide_all_land() {
    let (_dir, store, id) = store_with_row().await;
    let writers = (0..4).map(|_| {
        let (store, id) = (store.clone(), id.clone());
        tokio::spawn(async move {
            for _ in 0..10 {
                store
                    .write("UPDATE $id SET sync_rev = (sync_rev ?? 0) + 1")
                    .bind(("id", id.clone()))
                    .await
                    .expect("a lost commit is tried again");
            }
        })
    });
    for writer in writers.collect::<Vec<_>>() {
        writer.await.unwrap();
    }
    assert_eq!(store.get_all_matches().await.unwrap()[0].sync_rev, 40);
}

/// Every `.query(` in the crate is a `SELECT`, or checks its response in the
/// same statement. All other writes go through `write.rs`.
#[test]
fn every_write_goes_through_the_checked_helper() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let (mut seen, mut problems) = (0, Vec::new());
    for file in files {
        let name = file.strip_prefix(&src).unwrap().display().to_string();
        let test = name.contains("tests") || name == "storage/write.rs";
        if test {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        for (at, _) in text.match_indices(".query(") {
            let statement = rust_statement(&text[at..]);
            if statement.starts_with(".query(&[") {
                continue; // reqwest's query string
            }
            seen += 1;
            if unchecked_write(statement) {
                let line = text[..at].lines().count();
                problems.push(format!("{name}:{line}"));
            }
        }
    }
    assert!(seen > 15, "only {seen} queries found: the walk is broken");
    assert!(
        problems.is_empty(),
        "use LocalStore::write, a plain query hides statement errors: {problems:?}"
    );
}

/// `text` up to the `;` that ends the Rust statement, not one in a string.
fn rust_statement(text: &str) -> &str {
    let (mut in_string, mut escaped) = (false, false);
    for (at, c) in text.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => in_string = !in_string,
            ';' if !in_string => return &text[..at],
            _ => {}
        }
    }
    text
}

fn unchecked_write(statement: &str) -> bool {
    const WRITES: &[&str] = &[
        "UPDATE", "UPSERT", "CREATE", "DELETE", "INSERT", "RELATE", "DEFINE", "REMOVE",
    ];
    let writes = statement
        .split(|c: char| !c.is_ascii_alphabetic())
        .any(|word| WRITES.contains(&word));
    (writes || !statement.contains("\"SELECT ")) && !statement.contains(".check()")
}

#[test]
fn the_guard_sees_a_write_and_an_unknown_query() {
    assert!(unchecked_write(".query(\"UPDATE $id SET a = 1\").await?"));
    assert!(unchecked_write(".query(sql).await?"));
    assert!(!unchecked_write(".query(schema).await?.check()?"));
    assert!(!unchecked_write(".query(\"SELECT * FROM t\").await?"));
    let two = "db.query(\"SELECT * FROM t; UPDATE t SET a = 1\").await?";
    assert_eq!(rust_statement(&format!("{two}; next();")), two);
    assert!(unchecked_write(two));
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}
