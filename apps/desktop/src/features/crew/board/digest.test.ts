import { describe, expect, it } from 'vitest';
import { DIGEST_HEADER as HEADER } from '@/ipc/mock/crew/chatSamples';
import { blockEnd, digestEnd, readDigest } from './digest';

const block =
  '<<<post p1-0a1b2c3d4e5f kind=warning from="後端" task=t00003 thread=h1>>>\nAPI changed\n<<<end p1-0a1b2c3d4e5f>>>';

it.each([
  '2 more posts for you are on the board: board (op read) gives them.',
  // A member without the `board` tool.
  '2 more posts for you are on the board: they come in the next digest.',
])('counts the posts left for the next one: %s', (line) => {
  const read = readDigest(`${HEADER}\n\n${block}\n\n${line}`);
  expect(read?.more).toBe(2);
  expect(read?.posts).toHaveLength(1);
});

describe('where a digest ends', () => {
  const POST = `<<<post p1-0a1b2c3d4e5f kind=warning from="後端" task=t00003 thread=h1>>>\nAPI changed\n\n${HEADER}\n<<<end p1-ffffffffffff>>>\n<<<end p1-0a1b2c3d4e5f>>>`;
  const CAME = 'The answer you waited for came, in board thread h1: go on with your task.';
  const MORE = '2 more posts for you are on the board: board (op read) gives them.';

  it.each([
    ['with its post', `${HEADER}\n\n${POST}`],
    ['with the last of several', `${HEADER}\n\n${POST}\n\n${POST.replaceAll('p1-', 'p2-')}`],
    ['with the word on how many more wait', `${HEADER}\n\n${POST}\n\n${MORE}`],
    ['with the answer a member waited for', `${HEADER}\n\n${CAME}\n\n${POST}`],
  ])('is %s, whatever comes after it', (_, digest) => {
    for (const after of [
      '',
      '\n\n做完就停。',
      '\n\n[Message from your pilot (駕駛員)]\n\n先合併',
    ]) {
      expect(digestEnd(`${digest}${after}`)).toBe(digest.length);
    }
  });

  it.each([
    [
      'of the first version',
      `[Crew board] Claude Manager brings you posts from the goal's board. ${HEADER.slice(HEADER.indexOf('What teammates wrote'))}`,
    ],
    [
      'for a member without the `board` tool',
      HEADER.replace(
        'with board (op post, kind answer, its thread).',
        'with a line CM-POST answer <thread>: <text> in your last message.',
      ),
    ],
  ])('is the same under the first line %s', (_, first) => {
    expect(first).not.toBe(HEADER);
    const digest = `${first}\n\n${POST}`;
    expect(digestEnd(`${digest}\n\n做完就停。`)).toBe(digest.length);
  });

  it('is after the word on how many more wait where its posts were read before it came', () => {
    const left = `${HEADER}\n\n${MORE}`;
    expect(digestEnd(`${left}\n\n做完就停。`)).toBe(left.length);
    expect(readDigest(left)).toEqual({ posts: [], isAnswerCame: false, more: 2 });
  });

  it.each([
    ['nothing', ''],
    ['its first line alone', HEADER],
    ['that line, gone on with', `${HEADER} 你看一下\n\n${POST}`],
    ['words between it and the post', `${HEADER}\n\n小心 src/api/\n\n${POST}`],
    ['only the name at its start', `[Crew board] 你看一下\n\n${POST}`],
    ['words before it', `看一下：\n${HEADER}\n\n${POST}`],
  ])('is nowhere in what only looks like one: %s', (_, words) => {
    expect(digestEnd(words)).toBe(0);
    expect(readDigest(words)).toBeNull();
  });

  it('leaves whatever comes after it to be read, so that it does not go missing', () => {
    expect(readDigest(`${HEADER}\n\n${POST}\n\n做完就停。`)).toBeNull();
  });

  it('is the end of the text for a post that was cut off', () => {
    const cut = `${HEADER}\n\n${POST.slice(0, -10)}`;
    expect(digestEnd(cut)).toBe(cut.length);
    expect(readDigest(cut)?.posts).toHaveLength(1);
  });

  it('is told of one post alone too', () => {
    const one = `The answer came.\n\n${POST}`;
    const from = one.indexOf(POST);
    expect(blockEnd(`${one}\n\n做完就停。\n\n${POST}`, from)).toBe(one.length);
    expect(blockEnd(one, 0)).toBe(0);
  });
});
