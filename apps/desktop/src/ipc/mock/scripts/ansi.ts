// Escape sequences and width helpers for the scripted terminal sessions.

export const ESC = '\x1b';
export const CSI = `${ESC}[`;
export const RESET = `${CSI}0m`;
export const BOLD = `${CSI}1m`;
export const DIM = `${CSI}2m`;
export const ITALIC = `${CSI}3m`;
export const GRAY = `${CSI}90m`;
export const GREEN = `${CSI}32m`;
export const RED = `${CSI}31m`;
export const BLUE = `${CSI}34m`;
export const YELLOW = `${CSI}33m`;
export const MAGENTA = `${CSI}35m`;
export const CYAN = `${CSI}36m`;
export const BRIGHT_GREEN = `${CSI}1;32m`;
export const BRIGHT_BLUE = `${CSI}1;34m`;
/** Claude's orange, as truecolor. */
export const CLAUDE = `${CSI}38;2;215;119;87m`;
/** The band Claude Code's dark theme puts behind what the person said, to the row's end. */
export const PROMPT_BAND = `${CSI}48;2;55;55;55m`;
export const TO_ROW_END = `${CSI}K`;
export const CLEAR_SCREEN = `${CSI}2J${CSI}H`;
export const CLEAR_DOWN = `${CSI}J`;
export const CLEAR_LINE = `${CSI}2K`;
export const HIDE_CURSOR = `${CSI}?25l`;
export const SHOW_CURSOR = `${CSI}?25h`;

export const up = (lines: number) => (lines > 0 ? `${CSI}${lines}A` : '');
export const column = (column: number) => `${CSI}${column}G`;

/** East Asian wide characters take two cells, matching the Unicode 11 width tables. */
function isWide(codePoint: number): boolean {
  return (
    (codePoint >= 0x1100 && codePoint <= 0x115f) ||
    (codePoint >= 0x2e80 && codePoint <= 0xa4cf && codePoint !== 0x303f) ||
    (codePoint >= 0xac00 && codePoint <= 0xd7a3) ||
    (codePoint >= 0xf900 && codePoint <= 0xfaff) ||
    (codePoint >= 0xfe30 && codePoint <= 0xfe4f) ||
    (codePoint >= 0xff00 && codePoint <= 0xff60) ||
    (codePoint >= 0xffe0 && codePoint <= 0xffe6) ||
    (codePoint >= 0x1f300 && codePoint <= 0x1f64f) ||
    (codePoint >= 0x20000 && codePoint <= 0x3fffd)
  );
}

export function displayWidth(text: string): number {
  let width = 0;
  for (const character of text) {
    const codePoint = character.codePointAt(0) ?? 0;
    width += isWide(codePoint) ? 2 : 1;
  }
  return width;
}

/** The longest tail of `text` that fits in `width` cells. */
export function fitTail(text: string, width: number): string {
  const characters = [...text];
  let result = '';
  let used = 0;
  for (let index = characters.length - 1; index >= 0; index -= 1) {
    const character = characters[index] ?? '';
    const cells = displayWidth(character);
    if (used + cells > width) break;
    result = character + result;
    used += cells;
  }
  return result;
}

/** The longest head of `text` that fits in `width` cells, with an ellipsis when it was cut. */
export function fitHead(text: string, width: number): string {
  if (displayWidth(text) <= width) return text;
  let result = '';
  let used = 0;
  for (const character of text) {
    const cells = displayWidth(character);
    if (used + cells > width - 1) break;
    result += character;
    used += cells;
  }
  return `${result}…`;
}

export function pad(text: string, width: number): string {
  return text + ' '.repeat(Math.max(0, width - displayWidth(text)));
}

export function hasCjk(text: string): boolean {
  return /[㐀-鿿豈-﫿]/.test(text);
}
