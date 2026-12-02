import { expect, it } from 'vitest';
import { tierLabel } from './tiers';

it('names the speeds Codex lists, and says nothing of the standard one', () => {
  expect(tierLabel('priority')).toBe('Fast');
  expect(tierLabel('ultrafast')).toBe('Ultrafast');
  expect(tierLabel('flex')).toBe('Flex');
  expect(tierLabel('default')).toBeNull();
  expect(tierLabel(undefined)).toBeNull();
});
