-- Where Claude's builds, tests and package installs run for an account: on this computer
-- (`host`, the default) or in the account's own Linux (`linux`). See docs/host-builds.md.
ALTER TABLE instances ADD COLUMN build_place TEXT NOT NULL DEFAULT 'host'
  CHECK (build_place IN ('host', 'linux'));
