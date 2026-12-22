import { describe, expect, it } from 'vitest';
import { shareMacDisk } from './diskPlaces';

const HOME = '/Users/me/Library/Application Support/Claude Manager/vm';
const T7 = '/Volumes/T7/Claude Manager Linux';

describe('places a sandbox moves between without a copy', () => {
  it.each([
    [HOME, '/Users/me/Sandboxes/Claude Manager Linux', true],
    [T7, '/Volumes/T7/Other/Claude Manager Linux', true],
    [HOME, T7, false],
    [T7, '/Volumes/T5/Claude Manager Linux', false],
    // Windows copies on one drive too.
    ['D:\\Claude Manager Linux', 'D:\\Other\\Claude Manager Linux', false],
  ])('%s to %s: %s', (from, to, isFree) => {
    expect(shareMacDisk(from, to)).toBe(isFree);
    expect(shareMacDisk(to, from)).toBe(isFree);
  });
});
