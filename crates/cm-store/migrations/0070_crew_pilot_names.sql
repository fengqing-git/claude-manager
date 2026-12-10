-- 監工 became 駕駛員 (监工 驾驶员, 監督 パイロット, Lead Pilot; 2026-12-09), but a pilot card is
-- named once, as it is made, so the ones made before still showed the old word: on the card, in
-- lineups and in the accounts list. A pilot card (is_lead) still called exactly by an old default
-- takes the new one in the same language, and so does one numbered as the conversion of the old
-- teams numbers a name its project has already: `監工 2` becomes `駕駛員 2` (`free_name` in
-- crates/cm-daemon/src/crew/convert/plan.rs: a space and the number). A name the person gave
-- stays, and so does a card that does not pilot, whatever it is called. A project has one card of
-- a name, case aside, so a card stays as it is when another of its project has the new name.
--
-- A pending lineup names cards by name: a proposed card follows the pilot card it names, and a
-- proposed pilot card that names none takes the new name by the same rules. What was said and
-- decided stays as it was written: news, messages, task histories, handovers and decided lineups.
--
-- Everything is worked out before anything changes. Running it again changes nothing.

CREATE TEMP TABLE pilot_names (
  old TEXT PRIMARY KEY,
  new TEXT NOT NULL
) STRICT;
INSERT INTO temp.pilot_names (old, new) VALUES
  ('監工', '駕駛員'),
  ('监工', '驾驶员'),
  ('監督', 'パイロット'),
  ('Lead', 'Pilot');

-- The cards pending lineups propose, which the daemon keeps as [card, reason] pairs. A body that
-- is not JSON gives none, and `name` and `lead` are read only from a pair, so that nothing else
-- is taken for JSON.
CREATE TEMP TABLE pilot_proposed (
  lineup TEXT NOT NULL,
  project TEXT NOT NULL,
  key ANY NOT NULL,
  type TEXT NOT NULL,
  value ANY,
  name TEXT,
  lead ANY,
  renamed TEXT
) STRICT;
INSERT INTO temp.pilot_proposed (lineup, project, key, type, value, name, lead)
SELECT
  lineup.id,
  lineup.project_id,
  card.key,
  card.type,
  card.value,
  CASE WHEN card.type = 'array' THEN trim(json_extract(card.value, '$[0].name')) END,
  CASE WHEN card.type = 'array' THEN json_extract(card.value, '$[0].isLead') END
FROM crew_lineups AS lineup
JOIN json_each(
  CASE WHEN json_valid(lineup.body) THEN lineup.body ELSE '{}' END, '$.cards'
) AS card
WHERE lineup.state = 'pending';

-- Each name in play that an old default gives, alone or numbered, and what it becomes.
CREATE TEMP TABLE pilot_renames (
  name TEXT PRIMARY KEY,
  renamed TEXT NOT NULL
) STRICT;
INSERT INTO temp.pilot_renames (name, renamed)
SELECT seen.name, names.new || substr(seen.name, length(names.old) + 1)
FROM (
  SELECT name FROM crew_members WHERE is_lead = 1
  UNION
  SELECT name FROM temp.pilot_proposed WHERE name IS NOT NULL
) AS seen
JOIN temp.pilot_names AS names
  ON substr(seen.name, 1, length(names.old)) = names.old
  AND (
    length(seen.name) = length(names.old)
    OR (
      substr(seen.name, length(names.old) + 1, 1) = ' '
      AND length(seen.name) > length(names.old) + 1
      AND substr(seen.name, length(names.old) + 2) NOT GLOB '*[^0-9]*'
    )
  );

-- The pilot cards to rename: those whose project has no other card of the new name.
CREATE TEMP TABLE pilot_cards (
  id TEXT PRIMARY KEY,
  project TEXT NOT NULL,
  name TEXT NOT NULL,
  renamed TEXT NOT NULL
) STRICT;
INSERT INTO temp.pilot_cards (id, project, name, renamed)
SELECT member.id, member.project_id, member.name, renames.renamed
FROM crew_members AS member
JOIN temp.pilot_renames AS renames ON renames.name = member.name
WHERE member.is_lead = 1
  AND NOT EXISTS (
    SELECT 1 FROM crew_members AS other
    WHERE other.project_id = member.project_id
      AND other.id <> member.id
      AND lower(other.name) = lower(renames.renamed)
  );

-- A proposed card that names a pilot card to rename (case aside, as the daemon matches them)
-- follows it; a proposed pilot card that names no card of its project takes the new name when no
-- card there has it. Neither when another card of the same proposal has the new name.
UPDATE temp.pilot_proposed
SET renamed = coalesce(
  (
    SELECT pilot.renamed FROM temp.pilot_cards AS pilot
    WHERE pilot.project = pilot_proposed.project
      AND lower(pilot.name) = lower(pilot_proposed.name)
  ),
  (
    SELECT renames.renamed FROM temp.pilot_renames AS renames
    WHERE renames.name = pilot_proposed.name
      AND pilot_proposed.lead = 1
      AND NOT EXISTS (
        SELECT 1 FROM crew_members AS member
        WHERE member.project_id = pilot_proposed.project
          AND lower(member.name) IN (lower(pilot_proposed.name), lower(renames.renamed))
      )
  )
);
UPDATE temp.pilot_proposed
SET renamed = NULL
WHERE renamed IS NOT NULL
  AND EXISTS (
    SELECT 1 FROM temp.pilot_proposed AS other
    WHERE other.lineup = pilot_proposed.lineup
      AND other.key <> pilot_proposed.key
      AND lower(other.name) = lower(pilot_proposed.renamed)
  );

-- A lineup whose cards are not all pairs is left alone: the daemon cannot read it.
UPDATE crew_lineups
SET body = json_set(crew_lineups.body, '$.cards', json(rebuilt.cards))
FROM (
  SELECT
    lineup,
    json_group_array(CASE
      WHEN type <> 'array' THEN value
      WHEN renamed IS NULL THEN json(value)
      ELSE json_set(value, '$[0].name', renamed)
    END ORDER BY key) AS cards,
    count(renamed) AS changed,
    sum(type <> 'array') AS odd
  FROM temp.pilot_proposed
  GROUP BY lineup
) AS rebuilt
WHERE crew_lineups.id = rebuilt.lineup AND rebuilt.changed > 0 AND rebuilt.odd = 0;

UPDATE crew_members
SET name = (SELECT pilot.renamed FROM temp.pilot_cards AS pilot WHERE pilot.id = crew_members.id)
WHERE id IN (SELECT id FROM temp.pilot_cards);

DROP TABLE temp.pilot_cards;
DROP TABLE temp.pilot_renames;
DROP TABLE temp.pilot_proposed;
DROP TABLE temp.pilot_names;
