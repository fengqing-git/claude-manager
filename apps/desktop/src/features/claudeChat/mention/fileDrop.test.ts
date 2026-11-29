import { describe, expect, it } from 'vitest';
import type { DroppedFile } from '@/ipc/client';
import { planDrop } from './fileDrop';

const SHARED = ['/Users/me/Developer/app'];
const FOLDER = '/Users/me/Developer/app';

const atPath = (path: string): DroppedFile => ({
  path,
  file: null,
  name: path.split(/[\\/]/).pop() ?? path,
});

describe('planDrop', () => {
  it('attaches a photo the web view handed over, as a paste would', () => {
    const photo = new File(['x'], 'shot.png', { type: 'image/png' });
    const plan = planDrop([{ path: null, file: photo, name: 'shot.png' }], {
      sharedFolders: SHARED,
      folder: FOLDER,
    });
    expect(plan).toEqual({ images: [photo], mentions: [], refused: [], isCut: false });
  });

  it('refuses what came with no path', () => {
    const notes = new File(['x'], 'notes.txt', { type: 'text/plain' });
    const plan = planDrop([{ path: null, file: notes, name: 'notes.txt' }], {
      sharedFolders: SHARED,
      folder: FOLDER,
    });
    expect(plan.refused).toEqual([{ name: 'notes.txt', reason: 'noPath' }]);
  });

  it('refuses what is outside the shared folders, an image by its own reason', () => {
    const plan = planDrop(
      [atPath('/Users/me/Desktop/notes.txt'), atPath('/Users/me/Desktop/shot.PNG')],
      { sharedFolders: SHARED, folder: FOLDER },
    );
    expect(plan.refused).toEqual([
      { name: 'notes.txt', reason: 'notShared' },
      { name: 'shot.PNG', reason: 'imageNotShared' },
    ]);
    expect(plan.mentions).toEqual([]);
  });

  it('mentions a shared file by its path in the session’s folder, an image too', () => {
    const plan = planDrop(
      [atPath('/Users/me/Developer/app/src/auth.rs'), atPath('/Users/me/Developer/app/shot.png')],
      { sharedFolders: SHARED, folder: FOLDER },
    );
    expect(plan.mentions).toEqual(['src/auth.rs', 'shot.png']);
    expect(plan.refused).toEqual([]);
  });

  it('mentions a shared file outside the session’s folder by its Linux path', () => {
    const plan = planDrop([atPath('/Users/me/Developer/lib/a.rs')], {
      sharedFolders: ['/Users/me/Developer'],
      folder: FOLDER,
    });
    expect(plan.mentions).toEqual(['/Users/me/Developer/lib/a.rs']);
  });

  it('mentions the session’s folder itself by its whole path', () => {
    const plan = planDrop([atPath(FOLDER)], { sharedFolders: SHARED, folder: FOLDER });
    expect(plan.mentions).toEqual([FOLDER]);
  });

  it('refuses a name a mention cannot carry', () => {
    const plan = planDrop([atPath('/Users/me/Developer/app/My Notes/todo list.md')], {
      sharedFolders: SHARED,
      folder: FOLDER,
    });
    expect(plan.refused).toEqual([{ name: 'todo list.md', reason: 'unsafeName' }]);
  });

  it('maps a Windows path to its Linux mount', () => {
    const plan = planDrop(
      [atPath('C:\\Users\\me\\app\\src\\auth.rs'), atPath('c:\\users\\me\\app\\README.md')],
      { sharedFolders: ['C:\\Users\\me\\app'], folder: '/mnt/cm-host/c/Users/me/app' },
    );
    expect(plan.mentions).toEqual(['src/auth.rs', '/mnt/cm-host/c/users/me/app/README.md']);
  });

  it('takes a file dropped from Explorer into a folder the daemon names in canonical form', () => {
    const plan = planDrop(
      [
        atPath(String.raw`C:\Users\user1\cm-chat-test\other\drag-note.txt`),
        atPath(String.raw`c:\users\User1\cm-chat-test\other\src\a.rs`),
        atPath(String.raw`C:\Users\user1\cm-chat-test\elsewhere\c.txt`),
      ],
      {
        sharedFolders: [String.raw`\\?\C:\Users\user1\cm-chat-test\other`],
        folder: '/mnt/cm-host/c/Users/user1/cm-chat-test/other',
      },
    );
    expect(plan.mentions).toEqual([
      'drag-note.txt',
      '/mnt/cm-host/c/users/User1/cm-chat-test/other/src/a.rs',
    ]);
    expect(plan.refused).toEqual([{ name: 'c.txt', reason: 'notShared' }]);
  });

  it('refuses a Windows path Linux cannot see', () => {
    const plan = planDrop([atPath('\\\\server\\share\\a.txt')], {
      sharedFolders: ['\\\\server\\share'],
      folder: FOLDER,
    });
    expect(plan.refused).toEqual([{ name: 'a.txt', reason: 'notShared' }]);
  });

  it('plans the first 20 items of more and says it cut the rest', () => {
    const many = Array.from({ length: 23 }, (_, index) =>
      atPath(`/Users/me/Developer/app/f${index}.rs`),
    );
    const plan = planDrop(many, { sharedFolders: SHARED, folder: FOLDER });
    expect(plan.mentions).toHaveLength(20);
    expect(plan.isCut).toBe(true);
  });

  it('mentions by the whole path when the session’s folder is not known', () => {
    const plan = planDrop([atPath('/Users/me/Developer/app/a.rs')], {
      sharedFolders: SHARED,
      folder: null,
    });
    expect(plan.mentions).toEqual(['/Users/me/Developer/app/a.rs']);
  });
});
