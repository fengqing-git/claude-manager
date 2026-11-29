// The server's rules for a profile (docs/api.md §1.2), so the form explains a problem first.

export const MAX_USERNAME_CHARS = 32;
/** What the server takes as a picture, before it re-encodes it. */
export const AVATAR_TYPES: readonly string[] = ['image/png', 'image/jpeg', 'image/webp'];
export const MAX_AVATAR_BYTES = 5 * 1024 * 1024;

export type UsernameProblem = 'empty' | 'tooLong' | 'control';

export function usernameProblem(input: string): UsernameProblem | null {
  const name = input.trim();
  if (name.length === 0) return 'empty';
  if ([...name].length > MAX_USERNAME_CHARS) return 'tooLong';
  if (/\p{Cc}/u.test(name)) return 'control';
  return null;
}

/** Whether the server could take this file as a picture at all. */
export function isUsableAvatar(file: Pick<File, 'type' | 'size'>): boolean {
  return AVATAR_TYPES.includes(file.type) && file.size > 0 && file.size <= MAX_AVATAR_BYTES;
}
