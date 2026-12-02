import { describe, expect, it } from 'vitest';
import type { AgentOptions } from '@/ipc/types';
import { speedOf, tierLabel, usesMore } from './tiers';

const options: AgentOptions = {
  models: [
    {
      id: 'm',
      label: 'M',
      efforts: [],
      isDefault: true,
      tiers: [{ id: 'priority', label: 'Fast!' }],
    },
  ],
};

describe('a card’s speed', () => {
  it('goes by the agent’s own name once read', () => {
    expect(tierLabel('priority', options)).toBe('Fast!');
    expect(tierLabel('priority')).toBe('Fast');
    expect(tierLabel('ultrafast', options)).toBe('Ultrafast');
    expect(tierLabel('flex')).toBe('Flex');
  });

  it('is marked only for Codex, and only above the standard one', () => {
    expect(speedOf({ tier: 'priority' }, { kind: 'codex' })).toBe('priority');
    expect(speedOf({ tier: 'default' }, { kind: 'codex' })).toBeNull();
    expect(speedOf({}, { kind: 'codex' })).toBeNull();
    expect(speedOf({ tier: 'priority' }, { kind: 'account' })).toBeNull();
    expect(speedOf({ tier: 'priority' }, null)).toBeNull();
  });

  it('knows when its description says it uses more', () => {
    expect(usesMore('1.5x speed, increased usage')).toBe(true);
    expect(usesMore('Uses more credits')).toBe(true);
    expect(usesMore('The fastest available responses for latency-sensitive work.')).toBe(false);
    expect(usesMore(undefined)).toBe(false);
  });
});
