import { describe, expect, it } from 'vitest';
import { DaemonError } from '../../errors';
import { TabPrompts } from './tabPrompts';

const INSTANCE = '11111111-2222-4333-8444-555555555555';

describe('the preview’s prompt history', () => {
  it('pages what each folder was sent, newest first, after the made-up ones', () => {
    const prompts = new TabPrompts();
    prompts.add(INSTANCE, '/work', 'first');
    prompts.add(INSTANCE, '/work', '  ');
    prompts.add(INSTANCE, '/other', 'elsewhere');
    prompts.add(INSTANCE, '/work', 'second');
    const page = prompts.page({ instance: INSTANCE, folder: '/work' });
    expect(page.prompts.slice(0, 3)).toEqual(['second', 'first', 'Summarize the last commit']);
    expect(page.next).toBeUndefined();
  });

  it('keeps its pages where they were as more is sent', () => {
    const prompts = new TabPrompts();
    for (let index = 0; index < 30; index++) prompts.add(INSTANCE, '/work', `p${index}`);
    const first = prompts.page({ instance: INSTANCE, folder: '/work' });
    expect(first.prompts).toHaveLength(25);
    expect(first.prompts[0]).toBe('p29');
    prompts.add(INSTANCE, '/work', 'meanwhile');
    const second = prompts.page({ instance: INSTANCE, folder: '/work', after: first.next });
    expect(second.prompts.slice(0, 2)).toEqual(['p4', 'p3']);
    expect(second.next).toBeUndefined();
  });

  it('refuses a page it did not name', () => {
    const prompts = new TabPrompts();
    for (const after of ['', 'x', '1', '99.0', '1.-1']) {
      expect(() => prompts.page({ instance: INSTANCE, folder: '/work', after })).toThrow(
        DaemonError,
      );
    }
  });
});
