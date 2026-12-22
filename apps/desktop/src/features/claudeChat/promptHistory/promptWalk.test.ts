import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PromptHistoryPage } from '@/gen/proto';
import type { PendingFile, PendingImage } from '../composerFiles';
import {
  addDraftFiles,
  addDraftImages,
  forgetDraft,
  readDraft,
  setDraftText,
  takeDraft,
} from '../draft/draftStore';
import { forgetPromptHistory, leaveWalk, settleWalk, walkDown, walkUp } from './promptWalk';

const pages = vi.hoisted(() => ({
  load: vi.fn(
    async (_tabId: string, _after: string | null): Promise<PromptHistoryPage | null> => null,
  ),
}));

vi.mock('./historyPages', () => ({ loadPage: pages.load }));

const TAB = 'tab-walk';
const put = vi.fn((text: string, _caret: number) => setDraftText(TAB, text));
const box = () => readDraft(TAB).text;
const lastCaret = () => put.mock.lastCall?.[1];
const settle = () => new Promise((done) => setTimeout(done, 0));

const photo = (preview: string): PendingImage => ({
  id: preview,
  ext: 'png',
  file: new File(['x'], 'x.png', { type: 'image/png' }),
  preview,
});
const paper = (name: string): PendingFile => ({ id: name, name, file: new File(['x'], name) });

/** The pages loads get, in turn. */
function answer(...answers: (PromptHistoryPage | null)[]) {
  for (const page of answers) pages.load.mockResolvedValueOnce(page);
}

/** A page that comes only when told. */
function held() {
  let give: (page: PromptHistoryPage | null) => void = () => {};
  pages.load.mockReturnValueOnce(new Promise((done) => (give = done)));
  return (page: PromptHistoryPage | null) => give(page);
}

beforeEach(() => {
  pages.load.mockReset();
  put.mockClear();
  URL.revokeObjectURL = vi.fn();
});

afterEach(() => {
  forgetPromptHistory(TAB);
  forgetDraft(TAB);
});

describe('a walk through the prompt history', () => {
  it('asks for the first page on the first ↑ only, the newest prompt shown with the caret at its end', async () => {
    setDraftText(TAB, 'my draft');
    answer({ prompts: ['newest', 'older', 'oldest'] });
    expect(walkUp(TAB, put)).toBe(true);
    await settle();
    expect(box()).toBe('newest');
    expect(lastCaret()).toBe('newest'.length);
    expect(walkUp(TAB, put)).toBe(true);
    expect(box()).toBe('older');
    expect(pages.load.mock.calls).toEqual([[TAB, null]]);
  });

  it('shows the newer prompt on ↓ with the caret at its start, and the draft past the newest', async () => {
    setDraftText(TAB, 'my draft');
    answer({ prompts: ['newest', 'older'] });
    walkUp(TAB, put);
    await settle();
    walkUp(TAB, put);
    expect(walkDown(TAB, put)).toBe(true);
    expect(box()).toBe('newest');
    expect(lastCaret()).toBe(0);
    expect(walkDown(TAB, put)).toBe(true);
    expect(box()).toBe('my draft');
    expect(lastCaret()).toBe('my draft'.length);
    expect(walkDown(TAB, put)).toBe(false);
  });

  it('keeps the draft’s photos and files aside, and keeps those added meanwhile on the way back', async () => {
    const [image, kept, added] = [photo('blob:kept'), paper('kept.txt'), paper('added.txt')];
    setDraftText(TAB, 'look');
    addDraftImages(TAB, [image]);
    addDraftFiles(TAB, [kept]);
    answer({ prompts: ['newest'] });
    walkUp(TAB, put);
    await settle();
    expect(readDraft(TAB)).toEqual({ text: 'newest', images: [], files: [] });
    addDraftFiles(TAB, [added]);
    walkDown(TAB, put);
    const back = readDraft(TAB);
    expect(back.text).toBe('look');
    expect(back.images).toEqual([image]);
    expect(back.files.map((file) => file.name)).toEqual(['kept.txt', 'added.txt']);
  });

  it('asks for the next page at the end of those loaded, and leaves ↑ to the field past the last', async () => {
    answer({ prompts: ['p1', 'p2'], next: 'n1' }, { prompts: ['p3'] });
    walkUp(TAB, put);
    await settle();
    walkUp(TAB, put);
    expect(box()).toBe('p2');
    expect(walkUp(TAB, put)).toBe(true);
    await settle();
    expect(box()).toBe('p3');
    expect(walkUp(TAB, put)).toBe(false);
    expect(box()).toBe('p3');
    expect(pages.load.mock.calls).toEqual([
      [TAB, null],
      [TAB, 'n1'],
    ]);
  });

  it('counts the presses made while a page loads', async () => {
    const give = held();
    walkUp(TAB, put);
    walkUp(TAB, put);
    walkUp(TAB, put);
    walkDown(TAB, put);
    give({ prompts: ['a', 'b', 'c', 'd'] });
    await settle();
    expect(box()).toBe('b');
    expect(pages.load).toHaveBeenCalledTimes(1);
  });

  it('is no walk when ↓ takes back every ↑ before the first page came', async () => {
    setDraftText(TAB, 'draft');
    const give = held();
    walkUp(TAB, put);
    expect(walkDown(TAB, put)).toBe(true);
    give({ prompts: ['newest'] });
    await settle();
    expect(box()).toBe('draft');
    expect(walkDown(TAB, put)).toBe(false);
  });

  it('leaves the box alone when the person typed while the first page loaded', async () => {
    setDraftText(TAB, 'a');
    const give = held();
    walkUp(TAB, put);
    setDraftText(TAB, 'ab');
    give({ prompts: ['newest'] });
    await settle();
    expect(box()).toBe('ab');
    expect(put).not.toHaveBeenCalled();
  });

  it('changes nothing when there is no history, or it cannot be read', async () => {
    setDraftText(TAB, 'draft');
    answer({ prompts: [] }, null);
    walkUp(TAB, put);
    await settle();
    walkUp(TAB, put);
    await settle();
    expect(box()).toBe('draft');
    expect(put).not.toHaveBeenCalled();
    expect(walkDown(TAB, put)).toBe(false);
  });

  it('gives the draft back once the prompt shown went or waits, and keeps the walk when it stayed', async () => {
    setDraftText(TAB, 'draft');
    answer({ prompts: ['newest'] }, { prompts: ['newest'] });
    walkUp(TAB, put);
    await settle();
    settleWalk(TAB, 'kept');
    expect(box()).toBe('newest');
    takeDraft(TAB);
    settleWalk(TAB, 'sent');
    expect(box()).toBe('draft');
    expect(walkDown(TAB, put)).toBe(false);
    walkUp(TAB, put);
    await settle();
    expect(pages.load).toHaveBeenCalledTimes(2);
  });

  it('puts the draft back in place of the prompt when something else fills the box', async () => {
    setDraftText(TAB, 'draft');
    answer({ prompts: ['newest'] });
    walkUp(TAB, put);
    await settle();
    leaveWalk(TAB);
    expect(box()).toBe('draft');
    expect(walkDown(TAB, put)).toBe(false);
  });

  it('releases the photos it kept aside when the tab closes', async () => {
    addDraftImages(TAB, [photo('blob:kept')]);
    answer({ prompts: ['newest'] });
    walkUp(TAB, put);
    await settle();
    forgetPromptHistory(TAB);
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:kept');
    expect(walkDown(TAB, put)).toBe(false);
  });
});
