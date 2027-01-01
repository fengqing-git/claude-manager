import { expect, it } from 'vitest';
import type { QueuedMessage } from '@/gen/proto';
import { withAttachments } from '../attachmentNote';
import { REPORT_HEAD } from '../subSession/subSessionModel';
import { MAX_QUEUE_PREVIEW_CHARS } from '../viewer/limits';
import { waitingWords } from './waitingWords';

const queued = (text: string, change: Partial<QueuedMessage> = {}): QueuedMessage => ({
  id: `id-${text.slice(0, 8)}`,
  key: 'key',
  text,
  images: [],
  isFailed: false,
  ...change,
});

const FROM_PLUGIN = [
  '[Message from plugin “Tidy”, not from the person.]',
  '<<<plugin 0a1b2c3d4e5f>>>',
  'words',
  '<<<end 0a1b2c3d4e5f>>>',
].join('\n');

it('gives every message’s words in order, a file by its path, without the app’s own note', () => {
  const path = '/home/claude/.cache/cm/attachments/0123/notes.pdf';
  const withFile = withAttachments('read this', [path]);
  const words = waitingWords([queued('first'), queued(withFile, { isFailed: true })]);
  expect(words?.map(({ text }) => text)).toEqual(['first', `read this\n- ${path}`]);
  expect(words?.every(({ images }) => images.length === 0)).toBe(true);
  expect(waitingWords([])).toEqual([]);
});

it('gives none when one is not whole here, or is not the person’s', () => {
  const image = { id: 'shot', mediaType: 'image/png', thumbnail: 'AAAA' } as const;
  const others = [
    queued('look', { images: [image as QueuedMessage['images'][number]] }),
    queued('長'.repeat(MAX_QUEUE_PREVIEW_CHARS)),
    queued(FROM_PLUGIN),
    queued(`${REPORT_HEAD} “Tests” is done: all green.`),
  ];
  for (const other of others) expect(waitingWords([queued('first'), other])).toBeNull();
  expect(waitingWords([queued('長'.repeat(MAX_QUEUE_PREVIEW_CHARS - 1))])).toHaveLength(1);
});
