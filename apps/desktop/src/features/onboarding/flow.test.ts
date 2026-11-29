import { describe, expect, it } from 'vitest';
import { availableStep, canGoBack, nextStep, previousStep, stepIndex } from './flow';
import { parseStep } from './stepIds';

describe('onboarding flow', () => {
  it('walks the steps in order, ends on the Linux download and stops at both ends', () => {
    expect(nextStep('welcome')).toBe('commands');
    expect(nextStep('commands')).toBe('linux');
    expect(nextStep('linux')).toBe('linux');
    expect(previousStep('linux')).toBe('commands');
    expect(previousStep('welcome')).toBe('welcome');
    expect(stepIndex('linux')).toBe(2);
  });

  it('moves past a step the flow leaves out', () => {
    const steps = ['welcome', 'linux'] as const;
    expect(nextStep('welcome', steps)).toBe('linux');
    expect(previousStep('linux', steps)).toBe('welcome');
    expect(availableStep('commands', steps)).toBe('linux');
    expect(availableStep('linux', ['welcome', 'commands'])).toBe('commands');
  });

  it('offers going back everywhere but the first page', () => {
    expect(canGoBack('welcome')).toBe(false);
    expect(canGoBack('commands')).toBe(true);
    expect(canGoBack('linux')).toBe(true);
  });

  it('falls back to the first step for anything unknown in the URL, old steps included', () => {
    expect(parseStep('commands')).toBe('commands');
    expect(parseStep('proxy')).toBe('welcome');
    expect(parseStep('done')).toBe('welcome');
    expect(parseStep(undefined)).toBe('welcome');
  });
});
