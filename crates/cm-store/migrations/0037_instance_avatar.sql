-- The version of each account's picture, `instances/<id>/avatar.png` in the data folder: the
-- first 16 lowercase hex characters of the file's SHA-256, or NULL for none. The picture
-- itself never goes into the database. Existing accounts start without one.
ALTER TABLE instances ADD COLUMN avatar TEXT
  CHECK (avatar IS NULL OR (length(avatar) = 16 AND avatar NOT GLOB '*[^0-9a-f]*'));
