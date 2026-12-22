import { describe, expect, it } from 'vitest';
import type { DeskNoticeSource } from '@/ipc/types';
import { FakeShell } from '../testing/fakeShell';
import { Pictures, pictureOf } from './pictures';

const source: DeskNoticeSource = {
  account: { id: 'a', name: 'Work', color: 'blue', avatar: 'v1' },
};
const wanted = pictureOf(source);
if (!wanted) throw new Error('an account with a picture has one');

const PNG = 'data:image/png;base64,AAAA';

describe('the pictures', () => {
  it('are asked for once', async () => {
    const shell = new FakeShell();
    shell.answer('instance.avatar', () => ({ dataUrl: PNG }));
    const pictures = new Pictures(shell);
    expect(pictures.now(wanted.key)).toBeNull();
    const both = await Promise.all([pictures.load(wanted), pictures.load(wanted)]);
    expect(both).toEqual([PNG, PNG]);
    expect(await pictures.load(wanted)).toBe(PNG);
    expect(pictures.now(wanted.key)).toBe(PNG);
    expect(shell.callsOf('instance.avatar')).toEqual([{ instance: 'a' }]);
  });

  it('are never an address', async () => {
    const shell = new FakeShell();
    for (const dataUrl of ['https://example.com/a.png', 'data:text/html,hi', 'file:///a.png']) {
      shell.answer('instance.avatar', () => ({ dataUrl }));
      expect(await new Pictures(shell).load(wanted)).toBeNull();
    }
  });

  it('are asked for again after one that failed', async () => {
    const shell = new FakeShell();
    shell.answer('instance.avatar', () => {
      throw new Error('gone');
    });
    const pictures = new Pictures(shell);
    expect(await pictures.load(wanted)).toBeNull();
    shell.answer('instance.avatar', () => ({ dataUrl: PNG }));
    expect(await pictures.load(wanted)).toBe(PNG);
  });

  it('belong to whoever the card is about', () => {
    expect(pictureOf({})).toBeNull();
    expect(pictureOf({ account: { id: 'a', name: 'Work', color: 'blue' } })).toBeNull();
    expect(pictureOf({ plugin: { id: 'p', slug: 's', name: 'P' } })?.key).toBe('plugin:p');
    const member = {
      name: 'Pilot',
      card: { project: 'p', member: 'm', avatar: { kind: 'image', version: 'v2' } as const },
    };
    // A member's own face, not that of the account it works with.
    expect(pictureOf({ ...source, member })?.key).toBe('member:p:m:v2');
  });
});
