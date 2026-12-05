import { describe, expect, it } from 'vitest';
import { commandParts } from './commandText';

const shown = (command: string) =>
  commandParts(command)
    .map((part) => part.text)
    .join('');

describe('a command as the person reads it', () => {
  it('stays as written when everything in it is seen', () => {
    const command = 'pnpm run deploy -- --site "登入 ☕\ufe0f"\n\tgit status';
    expect(commandParts(command)).toEqual([{ text: command, isHidden: false }]);
  });

  it('names what would not be seen, where it stands', () => {
    expect(commandParts('rm\u00a0-rf\u200b /tmp/x')).toEqual([
      { text: 'rm', isHidden: false },
      { text: '⟨U+00A0⟩', isHidden: true },
      { text: '-rf', isHidden: false },
      { text: '⟨U+200B⟩', isHidden: true },
      { text: ' /tmp/x', isHidden: false },
    ]);
    expect(shown('echo ok\r\u001b[2K\u202egnp.exe')).toBe(
      'echo ok⟨U+000D⟩⟨U+001B⟩[2K⟨U+202E⟩gnp.exe',
    );
    expect(shown('a\ufe0f\u2800\u3000b')).toBe('a⟨U+FE0F⟩⟨U+2800⟩⟨U+3000⟩b');
  });
});
