import { describe, expect, it } from 'vitest';
import type { DroppedFile } from '@/ipc/client';
import { planDrop } from './fileDrop';

const SHARED = ['/Users/me/Developer/app'];
const FOLDER = '/Users/me/Developer/app';

const nameOf = (path: string) => path.split(/[\\/]/).pop() ?? path;

const atPath = (path: string): DroppedFile => ({ path, file: null, name: nameOf(path) });

/** What `planDrop` says to read: by this path, from this computer. */
const read = (path: string, shared: { mention?: string; isUnsafeName?: boolean } = {}) => ({
  name: nameOf(path),
  path,
  mention: null,
  isUnsafeName: false,
  ...shared,
});

const plan = (paths: readonly string[], folder: string | null = FOLDER, sharedFolders = SHARED) =>
  planDrop(paths.map(atPath), { sharedFolders, folder }).attach;

describe('planDrop', () => {
  it('attaches a photo the web view handed over, as a paste would', () => {
    const photo = new File(['x'], 'shot.png', { type: 'image/png' });
    expect(
      planDrop([{ path: null, file: photo, name: 'shot.png' }], {
        sharedFolders: SHARED,
        folder: FOLDER,
      }),
    ).toEqual({ attach: [{ name: 'shot.png', file: photo }], isCut: false });
  });

  it('attaches a file that came with no path, as the browser preview hands over', () => {
    const notes = new File(['x'], 'notes.txt', { type: 'text/plain' });
    const { attach } = planDrop([{ path: null, file: notes, name: 'notes.txt' }], {
      sharedFolders: SHARED,
      folder: FOLDER,
    });
    expect(attach).toEqual([{ name: 'notes.txt', file: notes }]);
  });

  it('attaches what is outside the shared folders, read from this computer', () => {
    expect(plan(['/Users/me/Desktop/notes.txt', '/Users/me/Desktop/shot.PNG'])).toEqual([
      read('/Users/me/Desktop/notes.txt'),
      read('/Users/me/Desktop/shot.PNG'),
    ]);
  });

  it('reads what is shared too, with what it is called in the words should it be a folder', () => {
    const paths = [`${FOLDER}/src/auth.rs`, `${FOLDER}/shot.png`, `${FOLDER}/src`, FOLDER];
    expect(plan(paths)).toEqual([
      read(paths[0] ?? '', { mention: 'src/auth.rs' }),
      read(paths[1] ?? '', { mention: 'shot.png' }),
      read(paths[2] ?? '', { mention: 'src' }),
      read(paths[3] ?? '', { mention: FOLDER }),
    ]);
  });

  it('calls a shared folder outside the session’s folder by its Linux path', () => {
    const path = '/Users/me/Developer/lib';
    expect(plan([path], FOLDER, ['/Users/me/Developer'])).toEqual([read(path, { mention: path })]);
    // So too when the session's folder is not known.
    expect(plan([`${FOLDER}/src`], null)).toEqual([
      read(`${FOLDER}/src`, { mention: `${FOLDER}/src` }),
    ]);
  });

  it('knows a shared path that a mention cannot carry', () => {
    const path = `${FOLDER}/C#`;
    expect(plan([path])).toEqual([read(path, { isUnsafeName: true })]);
    // Spaces are fine: the mention is quoted.
    const spaced = `${FOLDER}/My Notes`;
    expect(plan([spaced])).toEqual([read(spaced, { mention: 'My Notes' })]);
  });

  it('keeps the drop’s order', () => {
    const photo = new File(['x'], 'shot.png', { type: 'image/png' });
    const notes = new File(['x'], 'notes.txt', { type: 'text/plain' });
    const { attach } = planDrop(
      [
        atPath('/Users/me/Desktop/a.pdf'),
        { path: null, file: photo, name: 'shot.png' },
        atPath(`${FOLDER}/src/auth.rs`),
        { path: null, file: notes, name: 'notes.txt' },
        atPath('/Users/me/Desktop/b.xlsx'),
        // Neither a file nor a path: nothing to attach.
        { path: null, file: null, name: 'nothing' },
      ],
      { sharedFolders: SHARED, folder: FOLDER },
    );
    expect(attach.map((item) => item.name)).toEqual([
      'a.pdf',
      'shot.png',
      'auth.rs',
      'notes.txt',
      'b.xlsx',
    ]);
  });

  it('calls a Windows path by its Linux mount', () => {
    const paths = ['C:\\Users\\me\\app\\src\\auth.rs', 'c:\\users\\me\\app\\README.md'];
    expect(plan(paths, '/mnt/cm-host/c/Users/me/app', ['C:\\Users\\me\\app'])).toEqual([
      read(paths[0] ?? '', { mention: 'src/auth.rs' }),
      read(paths[1] ?? '', { mention: '/mnt/cm-host/c/users/me/app/README.md' }),
    ]);
  });

  it('takes a file dropped from Explorer into a folder the daemon names in canonical form', () => {
    const note = String.raw`C:\Users\user1\cm-chat-test\other\drag-note.txt`;
    const source = String.raw`c:\users\User1\cm-chat-test\other\src\a.rs`;
    const outside = String.raw`C:\Users\user1\cm-chat-test\elsewhere\c.txt`;
    expect(
      plan([note, source, outside], '/mnt/cm-host/c/Users/user1/cm-chat-test/other', [
        String.raw`\\?\C:\Users\user1\cm-chat-test\other`,
      ]),
    ).toEqual([
      read(note, { mention: 'drag-note.txt' }),
      read(source, { mention: '/mnt/cm-host/c/users/User1/cm-chat-test/other/src/a.rs' }),
      read(outside),
    ]);
  });

  it('has nothing to call a Windows path Linux cannot see', () => {
    const path = '\\\\server\\share\\a.txt';
    expect(plan([path], FOLDER, ['\\\\server\\share'])).toEqual([read(path)]);
  });

  it('plans the first 20 items of more and says it cut the rest', () => {
    const many = Array.from({ length: 23 }, (_, index) => atPath(`${FOLDER}/f${index}.rs`));
    const { attach, isCut } = planDrop(many, { sharedFolders: SHARED, folder: FOLDER });
    expect(attach).toHaveLength(20);
    expect(isCut).toBe(true);
  });
});
