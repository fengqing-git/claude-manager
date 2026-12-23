import { describe, expect, it } from 'vitest';
import { mostUrgent } from './foldedActivity';

describe('the mark a folded conversation shows for what is under it', () => {
  it('is an answer wanted first, then work going on, then news, then background tasks', () => {
    expect(mostUrgent(['unseen', 'working', null, 'waiting'])).toBe('waiting');
    expect(mostUrgent(['unseen', null, 'working'])).toBe('working');
    expect(mostUrgent(['tasks', 'unseen'])).toBe('unseen');
    expect(mostUrgent([null, 'tasks'])).toBe('tasks');
    expect(mostUrgent([null, null])).toBeNull();
  });
});
