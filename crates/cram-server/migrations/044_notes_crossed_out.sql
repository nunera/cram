-- Words crossed out in a unit's notes (docs/notes.md § "Studying the notes"): kept as a highlight is, with a line
-- through them instead. Local, never shared. Additive only.
ALTER TABLE notes_highlights ADD COLUMN crossed_out INTEGER NOT NULL DEFAULT 0;
