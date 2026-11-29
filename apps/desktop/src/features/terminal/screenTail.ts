/**
 * The last `rows` rows of a screen, ending at its last row of text. Claude Code draws its footer
 * right under its content, which reaches the bottom of the screen only once the conversation
 * fills it; the blank rows below a short conversation are not its tail.
 */
export function screenTail(screen: readonly string[], rows: number): string {
  let end = screen.length;
  while (end > 0 && screen[end - 1]?.trim() === '') end -= 1;
  return screen.slice(Math.max(0, end - rows), end).join('\n');
}
