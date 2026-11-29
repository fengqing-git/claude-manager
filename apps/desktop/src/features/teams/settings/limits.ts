// The daemon's limits on a team's settings (`crates/cm-proto/src/teams.rs`), checked here first so
// the person hears of them while typing.
export const MAX_TEAM_NAME_CHARS = 64;
export const MAX_TEAM_FOLDERS = 16;
export const MAX_TEAM_ROLES = 32;
export const MAX_ROLE_NAME_CHARS = 32;
export const MAX_ROLE_DUTY_BYTES = 4 * 1024;
export const MAX_ROLE_MONOGRAM_CHARS = 2;
export const MAX_ROLE_MEMBERS = 32;
export const MAX_TEAM_MEMORY_BYTES = 32 * 1024;
export const MAX_FAILURES_BEFORE_SWITCH = 10;

const encoder = new TextEncoder();

export function byteLength(text: string): number {
  return encoder.encode(text).length;
}

/** Characters as a person counts them: 「資」 and an emoji are one each. */
export function charLength(text: string): number {
  return Array.from(text).length;
}
