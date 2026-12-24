import { describe, expect, it } from 'vitest';
import conversation from '../crew/chat/Conversation.module.css?raw';
import taskBox from '../crew/task/TaskComposer.module.css?raw';
import task from '../crew/task/TaskView.module.css?raw';
import css from './Composer.module.css?raw';

/** The declarations of the rule in `source` written for exactly `selector`. */
function rule(source: string, selector: string): string {
  const start = source.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return source.slice(start, source.indexOf('}', start));
}

describe('a box with too little height for its text', () => {
  it('gives way down to some three lines, with the photos and the controls whole', () => {
    // A height beside `flex-basis: content` is only how far it may shrink.
    expect(rule(css, '.box')).toContain('flex: 0 1 content;');
    const least = 'height: calc(3 * var(--leading-callout) + var(--composer-line)';
    expect(rule(css, '.box:has(.input[data-tall])')).toContain(`${least} + 24px);`);
    expect(rule(css, '.box:has(.input[data-tall] > .images)')).toContain(`${least} + 92px);`);
  });

  it('takes it from the text alone, which scrolls', () => {
    for (const selector of ['.anchor', '.input[data-tall]']) {
      expect(rule(css, selector), selector).toContain('min-height: 0;');
    }
    expect(rule(css, '.input[data-tall]')).toContain('display: grid;');
    expect(rule(css, '.input[data-tall] > .slot')).toContain('min-height: var(--composer-line);');
    expect(rule(css, '.input[data-tall] > .slot')).toContain('flex-direction: column;');
    expect(rule(css, '.field')).toContain('overflow-y: auto;');
    expect(rule(taskBox, '.hint')).toContain('flex: none;');
  });

  it('is the last to give way over 駕駛員 and over a task', () => {
    const box = ':has([data-field-row])';
    expect(rule(conversation, '.composerSlot')).toContain('max-height: 100%;');
    expect(rule(conversation, `.composerSlot > ${box}`)).toContain('min-height: 0;');
    expect(rule(conversation, `.composerSlot > :not(${box})`)).toContain('flex-shrink: 1000000;');
    expect(rule(task, `.foot > ${box}`)).toContain('min-height: 0;');
    expect(rule(task, '.cards')).toContain('flex: 0 1000000 auto;');
  });
});
