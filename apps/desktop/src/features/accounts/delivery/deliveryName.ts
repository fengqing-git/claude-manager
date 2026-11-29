const EXTENSION = /\.cmaccount$/i;
const MAX_CHARACTERS = 60;

/**
 * What a person calls a delivered copy: the file name the administrator uploaded, without its
 * extension, on one short line. Null when nothing readable is left.
 */
export function deliveryName(fileName: string): string | null {
  const name = fileName
    .replace(/[\p{Cc}\s]+/gu, ' ')
    .trim()
    .replace(EXTENSION, '')
    .trim();
  if (!name) return null;
  const characters = Array.from(name);
  return characters.length > MAX_CHARACTERS
    ? `${characters.slice(0, MAX_CHARACTERS - 1).join('')}…`
    : name;
}
