use rusqlite::Connection;

/// What the modules that store data rely on, whatever version is built in.
#[test]
fn the_built_in_sqlite_has_full_text_search_json_and_write_ahead_logs() {
    let folder = std::env::temp_dir().join(format!("gf-library-sqlite-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let data = Connection::open(folder.join("资料.db")).unwrap();
    let mode: String = data
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "wal");
    // Three characters are the least that this tokenizer finds.
    data.execute_batch(
        "CREATE VIRTUAL TABLE text USING fts5(body, tokenize = 'trigram');
         INSERT INTO text VALUES ('秋季画册的印刷预算');",
    )
    .unwrap();
    let found: i64 = data
        .query_row(
            "SELECT count(*) FROM text WHERE text MATCH '印刷预'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(found, 1);
    let name: String = data
        .query_row("SELECT '{\"name\":\"标签\"}' ->> 'name'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(name, "标签");
    drop(data);
    std::fs::remove_dir_all(folder).unwrap();
}
