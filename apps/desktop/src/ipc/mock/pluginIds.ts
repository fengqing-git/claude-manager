/** A sample plugin's id: the same in the store and on this computer, as the daemon keeps it. */
export function pluginIdOf(slug: string): string {
  let hash = 0;
  for (const character of slug) hash = (hash * 31 + (character.codePointAt(0) ?? 0)) >>> 0;
  return `5f0c8a52-7c1e-4b0e-9a56-${hash.toString(16).padStart(12, '0')}`;
}
