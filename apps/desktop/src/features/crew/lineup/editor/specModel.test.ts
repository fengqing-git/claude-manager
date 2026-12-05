import { describe, expect, it } from 'vitest';
import { headingsOf, partProblem, sectionChoices } from './specModel';

describe('handbook sections', () => {
  it('takes level-2 headings once, not those inside code', () => {
    const handbook = [
      '# 手冊',
      '## 建置',
      '```sh',
      '## not a heading',
      '```',
      '### 子節',
      '## 測試 ##',
      '~~~',
      '## nor this',
      '~~~',
      '## 建置',
      '  ## indented lines are no headings to the daemon',
    ].join('\n');
    expect(headingsOf(handbook)).toEqual(['建置', '測試']);
  });

  it('takes a chosen name for the heading it matches, whatever its case', () => {
    expect(sectionChoices(['Testing'], ['## testing'])).toEqual([
      { name: 'Testing', isChosen: true, isGone: false },
    ]);
  });

  it('keeps a chosen section the handbook no longer has, marked', () => {
    expect(sectionChoices(['建置'], ['建置', '部署'])).toEqual([
      { name: '建置', isChosen: true, isGone: false },
      { name: '部署', isChosen: true, isGone: true },
    ]);
  });

  it('says why a part cannot be added', () => {
    expect(partProblem('  ', [])).toBeNull();
    expect(partProblem(' 背景 ', ['背景'])).toBe('taken');
    expect(partProblem('字'.repeat(41), [])).toBe('tooLong');
    const full = Array.from({ length: 12 }, (_, index) => `${index}`);
    expect(partProblem('多一段', full)).toBe('full');
  });
});
