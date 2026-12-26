-- Folders on Home: courses grouped by dragging one onto another. A course is in at most one folder; a folder with no
-- course left (the last one moved out, or was deleted) goes with it. Local, never shared. Additive only.
CREATE TABLE folders (
    id         TEXT PRIMARY KEY,
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE TABLE folder_courses (
    course_id TEXT PRIMARY KEY REFERENCES courses(id) ON DELETE CASCADE,
    folder_id TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    added_at  INTEGER NOT NULL
);
CREATE INDEX folder_courses_folder ON folder_courses(folder_id, added_at);
CREATE TRIGGER folders_drop_empty AFTER DELETE ON folder_courses
BEGIN
    DELETE FROM folders
    WHERE id = OLD.folder_id AND NOT EXISTS (SELECT 1 FROM folder_courses WHERE folder_id = OLD.folder_id);
END;
