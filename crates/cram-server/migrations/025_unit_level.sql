-- Where a unit stands on its ladder, 1 (recognition) to 4 (analysis and transfer): "Quiz me" asks at this level, and
-- fixing every miss of a quiz at it moves the unit up one. Local, never shared. Additive only.
ALTER TABLE units ADD COLUMN level INTEGER NOT NULL DEFAULT 1;
