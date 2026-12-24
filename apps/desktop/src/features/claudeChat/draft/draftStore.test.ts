import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MAX_PROMPT_CHARS, type PendingFile, type PendingImage } from '../composerFiles';
import {
  addDraftFiles,
  addDraftImages,
  asDraft,
  dropUnsure,
  EMPTY_DRAFT,
  forgetDraft,
  readDraft,
  removeDraftFile,
  removeDraftImage,
  restoreDraft,
  restoreWaiting,
  setDraftText,
  takeDraft,
  unsureSendOf,
  useDraftStore,
} from './draftStore';

const TAB = 'tab-1';
const released = vi.hoisted(() => [] as string[]);

vi.mock('../kit/imageBlobs', () => ({
  releaseImage: (url: string) => released.push(url),
}));

function image(id: string): PendingImage {
  return { id, ext: 'png', preview: `blob:${id}`, file: new Blob([id], { type: 'image/png' }) };
}

function file(id: string): PendingFile {
  return { id, name: `${id}.pdf`, file: new Blob([id]) };
}

const fileIds = () => readDraft(TAB).files.map((item) => item.id);

beforeEach(() => {
  released.length = 0;
});
afterEach(() => useDraftStore.setState({ drafts: {} }));

describe('a message that may have gone', () => {
  const unsure = {
    key: 'send-1',
    sent: 'fix it',
    at: 1,
    epoch: 'epoch1',
    text: 'fix it',
    images: ['a'],
    files: ['notes'],
  };
  const put = () =>
    restoreDraft(TAB, { text: 'fix it', images: [image('a')], files: [file('notes')], unsure });

  it('is known as long as nothing in it changed, in whichever tab the box goes on', () => {
    put();
    expect(unsureSendOf(readDraft(TAB))).toBe(unsure);
    restoreDraft('tab-2', takeDraft(TAB));
    expect(unsureSendOf(readDraft('tab-2'))).toBe(unsure);
    addDraftImages('tab-2', [image('b')]);
    expect(unsureSendOf(readDraft('tab-2'))).toBeNull();
    removeDraftImage('tab-2', 'b');
    setDraftText('tab-2', 'fix it now');
    expect(unsureSendOf(readDraft('tab-2'))).toBeNull();
    expect(readDraft('tab-2').unsure).toBe(unsure);
  });

  it('takes only what is its own out of the box, and lets go of its previews', () => {
    put();
    restoreDraft(TAB, { text: '', images: [], files: [] });
    setDraftText(TAB, 'fix it\nand test it');
    addDraftImages(TAB, [image('b')]);
    addDraftFiles(TAB, [file('more')]);
    dropUnsure(TAB);
    const { text, images, unsure: left } = readDraft(TAB);
    expect([text, images.map(({ id }) => id), fileIds(), left]).toEqual([
      'and test it',
      ['b'],
      ['more'],
      undefined,
    ]);
    expect(released).toEqual(['blob:a']);
  });

  it('leaves words the person changed since, and those that only begin like it', () => {
    for (const text of ['fix that', 'fix items']) {
      put();
      setDraftText(TAB, text);
      dropUnsure(TAB);
      expect(readDraft(TAB)).toMatchObject({
        text,
        images: [{ id: 'a' }],
        files: [{ id: 'notes' }],
      });
      expect(readDraft(TAB).unsure).toBeUndefined();
      takeDraft(TAB);
    }
  });
});

describe('the draft store', () => {
  it('keeps each tab’s text, cut where the box cuts it', () => {
    setDraftText(TAB, 'hello');
    setDraftText('tab-2', 'other');
    expect(readDraft(TAB).text).toBe('hello');
    setDraftText(TAB, 'x'.repeat(MAX_PROMPT_CHARS + 10));
    expect(readDraft(TAB).text).toHaveLength(MAX_PROMPT_CHARS);
    expect(readDraft('tab-3')).toBe(EMPTY_DRAFT);
  });

  it('puts words back whole, past what the box takes, and then only lets them get fewer', () => {
    const typed = 'x'.repeat(MAX_PROMPT_CHARS);
    setDraftText(TAB, typed);
    restoreDraft(TAB, { text: 'first', images: [], files: [] });
    const whole = `first\n${typed}`;
    const isBox = (text: string) => readDraft(TAB).text === text;
    expect(isBox(whole)).toBe(true);
    for (const more of [`${whole} and more`, `more, then ${whole}`]) {
      setDraftText(TAB, more);
      expect(isBox(whole)).toBe(true);
    }
    setDraftText(TAB, whole.slice(1));
    expect(isBox(whole.slice(1))).toBe(true);
  });

  it('takes five photos and releases the ones that found no room', () => {
    expect(addDraftImages(TAB, ['a', 'b', 'c'].map(image))).toBe(0);
    expect(addDraftImages(TAB, ['d', 'e', 'f', 'g'].map(image))).toBe(2);
    expect(readDraft(TAB).images.map((item) => item.id)).toEqual(['a', 'b', 'c', 'd', 'e']);
    expect(released).toEqual(['blob:f', 'blob:g']);
  });

  it('releases a photo that is removed, and every photo of a forgotten draft', () => {
    addDraftImages(TAB, ['a', 'b'].map(image));
    setDraftText(TAB, 'words');
    removeDraftImage(TAB, 'a');
    expect(released).toEqual(['blob:a']);
    forgetDraft(TAB);
    expect(released).toEqual(['blob:a', 'blob:b']);
    expect(readDraft(TAB)).toBe(EMPTY_DRAFT);
    expect(useDraftStore.getState().drafts).toEqual({});
  });

  it('hands the draft over without releasing it, and puts it back ahead of what was typed since', () => {
    setDraftText(TAB, 'first');
    addDraftImages(TAB, [image('a')]);
    const taken = takeDraft(TAB);
    expect(readDraft(TAB)).toBe(EMPTY_DRAFT);
    setDraftText(TAB, 'typed since');
    addDraftImages(TAB, [image('b')]);
    restoreDraft(TAB, taken);
    expect(readDraft(TAB).text).toBe('first\ntyped since');
    expect(readDraft(TAB).images.map((item) => item.id)).toEqual(['a', 'b']);
    expect(released).toEqual([]);
  });

  it('gives messages that can no longer wait back to the box, photos while there is room', () => {
    setDraftText(TAB, 'draft');
    addDraftImages(TAB, [image('x')]);
    restoreWaiting(TAB, [
      { id: '1', text: 'one', images: ['a', 'b', 'c'].map(image), state: 'waiting' },
      { id: '2', text: 'two', images: ['d', 'e'].map(image), state: 'failed' },
    ]);
    expect(readDraft(TAB).text).toBe('one\n\ntwo\n\ndraft');
    expect(readDraft(TAB).images.map((item) => item.id)).toEqual(['a', 'b', 'c', 'd', 'e']);
    expect(released).toEqual(['blob:x']);
  });

  it('takes ten files, keeps a box that holds only files, and lets one go', () => {
    expect(addDraftFiles(TAB, [file('a')])).toBe(0);
    expect(useDraftStore.getState().drafts[TAB]?.files).toHaveLength(1);
    expect(addDraftFiles(TAB, 'bcdefghijkl'.split('').map(file))).toBe(2);
    expect(fileIds()).toEqual('abcdefghij'.split(''));
    for (const id of 'bcdefghij') removeDraftFile(TAB, id);
    expect(fileIds()).toEqual(['a']);
    removeDraftFile(TAB, 'a');
    expect(useDraftStore.getState().drafts).toEqual({});
  });

  it('puts files back ahead of newer ones, all of them even past ten', () => {
    addDraftFiles(TAB, 'abcdef'.split('').map(file));
    const taken = takeDraft(TAB);
    expect(readDraft(TAB)).toBe(EMPTY_DRAFT);
    addDraftFiles(TAB, 'uvwxyz'.split('').map(file));
    restoreDraft(TAB, taken);
    expect(fileIds()).toEqual('abcdefuvwxyz'.split(''));
  });

  it('carries the files, not the previews, to another tab', () => {
    setDraftText(TAB, 'go');
    addDraftImages(TAB, [image('a')]);
    addDraftFiles(TAB, [file('f')]);
    const draft = asDraft(readDraft(TAB));
    expect(draft.text).toBe('go');
    expect(draft.images[0]).toBeInstanceOf(Blob);
    expect(draft.files).toEqual(readDraft(TAB).files);
  });
});
