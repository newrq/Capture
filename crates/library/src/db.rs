//! SQLite index of the library: everything the files themselves do not store.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{FileEntry, Item, ItemId, Kind, LibraryError, MetaEdit};

const SCHEMA_VERSION: i64 = 1;

const SCHEMA_V1: &str = "
CREATE TABLE items (
    id          INTEGER PRIMARY KEY,
    path        TEXT NOT NULL,
    path_key    TEXT NOT NULL UNIQUE,
    kind        INTEGER NOT NULL,
    title       TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    favorite    INTEGER NOT NULL DEFAULT 0,
    duration_ms INTEGER,
    width       INTEGER NOT NULL DEFAULT 0,
    height      INTEGER NOT NULL DEFAULT 0,
    size        INTEGER NOT NULL,
    modified_ms INTEGER NOT NULL,
    created_ms  INTEGER NOT NULL,
    thumb       TEXT,
    glow        BLOB,
    trashed     INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE tags (
    item_id INTEGER NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    tag     TEXT NOT NULL,
    PRIMARY KEY (item_id, tag)
);
";

const ITEM_COLUMNS: &str = "id, path, kind, title, description, favorite, duration_ms, width, height, \
     size, modified_ms, created_ms, thumb, glow";

pub struct Db {
    conn: Connection,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self, LibraryError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::prepare(conn)
    }

    pub fn open_in_memory() -> Result<Self, LibraryError> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(conn: Connection) -> Result<Self, LibraryError> {
        conn.pragma_update(None, "foreign_keys", true)?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version < 1 {
            conn.execute_batch(SCHEMA_V1)?;
            conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        }
        Ok(Self { conn })
    }

    pub fn schema_version(&self) -> Result<i64, LibraryError> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |row| row.get(0))?)
    }

    /// All items that are not in the recycle bin. Tags come in one query, not one per item:
    /// a large library is read on every rescan.
    pub fn items(&self) -> Result<Vec<Item>, LibraryError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {ITEM_COLUMNS} FROM items WHERE trashed = 0 ORDER BY id"
        ))?;
        let mut items = stmt
            .query_map([], read_item)?
            .collect::<Result<Vec<_>, _>>()?;
        let mut tags: HashMap<ItemId, Vec<String>> = HashMap::new();
        let mut stmt = self
            .conn
            .prepare_cached("SELECT item_id, tag FROM tags ORDER BY rowid")?;
        for row in stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
            let (id, tag) = row?;
            tags.entry(id).or_default().push(tag);
        }
        for item in &mut items {
            item.tags = tags.remove(&item.id).unwrap_or_default();
        }
        Ok(items)
    }

    pub fn item(&self, id: ItemId) -> Result<Option<Item>, LibraryError> {
        let item = self
            .conn
            .query_row(
                &format!("SELECT {ITEM_COLUMNS} FROM items WHERE id = ?1"),
                [id],
                read_item,
            )
            .optional()?;
        match item {
            Some(mut item) => {
                item.tags = self.tags(id)?;
                Ok(Some(item))
            }
            None => Ok(None),
        }
    }

    /// Adds a new file; its title is the file name without the extension.
    pub fn insert(&mut self, file: &FileEntry) -> Result<ItemId, LibraryError> {
        let title = file
            .path
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.conn.execute(
            "INSERT INTO items (path, path_key, kind, title, size, modified_ms, created_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                path_text(&file.path),
                path_key(&file.path),
                kind_code(file.kind),
                title,
                file.size as i64,
                file.modified_ms,
                file.created_ms,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// The item stored for a path (case does not matter) and whether it is in the recycle bin.
    pub fn find_by_path(&self, path: &Path) -> Result<Option<(ItemId, bool)>, LibraryError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, trashed FROM items WHERE path_key = ?1",
                [path_key(path)],
                |row| Ok((row.get(0)?, row.get::<_, bool>(1)?)),
            )
            .optional()?)
    }

    /// The file changed on disk: new size and time, media info and thumbnail must be rebuilt.
    pub fn touch(&mut self, id: ItemId, file: &FileEntry) -> Result<(), LibraryError> {
        self.conn.execute(
            "UPDATE items SET size = ?2, modified_ms = ?3, duration_ms = NULL, width = 0,
             height = 0, thumb = NULL, glow = NULL WHERE id = ?1",
            params![id, file.size as i64, file.modified_ms],
        )?;
        Ok(())
    }

    /// The file was renamed or moved; everything the user set stays.
    pub fn move_to(&mut self, id: ItemId, file: &FileEntry) -> Result<(), LibraryError> {
        self.conn.execute(
            "UPDATE items SET path = ?2, path_key = ?3, kind = ?4, size = ?5, modified_ms = ?6
             WHERE id = ?1",
            params![
                id,
                path_text(&file.path),
                path_key(&file.path),
                kind_code(file.kind),
                file.size as i64,
                file.modified_ms,
            ],
        )?;
        Ok(())
    }

    pub fn set_media(
        &mut self,
        id: ItemId,
        duration_ms: Option<u64>,
        width: u32,
        height: u32,
    ) -> Result<(), LibraryError> {
        self.conn.execute(
            "UPDATE items SET duration_ms = ?2, width = ?3, height = ?4 WHERE id = ?1",
            params![id, duration_ms.map(|ms| ms as i64), width, height],
        )?;
        Ok(())
    }

    pub fn set_thumb(
        &mut self,
        id: ItemId,
        thumb: &Path,
        glow: [[u8; 3]; 2],
    ) -> Result<(), LibraryError> {
        self.conn.execute(
            "UPDATE items SET thumb = ?2, glow = ?3 WHERE id = ?1",
            params![id, path_text(thumb), glow.concat()],
        )?;
        Ok(())
    }

    pub fn set_favorite(&mut self, id: ItemId, on: bool) -> Result<(), LibraryError> {
        self.conn.execute(
            "UPDATE items SET favorite = ?2 WHERE id = ?1",
            params![id, on],
        )?;
        Ok(())
    }

    /// Saves the clip settings panel. Tags are trimmed; empty and repeated tags are dropped.
    pub fn update_meta(&mut self, id: ItemId, edit: &MetaEdit) -> Result<(), LibraryError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE items SET title = ?2, description = ?3, favorite = ?4 WHERE id = ?1",
            params![id, edit.title, edit.description, edit.favorite],
        )?;
        tx.execute("DELETE FROM tags WHERE item_id = ?1", [id])?;
        let mut seen: Vec<&str> = Vec::new();
        for tag in edit.tags.iter().map(|t| t.trim()) {
            if !tag.is_empty() && !seen.contains(&tag) {
                seen.push(tag);
                tx.execute(
                    "INSERT INTO tags (item_id, tag) VALUES (?1, ?2)",
                    params![id, tag],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn set_trashed(&mut self, id: ItemId, trashed: bool) -> Result<(), LibraryError> {
        self.conn.execute(
            "UPDATE items SET trashed = ?2 WHERE id = ?1",
            params![id, trashed],
        )?;
        Ok(())
    }

    pub fn remove(&mut self, id: ItemId) -> Result<(), LibraryError> {
        self.conn.execute("DELETE FROM items WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Forgets items that were left in the recycle bin. Returns their ids.
    pub fn purge_trashed(&mut self) -> Result<Vec<ItemId>, LibraryError> {
        let ids = {
            let mut stmt = self
                .conn
                .prepare("SELECT id FROM items WHERE trashed = 1")?;
            stmt.query_map([], |row| row.get(0))?
                .collect::<Result<Vec<ItemId>, _>>()?
        };
        self.conn
            .execute("DELETE FROM items WHERE trashed = 1", [])?;
        Ok(ids)
    }

    fn tags(&self, id: ItemId) -> Result<Vec<String>, LibraryError> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT tag FROM tags WHERE item_id = ?1 ORDER BY rowid")?;
        Ok(stmt
            .query_map([id], |row| row.get(0))?
            .collect::<Result<Vec<String>, _>>()?)
    }
}

fn read_item(row: &Row<'_>) -> rusqlite::Result<Item> {
    let glow: Option<Vec<u8>> = row.get(13)?;
    Ok(Item {
        id: row.get(0)?,
        path: PathBuf::from(row.get::<_, String>(1)?),
        kind: if row.get::<_, i64>(2)? == 1 {
            Kind::Screenshot
        } else {
            Kind::Video
        },
        title: row.get(3)?,
        description: row.get(4)?,
        tags: Vec::new(),
        favorite: row.get(5)?,
        duration_ms: row.get::<_, Option<i64>>(6)?.map(|ms| ms.max(0) as u64),
        width: row.get(7)?,
        height: row.get(8)?,
        size: row.get::<_, i64>(9)?.max(0) as u64,
        modified_ms: row.get(10)?,
        created_ms: row.get(11)?,
        thumb: row.get::<_, Option<String>>(12)?.map(PathBuf::from),
        glow: glow.and_then(|bytes| {
            let b: [u8; 6] = bytes.try_into().ok()?;
            Some([[b[0], b[1], b[2]], [b[3], b[4], b[5]]])
        }),
    })
}

fn kind_code(kind: Kind) -> i64 {
    match kind {
        Kind::Video => 0,
        Kind::Screenshot => 1,
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Windows paths ignore case and accept both slashes.
pub(crate) fn path_key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/").to_lowercase()
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::{FileEntry, Kind, MetaEdit, kind_of};

    fn entry(path: &str, size: u64, modified_ms: i64) -> FileEntry {
        FileEntry {
            path: PathBuf::from(path),
            kind: kind_of(Path::new(path)).unwrap(),
            size,
            modified_ms,
            created_ms: modified_ms,
        }
    }

    fn edit(tags: &[&str]) -> MetaEdit {
        MetaEdit {
            title: "Clutch".into(),
            description: "1 vs 3".into(),
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            favorite: true,
        }
    }

    #[test]
    fn insert_uses_file_stem_as_title() {
        let mut db = Db::open_in_memory().unwrap();
        db.insert(&entry("C:/clips/Ace on B.mp4", 10, 5)).unwrap();
        let items = db.items().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "Ace on B");
        assert_eq!(items[0].kind, Kind::Video);
        assert_eq!(items[0].size, 10);
    }

    #[test]
    fn meta_edit_roundtrip() {
        let mut db = Db::open_in_memory().unwrap();
        let id = db.insert(&entry("C:/clips/a.mp4", 10, 5)).unwrap();
        db.update_meta(id, &edit(&[" clutch ", "", "clutch", "ranked"]))
            .unwrap();
        let item = db.item(id).unwrap().unwrap();
        assert_eq!(item.tags, ["clutch", "ranked"]);
        assert_eq!(item.title, "Clutch");
        assert_eq!(item.description, "1 vs 3");
        assert!(item.favorite);
    }

    #[test]
    fn touch_resets_media_but_keeps_meta() {
        let mut db = Db::open_in_memory().unwrap();
        let id = db.insert(&entry("C:/clips/a.mp4", 10, 5)).unwrap();
        db.set_media(id, Some(42_000), 1920, 1080).unwrap();
        db.set_thumb(id, Path::new("C:/thumbs/1.jpg"), [[1, 2, 3], [4, 5, 6]])
            .unwrap();
        db.update_meta(id, &edit(&["clutch"])).unwrap();

        db.touch(id, &entry("C:/clips/a.mp4", 20, 6)).unwrap();
        let item = db.item(id).unwrap().unwrap();
        assert_eq!(item.duration_ms, None);
        assert_eq!(item.thumb, None);
        assert_eq!(item.glow, None);
        assert_eq!(item.size, 20);
        assert_eq!(item.tags, ["clutch"]);
        assert_eq!(item.title, "Clutch");
    }

    #[test]
    fn media_and_thumb_are_stored() {
        let mut db = Db::open_in_memory().unwrap();
        let id = db.insert(&entry("C:/clips/a.mp4", 10, 5)).unwrap();
        db.set_media(id, Some(42_000), 1920, 1080).unwrap();
        db.set_thumb(id, Path::new("C:/thumbs/1.jpg"), [[1, 2, 3], [4, 5, 6]])
            .unwrap();
        let item = db.item(id).unwrap().unwrap();
        assert_eq!(item.duration_ms, Some(42_000));
        assert_eq!((item.width, item.height), (1920, 1080));
        assert_eq!(item.thumb.as_deref(), Some(Path::new("C:/thumbs/1.jpg")));
        assert_eq!(item.glow, Some([[1, 2, 3], [4, 5, 6]]));
    }

    #[test]
    fn move_keeps_meta() {
        let mut db = Db::open_in_memory().unwrap();
        let id = db.insert(&entry("C:/clips/a.mp4", 10, 5)).unwrap();
        db.update_meta(id, &edit(&["clutch"])).unwrap();
        db.move_to(id, &entry("C:/clips/b.mp4", 10, 5)).unwrap();
        let item = db.item(id).unwrap().unwrap();
        assert_eq!(item.path, PathBuf::from("C:/clips/b.mp4"));
        assert_eq!(item.tags, ["clutch"]);
        assert!(item.favorite);
    }

    #[test]
    fn trashed_items_are_hidden_and_restorable() {
        let mut db = Db::open_in_memory().unwrap();
        let id = db.insert(&entry("C:/clips/a.mp4", 10, 5)).unwrap();
        db.update_meta(id, &edit(&["clutch"])).unwrap();

        db.set_trashed(id, true).unwrap();
        assert!(db.items().unwrap().is_empty());
        assert_eq!(
            db.find_by_path(Path::new("C:/clips/a.mp4")).unwrap(),
            Some((id, true))
        );

        db.set_trashed(id, false).unwrap();
        let items = db.items().unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].tags, ["clutch"]);
    }

    #[test]
    fn find_by_path_ignores_case() {
        let mut db = Db::open_in_memory().unwrap();
        let id = db.insert(&entry("C:/Clips/A.mp4", 10, 5)).unwrap();
        assert_eq!(
            db.find_by_path(Path::new("c:/clips/a.MP4")).unwrap(),
            Some((id, false))
        );
    }

    #[test]
    fn purge_removes_only_trashed() {
        let mut db = Db::open_in_memory().unwrap();
        let keep = db.insert(&entry("C:/clips/a.mp4", 10, 5)).unwrap();
        let gone = db.insert(&entry("C:/clips/b.mp4", 10, 5)).unwrap();
        db.set_trashed(gone, true).unwrap();
        assert_eq!(db.purge_trashed().unwrap(), vec![gone]);
        assert!(db.item(gone).unwrap().is_none());
        assert!(db.item(keep).unwrap().is_some());
    }

    #[test]
    fn remove_deletes_item_and_tags() {
        let mut db = Db::open_in_memory().unwrap();
        let id = db.insert(&entry("C:/clips/a.mp4", 10, 5)).unwrap();
        db.update_meta(id, &edit(&["clutch"])).unwrap();
        db.remove(id).unwrap();
        assert!(db.item(id).unwrap().is_none());
        let id2 = db.insert(&entry("C:/clips/a.mp4", 10, 5)).unwrap();
        assert!(db.item(id2).unwrap().unwrap().tags.is_empty());
    }

    #[test]
    fn schema_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("library.db");
        {
            let mut db = Db::open(&file).unwrap();
            db.insert(&entry("C:/clips/a.mp4", 10, 5)).unwrap();
        }
        let db = Db::open(&file).unwrap();
        assert_eq!(db.items().unwrap().len(), 1);
        assert_eq!(db.schema_version().unwrap(), 1);
    }

    #[test]
    fn kind_of_by_extension() {
        assert_eq!(kind_of(Path::new("A.MP4")), Some(Kind::Video));
        assert_eq!(kind_of(Path::new("b.jpeg")), Some(Kind::Screenshot));
        assert_eq!(kind_of(Path::new("c.txt")), None);
        assert_eq!(kind_of(Path::new("d")), None);
    }
}
