import { describe, expect, it } from 'vitest';
import type { QueuedMessage } from '@/gen/proto';
import { placeSaid, type Said } from './outbox';

const said = (key: string, text: string, at = 1000): Said => ({ key, text, at });
const entry = (id: string, text: string, key = `lead-${id}`): QueuedMessage => ({
  id,
  key,
  text,
  images: [],
  isFailed: false,
  stage: 'waiting',
});
const row = (text: string, at = 2000) => ({ at, text });
const keys = (list: readonly Said[]) => list.map((each) => each.key);

describe('where a message to 駕駛員 is', () => {
  it('is nowhere yet, then in the queue, then a row', () => {
    const one = [said('a', '先修登入')];
    expect(keys(placeSaid(one, [], []).left)).toEqual(['a']);
    const queued = placeSaid(one, [entry('q1', '先修登入')], []);
    expect(queued.queued.get('q1')?.key).toBe('a');
    expect(queued.left).toEqual([]);
    expect(keys(placeSaid(one, [], [row('先修登入')]).read)).toEqual(['a']);
  });

  it('is not another’s entry, nor a row from before it was sent', () => {
    const one = [said('a', '繼續')];
    expect(keys(placeSaid(one, [entry('q1', '繼續', 'b2f0')], []).left)).toEqual(['a']);
    expect(keys(placeSaid(one, [], [row('繼續', 500)]).left)).toEqual(['a']);
    expect(keys(placeSaid(one, [], [row('先不要繼續測試')]).left)).toEqual(['a']);
  });

  it('counts the same words twice', () => {
    const two = [said('a', '繼續'), said('b', '繼續', 1500)];
    const half = placeSaid(two, [entry('q2', '繼續')], [row('繼續')]);
    expect(keys(half.read)).toEqual(['a']);
    expect(half.queued.get('q2')?.key).toBe('b');
    expect(keys(placeSaid(two, [], [row('繼續')]).left)).toEqual(['b']);
    expect(keys(placeSaid(two, [], [row('繼續\n\n繼續')]).read)).toEqual(['a', 'b']);
  });

  it('is one of several that went in as one prompt', () => {
    const two = [said('a', '先修登入'), said('b', '再補一個測試')];
    expect(keys(placeSaid(two, [], [row('先修登入\n\n再補一個測試')]).read)).toEqual(['a', 'b']);
  });

  it('is known by its key first, under whichever words', () => {
    const one = [said('k1', '先修登入')];
    expect(placeSaid(one, [entry('q1', '先修登入', 'k1')], []).queued.get('q1')?.key).toBe('k1');
    const cut = '很長的說明 '.repeat(500).trim();
    const shown = [said('k1', [...cut].slice(0, 500).join(''))];
    expect(placeSaid(shown, [entry('q1', cut)], []).queued.get('q1')?.key).toBe('k1');
  });

  it('is known by the key the daemon put it in under, whatever became of its pictures', () => {
    const one = [{ ...said('k1', '照這張改'), photos: 2 }];
    const without = '照這張改\n\n[2 pictures that came with this could not be attached.]';
    const queue = [entry('q1', without, 'lead-0a1b2c3d4e5f-k1')];
    expect(placeSaid(one, queue, []).queued.get('q1')?.key).toBe('k1');
    expect(keys(placeSaid(one, [], [row(without)]).read)).toEqual(['k1']);
  });

  it('is a row of pictures when it was pictures alone', () => {
    const alone = [
      { ...said('a', ''), photos: 1 },
      { ...said('b', ''), photos: 1 },
    ];
    expect(keys(placeSaid(alone, [], [row('改這裡')]).left)).toEqual(['a', 'b']);
    const half = placeSaid(alone, [], [{ ...row(''), photos: 1 }]);
    expect([keys(half.read), keys(half.left)]).toEqual([['a'], ['b']]);
  });

  it('is a long one the queue shows only the start of', () => {
    const long = '很長的說明 '.repeat(500).trim();
    const shown = [...long].slice(0, 2000).join('');
    expect(placeSaid([said('a', long)], [entry('q1', shown)], []).queued.get('q1')?.key).toBe('a');
    expect(keys(placeSaid([said('a', long)], [], [row(long)]).read)).toEqual(['a']);
  });
});
