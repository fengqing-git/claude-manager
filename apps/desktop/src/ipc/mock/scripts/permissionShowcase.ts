// The two calls of the scripted turn that asks for permission twice at once, with the options the
// CLI offers for each (its `permission_suggestions`) and what each gives back once it ran.
import { bashDetail, hunk, patchDetail } from './toolDetails';

/** A 40-line command: a migration script fed to Python. */
export const MIGRATION = [
  "python3 - <<'PY'",
  'import json',
  'import sqlite3',
  'from pathlib import Path',
  '',
  'DB = Path("data/app.db")',
  'BACKUP = DB.with_suffix(".db.bak")',
  'MARGIN = 60',
  '',
  '',
  'def migrate(connection):',
  '    cursor = connection.cursor()',
  '    cursor.execute("PRAGMA foreign_keys = ON")',
  '    cursor.execute(',
  '        "ALTER TABLE tokens ADD COLUMN refreshed_at INTEGER"',
  '    )',
  '    cursor.execute(',
  '        "UPDATE tokens SET refreshed_at = issued_at"',
  '        " WHERE refreshed_at IS NULL"',
  '    )',
  '    rows = cursor.execute(',
  `        "SELECT id, expires_at - strftime('%s') FROM tokens"`,
  '    ).fetchall()',
  '    soon = [row for row in rows if row[1] < MARGIN]',
  '    return {"tokens": len(rows), "expiring": len(soon)}',
  '',
  '',
  'def main():',
  '    BACKUP.write_bytes(DB.read_bytes())',
  '    connection = sqlite3.connect(DB)',
  '    try:',
  '        with connection:',
  '            report = migrate(connection)',
  '    finally:',
  '        connection.close()',
  '    print(json.dumps(report, indent=2))',
  '',
  '',
  'main()',
  'PY',
].join('\n');

const PYTHON_RULE = { toolName: 'Bash', ruleContent: 'python3:*' };

/** For the session only, or kept in the project's own settings that git does not share. */
export const MIGRATION_SUGGESTIONS = [
  { type: 'addRules', rules: [PYTHON_RULE], behavior: 'allow', destination: 'session' },
  { type: 'addRules', rules: [PYTHON_RULE], behavior: 'allow', destination: 'localSettings' },
];

export const MIGRATION_OUTPUT = '{\n  "tokens": 128,\n  "expiring": 3\n}';

export const CONFIG_SUGGESTIONS = [
  { type: 'setMode', mode: 'acceptEdits', destination: 'session' },
];

const CONFIG_HUNK = [
  ' [token]',
  ' issuer = "https://auth.example.com"',
  ' lifetime_secs = 3600',
  '-refresh_margin_secs = 0',
  '-retry_limit = 1',
  '+refresh_margin_secs = 60',
  '+retry_limit = 3',
  ' ',
  ' [client]',
  ' timeout_secs = 10',
];

/** The permission turn's two calls, for a session in `cwd`. */
export function permissionCalls(cwd: string) {
  const config = `${cwd}/config/auth.toml`;
  return {
    migration: {
      tool: 'Bash',
      input: { command: MIGRATION, description: '遷移 tokens 資料表' },
      suggestions: MIGRATION_SUGGESTIONS,
      text: MIGRATION_OUTPUT,
      detail: bashDetail(MIGRATION_OUTPUT),
    },
    config: {
      tool: 'Edit',
      input: {
        file_path: config,
        old_string: 'refresh_margin_secs = 0\nretry_limit = 1',
        new_string: 'refresh_margin_secs = 60\nretry_limit = 3',
      },
      suggestions: CONFIG_SUGGESTIONS,
      text: `The file ${config} has been updated.`,
      detail: patchDetail(config, [hunk(4, 4, CONFIG_HUNK)]),
    },
  };
}
