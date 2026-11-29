-- Why a team's task left its member, and the members of its role whose runs kept failing on it
-- since it last reported, so that a restart of the daemon keeps both (docs/role-teams.md
-- 〈排程與換人〉): the next member's brief and the task's history say why it moved, and the
-- members that failed are still passed over.
ALTER TABLE team_jobs ADD COLUMN avoid_cause TEXT;
-- A JSON array of workers (`account:<uuid>`, `agent:<id>`); NULL for none.
ALTER TABLE team_jobs ADD COLUMN failed_members TEXT;
