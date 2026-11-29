import { describe, expect, it } from 'vitest';
import { avatarOf, draftProblems, NEW_ROLE, previewAvatar } from './roleDraft';
import { readRolePicture } from './rolePicture';

const PNG = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a];

describe('a role draft', () => {
  it('keeps each kind of avatar’s own choice and sends the one picked', () => {
    const draft = { ...NEW_ROLE, icon: 'data' as const, color: 'teal' as const, text: 'UI' };
    expect(avatarOf({ ...draft, kind: 'icon' })).toEqual({
      kind: 'icon',
      icon: 'data',
      color: 'teal',
    });
    expect(avatarOf({ ...draft, kind: 'text' })).toEqual({
      kind: 'text',
      text: 'UI',
      color: 'teal',
    });
    // A new picture goes once the role exists; until then the role keeps what it has.
    expect(
      avatarOf({ ...draft, kind: 'image' }, { kind: 'text', text: '資', color: 'red' }),
    ).toEqual({ kind: 'text', text: '資', color: 'red' });
    expect(avatarOf({ ...draft, kind: 'image', storedVersion: 'v1' })).toEqual({
      kind: 'image',
      version: 'v1',
    });
    expect(previewAvatar({ ...draft, kind: 'text', text: ' ' })).toEqual({
      kind: 'text',
      text: '?',
      color: 'teal',
    });
  });

  it('is checked against the daemon’s limits', () => {
    expect(draftProblems({ ...NEW_ROLE, name: '' })).toMatchObject({ name: 'nameRequired' });
    expect(draftProblems({ ...NEW_ROLE, name: '名'.repeat(33) })).toMatchObject({
      name: 'nameTooLong',
    });
    expect(draftProblems({ ...NEW_ROLE, name: 'x', duty: '字'.repeat(1400) })).toMatchObject({
      duty: 'dutyTooLong',
    });
    expect(draftProblems({ ...NEW_ROLE, name: 'x', kind: 'text', text: '🙂🙂' })).toEqual({});
    expect(draftProblems({ ...NEW_ROLE, name: 'x', kind: 'image' })).toEqual({
      image: 'pictureRequired',
    });
  });
});

describe('a role picture', () => {
  it('is a PNG, JPEG, WebP or GIF of at most 10 MB, read from its bytes', async () => {
    expect(await readRolePicture(new Blob([new Uint8Array(PNG)]))).toMatchObject({
      picture: { kind: 'png' },
    });
    expect(await readRolePicture(new Blob(['GIF89a......']))).toMatchObject({
      picture: { kind: 'gif' },
    });
    expect(await readRolePicture(new Blob(['%PDF-1.7']))).toEqual({ problem: 'unsupported' });
    expect(await readRolePicture(new Blob([]))).toEqual({ problem: 'empty' });
    const big = new Uint8Array(10 * 1024 * 1024 + 1);
    big.set(PNG);
    expect(await readRolePicture(new Blob([big]))).toEqual({ problem: 'tooLarge' });
  });
});
