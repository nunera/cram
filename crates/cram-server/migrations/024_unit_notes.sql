-- Unit notes (docs/architecture.md § "Unit notes"): one row per unit and form (detailed, summary, interactive) once it
-- is first written. Additive only.
CREATE TABLE unit_notes (
    unit_id     TEXT NOT NULL REFERENCES units(id) ON DELETE CASCADE,
    form        TEXT NOT NULL,
    -- writing, ready or failed
    status      TEXT NOT NULL,
    -- the last notes written, kept while a rewrite runs and after one fails
    body        TEXT NOT NULL DEFAULT '',
    error       TEXT NOT NULL DEFAULT '',
    -- when `body` was written; NULL until it first is
    written_at  INTEGER,
    PRIMARY KEY (unit_id, form)
);
