import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  PROVIDERS,
  type ProvidersOfAccount,
  type SaidProvider,
} from '@/features/claudeChat/provider';
import { sampleInstance } from '@/test/fixtures';
import { commandsOf, exampleCommands } from './accountCommands';
import { commandOf } from './accountStatus';

/** An agent this computer's terminal cannot open. */
const terminal = vi.hoisted(() => ({ lacks: null as string | null }));
vi.mock('@/features/claudeChat/provider', async (importOriginal) => {
  const real = await importOriginal<typeof import('@/features/claudeChat/provider')>();
  const hasCommand = (said: SaidProvider) =>
    real.hasCommand(said) && real.providerOf(said) !== terminal.lacks;
  return { ...real, hasCommand };
});

afterEach(() => {
  terminal.lacks = null;
});

const { instance } = sampleInstance('personal');
const BOTH = { hasClaude: true, hasCodex: true };
const CODEX = { hasClaude: false, hasCodex: true };
const ANTIGRAVITY = { hasClaude: false, hasAntigravity: true };
const namesOf = (has: ProvidersOfAccount) =>
  commandsOf({ instance: { ...instance, ...has } }).map(({ command }) => command);

describe('the commands of an account', () => {
  it('are for those agents alone that this computer’s terminal can open', () => {
    terminal.lacks = 'codex';
    expect(namesOf(BOTH)).toEqual(['claude2']);
    expect(namesOf(CODEX)).toEqual([]);
    expect(exampleCommands(PROVIDERS)).toEqual(['claude1', 'agy1']);
  });

  it('are one for each agent, in the order they are always listed in', () => {
    expect(namesOf({})).toEqual(['claude2']);
    expect(namesOf(BOTH)).toEqual(['claude2', 'codex2']);
    expect(namesOf(CODEX)).toEqual(['codex2']);
    expect(namesOf({ ...BOTH, hasAntigravity: true })).toEqual(['claude2', 'codex2', 'agy2']);
    expect(namesOf(ANTIGRAVITY)).toEqual(['agy2']);
    expect(commandOf({ instance: { ...instance, ...ANTIGRAVITY } })).toBe('agy2');
    expect(commandsOf({ instance: { ...instance, ...BOTH } })[1]).toEqual({
      provider: 'codex',
      command: 'codex2',
    });
  });

  it('are shown by those of a first account that has every agent', () => {
    expect(exampleCommands(PROVIDERS)).toEqual(['claude1', 'codex1', 'agy1']);
  });
});
