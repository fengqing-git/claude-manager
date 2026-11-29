import { describe, expect, it } from 'vitest';
import { isGroupStep, isPlainStep, joinSteps, prepareStep, stepsOf } from './checkSteps';

describe('a check command as steps', () => {
  it('splits only a clean list of plain steps joined by 「 && 」', () => {
    expect(stepsOf('pnpm test && pnpm build')).toEqual(['pnpm test', 'pnpm build']);
    expect(stepsOf('cargo test --workspace 2>&1 && pnpm test -- --grep "a b"')).toEqual([
      'cargo test --workspace 2>&1',
      'pnpm test -- --grep "a b"',
    ]);
    expect(stepsOf('')).toEqual([]);
    // Inside quotes `&&` is only words: one step.
    expect(stepsOf('echo "a && b" && pnpm test')).toEqual(['echo "a && b"', 'pnpm test']);
    expect(joinSteps(['pnpm test', 'pnpm build'])).toBe('pnpm test && pnpm build');
  });

  it('keeps any command with control syntax whole, so a step never changes the others', () => {
    for (const command of [
      'cargo test && pnpm lint || true',
      'cargo test; pnpm lint',
      'cargo test && pnpm lint # later steps',
      'cargo test & pnpm lint',
      'cargo test | tee out.log',
      'cargo test && {\n pnpm lint; }',
      'pnpm test\npnpm build',
      'echo `date` && pnpm test',
      'pnpm test $(cat args)',
      'a &&  b',
      ' pnpm test',
      '(cd web && pnpm test',
    ]) {
      expect(stepsOf(command), command).toBeNull();
    }
  });

  it('treats one whole group as one step, never splitting inside it', () => {
    expect(stepsOf('(cd web && pnpm test) && cargo test')).toEqual([
      '(cd web && pnpm test)',
      'cargo test',
    ]);
    // Taking either out leaves a command that means what the rest said.
    expect(joinSteps(['cargo test'])).toBe('cargo test');
    expect(stepsOf('(a) || (b)')).toBeNull();
    expect(stepsOf('(a)(b) && c')).toBeNull();
    expect(isGroupStep('( pnpm lint || true )')).toBe(true);
    expect(isGroupStep('( pnpm lint & )')).toBe(false);
    expect(isGroupStep('( pnpm lint # x )')).toBe(false);
    expect(isPlainStep('pnpm test > out.log')).toBe(true);
    expect(isPlainStep("echo 'a;b'")).toBe(true);
    expect(isPlainStep('echo "$(x)"')).toBe(false);
  });
});

describe('a new step', () => {
  it('stays as typed when plain, or one whole group', () => {
    expect(prepareStep('  pnpm test ')).toEqual({ kind: 'ok', step: 'pnpm test' });
    expect(prepareStep('(cd web && pnpm test)')).toEqual({
      kind: 'ok',
      step: '(cd web && pnpm test)',
    });
  });

  it('is wrapped when it uses shell control, so its result stays its own', () => {
    expect(prepareStep('pnpm lint || true')).toEqual({ kind: 'ok', step: '( pnpm lint || true )' });
    expect(prepareStep('cd web; pnpm test')).toEqual({ kind: 'ok', step: '( cd web; pnpm test )' });
    expect(prepareStep('cd web && pnpm test')).toEqual({
      kind: 'ok',
      step: '( cd web && pnpm test )',
    });
    // Wrapped, the whole command is still a clean list: `cargo test` fails the check.
    expect(stepsOf(joinSteps(['cargo test', '( pnpm lint || true )']))).toEqual([
      'cargo test',
      '( pnpm lint || true )',
    ]);
  });

  it('is refused when wrapping cannot keep it whole, with the reason', () => {
    expect(prepareStep('pnpm lint # quick')).toEqual({ kind: 'refused', reason: 'comment' });
    expect(prepareStep('pnpm a\npnpm b')).toEqual({ kind: 'refused', reason: 'newline' });
    expect(prepareStep('pnpm test $(cat args)')).toEqual({ kind: 'refused', reason: 'complex' });
    expect(prepareStep('echo "unclosed')).toEqual({ kind: 'refused', reason: 'complex' });
    expect(prepareStep('  ')).toEqual({ kind: 'refused', reason: 'empty' });
  });
});
