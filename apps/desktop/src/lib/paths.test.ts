import { describe, expect, it } from 'vitest';
import { baseName, isWithin, parentPath, plainPath, tildePath } from './paths';

describe('tildePath', () => {
  it('shortens the macOS home folder', () => {
    expect(tildePath('/Users/me/.local/bin')).toBe('~/.local/bin');
    expect(tildePath('/Users/me')).toBe('~');
    expect(tildePath('/Users/mey-old/.zshrc')).toBe('~/.zshrc');
  });

  it('leaves other paths as they are', () => {
    expect(tildePath('/opt/homebrew/bin')).toBe('/opt/homebrew/bin');
    expect(tildePath('/Users')).toBe('/Users');
  });

  it('keeps the shared folder of a Mac, which is no home', () => {
    expect(tildePath('/Users/Shared')).toBe('/Users/Shared');
    expect(tildePath('/Users/Shared/x')).toBe('/Users/Shared/x');
    expect(tildePath('/Users/Shared-x')).toBe('~');
  });

  it('leaves Windows paths as they are', () => {
    expect(tildePath(String.raw`C:\Users\me\.local\bin`)).toBe(String.raw`C:\Users\me\.local\bin`);
    expect(tildePath(String.raw`D:\Users\me`)).toBe(String.raw`D:\Users\me`);
  });

  it('hides the internal prefix of a canonical Windows path', () => {
    expect(tildePath(String.raw`\\?\C:\Users\user1\project`)).toBe(
      String.raw`C:\Users\user1\project`,
    );
    expect(tildePath(String.raw`\\?\UNC\server\share`)).toBe(String.raw`\\?\UNC\server\share`);
  });
});

describe('baseName, parentPath and isWithin', () => {
  it('keep their POSIX behavior for macOS and Linux paths', () => {
    expect(baseName('/Users/me/Developer/app/')).toBe('app');
    expect(baseName('/')).toBe('');
    expect(baseName('/home/claude/notes/a\\b.txt')).toBe('a\\b.txt');
    expect(parentPath('/Users/me/app')).toBe('/Users/me');
    expect(parentPath('/app')).toBe('/');
    expect(isWithin('/Users/me/app/src', '/Users/me/app/')).toBe(true);
    expect(isWithin('/Users/me/apple', '/Users/me/app')).toBe(false);
    expect(isWithin('/Users/Me/app', '/Users/me')).toBe(false);
  });

  it('split Windows paths on either separator', () => {
    expect(baseName('C:\\Users\\user1\\Desktop\\project')).toBe('project');
    expect(baseName('C:\\Users\\user1\\Desktop\\project\\')).toBe('project');
    expect(baseName('\\\\?\\C:\\Users\\user1\\project')).toBe('project');
    expect(baseName('C:/Users/user1/project')).toBe('project');
    expect(baseName('C:\\')).toBe('C:\\');
    expect(parentPath('C:\\Users\\user1\\project')).toBe('C:\\Users\\user1');
    expect(parentPath('C:\\project')).toBe('C:\\');
    expect(parentPath('C:\\')).toBe('C:\\');
  });

  it('never count a path that climbs with `..` as inside, whichever separator it uses', () => {
    expect(isWithin('/Users/me/app/../../etc', '/Users/me/app')).toBe(false);
    expect(isWithin('/Users/me/app/..', '/Users/me')).toBe(false);
    expect(isWithin('C:\\Users\\user1\\app\\..\\..\\Windows', 'C:\\Users\\user1\\app')).toBe(false);
    expect(isWithin('C:\\Users\\user1\\app/../x', 'C:\\Users\\user1')).toBe(false);
    expect(isWithin('/Users/me/app/..x/y', '/Users/me/app')).toBe(true);
  });

  it('compare Windows folders without regard to letter case', () => {
    expect(isWithin('C:\\Users\\User1\\Desktop\\a', 'c:\\users\\user1')).toBe(true);
    expect(isWithin('C:\\Users\\user1', 'C:\\Users\\user1\\')).toBe(true);
    expect(isWithin('C:\\Users\\user10', 'C:\\Users\\user1')).toBe(false);
    expect(isWithin('C:\\Users\\user1\\a', 'C:\\')).toBe(true);
  });

  it('compare a canonical Windows folder with a plain path, either way round', () => {
    const shared = String.raw`\\?\C:\Users\user1\cm-chat-test\other`;
    const dropped = String.raw`C:\Users\user1\cm-chat-test\other\drag-note.txt`;
    expect(isWithin(dropped, shared)).toBe(true);
    expect(
      isWithin(
        String.raw`\\?\C:\Users\user1\cm-chat-test\other\a.txt`,
        String.raw`C:\Users\user1\cm-chat-test\other`,
      ),
    ).toBe(true);
    expect(isWithin(String.raw`c:\users\USER1\CM-CHAT-TEST\Other\b.txt`, shared)).toBe(true);
    expect(isWithin('C:/Users/user1/cm-chat-test/other/src/c.txt', shared)).toBe(true);
    expect(isWithin(String.raw`C:\Users\user1\cm-chat-test\\other\\d.txt`, `${shared}\\`)).toBe(
      true,
    );
    expect(isWithin(String.raw`C:\Users\user1\cm-chat-test\other`, shared)).toBe(true);
    expect(isWithin(String.raw`C:\Users\user1\cm-chat-test\other2\a.txt`, shared)).toBe(false);
    expect(isWithin(String.raw`D:\Users\user1\cm-chat-test\other\a.txt`, shared)).toBe(false);
    expect(isWithin('/Users/user1/cm-chat-test/other/a.txt', shared)).toBe(false);
    expect(isWithin(String.raw`C:\a\b`, '\\\\?\\C:\\')).toBe(true);
  });

  it('compare a canonical network share with its plain spelling', () => {
    const share = String.raw`\\?\UNC\server\share\team`;
    expect(isWithin(String.raw`\\Server\Share\team\notes.md`, share)).toBe(true);
    expect(isWithin(String.raw`\\server\share\teams\notes.md`, share)).toBe(false);
    expect(isWithin(String.raw`\\?\unc\SERVER\share\team\x`, String.raw`\\server\share`)).toBe(
      true,
    );
  });
});

describe('plainPath', () => {
  it('takes the canonical prefix off a Windows path and leaves everything else', () => {
    expect(plainPath(String.raw`\\?\C:\Users\user1`)).toBe(String.raw`C:\Users\user1`);
    expect(plainPath(String.raw`\\?\d:/work`)).toBe('d:/work');
    expect(plainPath(String.raw`\\?\UNC\server\share`)).toBe(String.raw`\\server\share`);
    expect(plainPath(String.raw`C:\Users`)).toBe(String.raw`C:\Users`);
    expect(plainPath(String.raw`\\server\share`)).toBe(String.raw`\\server\share`);
    expect(plainPath('/Users/me')).toBe('/Users/me');
  });
});
