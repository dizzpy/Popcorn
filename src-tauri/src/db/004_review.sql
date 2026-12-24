-- Why a match may be wrong: 'year', 'name', 'several' or 'seasons'.
ALTER TABLE titles ADD COLUMN doubt TEXT;
-- The user looked at it and said it is right.
ALTER TABLE titles ADD COLUMN reviewed INTEGER NOT NULL DEFAULT 0;
-- The version of the matching rules that chose the match.
ALTER TABLE titles ADD COLUMN matcher INTEGER NOT NULL DEFAULT 0;
-- Matches made with the old rules are looked up once more.
UPDATE titles SET fetched_at = 0 WHERE match_locked = 0 AND fetched_at IS NOT NULL;

-- What the user said a file is. It always wins over its name.
CREATE TABLE file_answers (
  path    TEXT PRIMARY KEY,
  kind    TEXT NOT NULL CHECK (kind IN ('movie','show','hidden')),
  title   TEXT NOT NULL DEFAULT '',
  year    INTEGER,
  season  INTEGER,
  episode INTEGER,
  tmdb_id INTEGER
);

-- Movies can be joined too, so the kind belongs to the name.
CREATE TABLE joined_titles (
  kind     TEXT NOT NULL,
  name_key TEXT NOT NULL,
  title_id INTEGER NOT NULL REFERENCES titles(id) ON DELETE CASCADE,
  PRIMARY KEY (kind, name_key)
);
INSERT INTO joined_titles SELECT 'show', name_key, title_id FROM joined_shows;
DROP TABLE joined_shows;
