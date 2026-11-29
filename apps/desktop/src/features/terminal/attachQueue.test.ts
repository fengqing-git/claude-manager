import { afterEach, describe, expect, it, vi } from 'vitest';
import { AttachQueue } from './attachQueue';

/** A job that ends when the test says so. */
function gate() {
  let open: () => void = () => {};
  const done = new Promise<void>((resolve) => {
    open = resolve;
  });
  return { done, open };
}

afterEach(() => {
  vi.useRealTimers();
});

describe('attaching held tabs again', () => {
  it('runs at most four at a time, the next starting as one finishes', async () => {
    const queue = new AttachQueue(4);
    const gates = Array.from({ length: 6 }, gate);
    const started: number[] = [];
    gates.forEach((job, index) => {
      queue.add(`tab-${index}`, () => {
        started.push(index);
        return job.done;
      });
    });
    await vi.waitFor(() => expect(started).toEqual([0, 1, 2, 3]));
    expect(queue.active).toHaveLength(4);
    gates[1]?.open();
    await vi.waitFor(() => expect(started).toEqual([0, 1, 2, 3, 4]));
    expect(queue.active).toHaveLength(4);
  });

  it('puts the tab on screen first, and one that comes on screen next', async () => {
    const queue = new AttachQueue(1);
    const first = gate();
    const started: string[] = [];
    const job = (key: string) => () => {
      started.push(key);
      return key === 'busy' ? first.done : Promise.resolve();
    };
    queue.add('busy', job('busy'));
    queue.add('a', job('a'));
    queue.add('b', job('b'));
    queue.add('shown', job('shown'), true);
    queue.promote('b');
    first.open();
    await vi.waitFor(() => expect(started).toEqual(['busy', 'b', 'shown', 'a']));
  });

  it('adds a tab once, and lets a job that never answers give its place up', async () => {
    vi.useFakeTimers();
    const queue = new AttachQueue(1, 1000);
    const started: string[] = [];
    queue.add('stuck', () => {
      started.push('stuck');
      return new Promise<void>(() => {});
    });
    queue.add('stuck', () => Promise.resolve());
    queue.add('next', async () => {
      started.push('next');
    });
    await vi.advanceTimersByTimeAsync(0);
    expect(started).toEqual(['stuck']);
    await vi.advanceTimersByTimeAsync(1000);
    expect(started).toEqual(['stuck', 'next']);
  });

  it('drops what still waits when cleared, and survives a job that throws', async () => {
    const queue = new AttachQueue(1);
    const started: string[] = [];
    queue.add('broken', () => {
      started.push('broken');
      throw new Error('no terminal');
    });
    queue.add('dropped', async () => {
      started.push('dropped');
    });
    queue.clear();
    queue.add('after', async () => {
      started.push('after');
    });
    await vi.waitFor(() => expect(started).toEqual(['broken', 'after']));
  });
});
