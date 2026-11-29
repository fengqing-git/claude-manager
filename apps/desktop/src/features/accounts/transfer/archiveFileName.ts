// Characters macOS or Windows reject in file names, plus control characters.
// biome-ignore lint/suspicious/noControlCharactersInRegex: control characters are what it strips
const UNSAFE = /[\u0000-\u001f\u007f/\\:*?"<>|]/gu;

/** 「Work 2026-10-21.cmaccount」: the account's name made safe for a file name, then the date. */
export function archiveFileName(accountName: string, date: Date = new Date()): string {
  const day = [
    date.getFullYear(),
    String(date.getMonth() + 1).padStart(2, '0'),
    String(date.getDate()).padStart(2, '0'),
  ].join('-');
  const name = accountName
    .replace(UNSAFE, ' ')
    .replace(/\s+/gu, ' ')
    .trim()
    // Windows drops trailing dots, and a leading dot hides the file on the Mac.
    .replace(/^\.+|\.+$/gu, '')
    .trim();
  return `${name || 'Account'} ${day}.cmaccount`;
}
