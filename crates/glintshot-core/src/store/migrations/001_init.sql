CREATE TABLE sections (
  id              INTEGER PRIMARY KEY AUTOINCREMENT,
  name            TEXT NOT NULL,
  sort_order      INTEGER NOT NULL DEFAULT 0,
  created_at      INTEGER NOT NULL
);

CREATE TABLE items (
  id              INTEGER PRIMARY KEY AUTOINCREMENT,
  kind            TEXT NOT NULL CHECK (kind IN ('text','rich_text','link','image','screenshot','file','color','code')),
  created_at      INTEGER NOT NULL,
  last_used_at    INTEGER NOT NULL,
  source_app_id   TEXT,
  source_app_name TEXT,
  content_hash    TEXT NOT NULL UNIQUE,
  image_path      TEXT,
  thumb_path      TEXT,
  width           INTEGER,
  height          INTEGER,
  byte_size       INTEGER NOT NULL DEFAULT 0,
  char_count      INTEGER,
  file_count      INTEGER,
  downscaled      INTEGER NOT NULL DEFAULT 0 CHECK (downscaled IN (0,1)),
  ocr_status      TEXT NOT NULL DEFAULT 'none' CHECK (ocr_status IN ('none','pending','done','failed','skipped')),
  is_sensitive    INTEGER NOT NULL DEFAULT 0 CHECK (is_sensitive IN (0,1)),
  sensitive_kind  TEXT,
  sensitive_tail  TEXT,
  is_pinned       INTEGER NOT NULL DEFAULT 0 CHECK (is_pinned IN (0,1)),
  section_id      INTEGER REFERENCES sections(id) ON DELETE SET NULL,
  truncated       INTEGER NOT NULL DEFAULT 0 CHECK (truncated IN (0,1)),
  title           TEXT,
  preview         TEXT,
  text            TEXT,
  html            TEXT,
  rtf             BLOB,
  ocr_text        TEXT
);

CREATE INDEX idx_items_last_used ON items(last_used_at DESC, id DESC);
CREATE INDEX idx_items_kind ON items(kind, last_used_at DESC, id DESC);
CREATE INDEX idx_items_pinned ON items(last_used_at DESC, id DESC) WHERE is_pinned = 1;
CREATE INDEX idx_items_images ON items(is_pinned, last_used_at, byte_size) WHERE image_path IS NOT NULL;

CREATE VIRTUAL TABLE items_fts USING fts5(
  search_text, ocr_text, source_app_name,
  content='', contentless_delete=1, prefix='2 3',
  tokenize='unicode61 remove_diacritics 2'
);

CREATE TRIGGER items_fts_delete AFTER DELETE ON items BEGIN
  DELETE FROM items_fts WHERE rowid = old.id;
END;
