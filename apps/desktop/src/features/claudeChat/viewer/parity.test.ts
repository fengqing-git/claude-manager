// The same conversations both ways (stage2.md, 6 測試): the app's own reducer fed the bridge's
// messages, and the viewer fed the events the engine sends for them, give the same `ChatState`
// at every checkpoint, once the differences `knownDifferences.ts` explains are applied.
import { describe, expect, it } from 'vitest';
import { fullInput } from '../PermissionCard';
import { toolTarget } from '../toolSummary';
import { CARD_SCENARIOS } from './fixtures/cardScenarios';
import { DESKTOP_SCENARIOS } from './fixtures/desktopScenarios';
import { cardOfInput } from './fixtures/engineCuts';
import { type Checkpoint, Parity } from './fixtures/parity';
import { SESSION_SCENARIOS } from './fixtures/sessionScenarios';
import { type Scenario, TURN_SCENARIOS } from './fixtures/turnScenarios';
import { applyKnown, KNOWN_DIFFERENCES, type KnownId } from './knownDifferences';
import { permissionInput } from './toCard';

const SCENARIOS: readonly Scenario[] = [
  ...TURN_SCENARIOS,
  ...CARD_SCENARIOS,
  ...SESSION_SCENARIOS,
  ...DESKTOP_SCENARIOS,
];

function played(scenario: Scenario): Parity {
  const parity = new Parity();
  scenario.play(parity);
  return parity;
}

const runs = SCENARIOS.map((scenario) => ({ scenario, parity: played(scenario) }));

describe('the daemon’s way and the app’s own give the same chat', () => {
  for (const { scenario, parity } of runs) {
    describe(scenario.name, () => {
      it('has checkpoints', () => {
        expect(parity.checkpoints.length).toBeGreaterThan(0);
      });
      for (const checkpoint of parity.checkpoints) {
        it(`at “${checkpoint.label}”`, () => {
          expect(checkpoint.actual).toStrictEqual(checkpoint.expected);
        });
      }
      it('never asked to open again or lost an event', () => {
        expect(parity.actions.filter((action) => action.kind === 'reopen')).toEqual([]);
        expect(parity.viewer.skipped).toBe(0);
      });
    });
  }
});

describe('the known differences', () => {
  const checkpoints: Checkpoint[] = runs.flatMap(({ parity }) => parity.checkpoints);

  it('are each needed where they are named: without one, its checkpoint differs', () => {
    for (const checkpoint of checkpoints) {
      for (const id of checkpoint.known) {
        const others = checkpoint.known.filter((known) => known !== id);
        const without = applyKnown(checkpoint.old, others, { captures: checkpoint.captures });
        const difference = KNOWN_DIFFERENCES[id];
        if (difference.kind !== 'changed') continue;
        // Applied alone to what the others leave, it must change something, or it is not needed.
        expect.soft(without, `${checkpoint.label}: ${id}`).not.toStrictEqual(checkpoint.expected);
      }
    }
  });

  it('are all met somewhere, and each says why', () => {
    const named = new Set(checkpoints.flatMap((checkpoint) => checkpoint.known));
    for (const [id, difference] of Object.entries(KNOWN_DIFFERENCES)) {
      expect(difference.reason.length, id).toBeGreaterThan(40);
      expect(difference.fields.length, id).toBeGreaterThan(0);
      if (difference.kind === 'changed') expect(named.has(id as KnownId), id).toBe(true);
    }
  });
});

describe('a permission card made again from the contract', () => {
  const cases: { input: Record<string, unknown>; title: string }[] = [
    { input: { command: 'npm test', description: 'Run the tests' }, title: 'npm test' },
    { input: { command: 'make\nall', timeout: 5000 }, title: 'make' },
    { input: { file_path: '/work/src/a.ts', old_string: 'x', new_string: 'y' }, title: 'a.ts' },
    { input: { url: 'https://example.com/x', prompt: 'Summarize' }, title: 'example.com' },
    { input: { path: '/work/docs' }, title: 'docs' },
    // Without a command or a path field, the detail's first line is the title.
    { input: { pattern: 'TODO', glob: '*.ts' }, title: 'pattern: TODO' },
    { input: { truncated: '{"command":"a very long command' }, title: '' },
    // A plugin that marks what it cut says how large the whole was.
    { input: { truncated: '{"command":"cat <<EOF', totalBytes: 90_000 }, title: '' },
  ];

  it('reads as the bridge’s did: its title, its description and all that is approved', () => {
    for (const { input, title } of cases) {
      const ask = { ...cardOfInput(input), tool: 'Bash' };
      const made = permissionInput(ask) as Record<string, unknown>;
      const what = JSON.stringify(input);
      expect(toolTarget(made).short, what).toBe(title);
      expect(made.description, what).toBe(input.description);
      if ('truncated' in input) expect(made, what).toEqual({ truncated: input.truncated });
      else expect(fullInput(made), what).toBe(fullInput(input));
    }
  });

  it('marks what the plugin cut as cut, from a plugin before the mark only at its bound', () => {
    const marked = cardOfInput({ truncated: '{"command":"cat <<EOF', totalBytes: 90_000 });
    expect(marked.detailTotal).toBe(90_000);
    const atBound = cardOfInput({ truncated: 'x'.repeat(32 * 1024) });
    expect(atBound.detailTotal).toBe(32 * 1024 + 1);
    expect(cardOfInput({ truncated: 'short' }).detailTotal).toBeUndefined();
  });

  it('has the detail the engine makes as the card shows the input', () => {
    for (const { input } of cases) {
      if ('truncated' in input) continue;
      expect(cardOfInput(input).detail).toBe(fullInput(input));
    }
  });
});
