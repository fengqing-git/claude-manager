import { describe, expect, it } from 'vitest';
import {
  claudeVersionProblem,
  compareClaudeVersions,
  MINIMUM_CLAUDE_VERSION,
  newestPinnableVersion,
  parseClaudeVersion,
} from './claudeVersion';

describe('Claude Code versions mirror cm-model', () => {
  it('accept releases from the minimum on, trimmed', () => {
    for (const text of ['2.1.325', '2.1.326', '2.1.1000', '2.2.0', '3.0.0']) {
      expect(claudeVersionProblem(text), text).toBeNull();
    }
    expect(claudeVersionProblem('  2.1.330 ')).toBeNull();
    expect(claudeVersionProblem('10.20.30')).toBeNull();
    expect(MINIMUM_CLAUDE_VERSION).toBe('2.1.325');
  });

  it('refuse versions older than the minimum, numerically', () => {
    for (const text of ['2.1.324', '2.0.999', '1.9.999', '0.0.0', '2.1.99']) {
      expect(claudeVersionProblem(text), text).toEqual({
        kind: 'too_old',
        version: text,
        minimum: '2.1.325',
      });
    }
  });

  it('refuse anything but three plain numbers', () => {
    for (const text of [
      '2',
      '2.1',
      '2.1.',
      '.2.1',
      '2.1.325.1',
      'v2.1.325',
      '2.1.325-beta',
      '2.01.325',
      '02.1.325',
      '2.1.0325',
      '2.1.x',
      '2.1.3a',
      '2..325',
      '2.1.1234567',
      '２.１.３２５',
      '2.1.325;reboot',
      '2.1.$(id)',
      '2.1.+5',
      '2.1.3e2',
      'latest',
    ]) {
      expect(claudeVersionProblem(text), text).toEqual({ kind: 'format' });
    }
    expect(claudeVersionProblem('   ')).toEqual({ kind: 'empty' });
  });

  it('compare part by part', () => {
    const order = (a: string, b: string) =>
      Math.sign(
        compareClaudeVersions(
          parseClaudeVersion(a) ?? [0, 0, 0],
          parseClaudeVersion(b) ?? [0, 0, 0],
        ),
      );
    expect(order('2.1.1000', '2.1.999')).toBe(1);
    expect(order('2.2.0', '2.1.999')).toBe(1);
    expect(order('2.1.325', '2.1.325')).toBe(0);
    expect(order('2.1.9', '2.1.10')).toBe(-1);
  });

  it('pick the newest version that could be pinned', () => {
    expect(newestPinnableVersion(['2.1.331', undefined, '2.1.1000', '2.1.999'])).toBe('2.1.1000');
    expect(newestPinnableVersion(['2.1.200', 'garbage', undefined])).toBeNull();
    expect(newestPinnableVersion([])).toBeNull();
  });
});
