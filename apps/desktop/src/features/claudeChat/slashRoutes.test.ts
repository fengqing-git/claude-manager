import { describe, expect, it } from 'vitest';
import { slashRoute } from './slashRoutes';

describe('slashRoute', () => {
  it.each([
    ['/context', 'context'],
    ['/model', 'model'],
    ['/effort high', 'model'],
    ['/cost', 'usage'],
    ['/config', 'terminal'],
    ['/compact keep the plan', 'pass'],
    ['/some-skill', 'pass'],
  ])('sends %s to %s', (text, route) => {
    expect(slashRoute(text)).toBe(route);
  });

  it('leaves ordinary text alone', () => {
    expect(slashRoute('fix the /tmp path')).toBeNull();
    expect(slashRoute('')).toBeNull();
  });
});
