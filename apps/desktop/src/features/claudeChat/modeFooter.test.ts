import { describe, expect, it } from 'vitest';
import { parseMode } from './modeFooter';

const RULE = '─'.repeat(40);
const screen = (footer: string, input = 'hello') => [RULE, `❯ ${input}`, RULE, footer].join('\n');

describe('parseMode', () => {
  it.each([
    ['  ⏵⏵ accept edits on (shift+tab to cycle)', 'acceptEdits'],
    ['  ⏸ plan mode on (shift+tab to cycle)', 'plan'],
    ['  ⏵⏵ auto mode on (shift+tab to cycle) · ← for agents ◐ medium · /effort', 'auto'],
    ['  ⏵⏵ bypass permissions on (shift+tab to cycle)', 'bypass'],
    ['  ⏸ manual mode on · ? for shortcuts', 'default'],
    ['  ? for shortcuts', 'default'],
  ])('reads %j under the prompt box as %s', (footer, mode) => {
    expect(parseMode(screen(footer))).toBe(mode);
  });

  it('reads only what is under the prompt box', () => {
    expect(parseMode(screen('  ⏸ manual mode on', 'turn plan mode on please'))).toBe('default');
    expect(parseMode(['plan mode on, as asked', RULE, '❯ ', RULE, ''].join('\n'))).toBeNull();
  });

  it('says nothing when no footer does', () => {
    expect(parseMode('')).toBeNull();
    expect(parseMode(screen('  /model   Choose a model'))).toBeNull();
  });

  it('still reads a footer when the box edge is out of view', () => {
    expect(parseMode('  ⏵⏵ accept edits on (shift+tab to cycle)')).toBe('acceptEdits');
  });
});
