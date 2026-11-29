import { describe, expect, it } from 'vitest';
import { plainSummary } from './plainSummary';

describe('a report’s first words, plain', () => {
  it('drops headings, list numbers, emphasis, code and link marks', () => {
    expect(
      plainSummary(
        '## 做了什麼\n1. **sleep on the Mac:** 把 `sleep 45` 換成 [短一點](https://x.y) 的等待。之後再說。',
      ),
    ).toBe('sleep on the Mac: 把 sleep 45 換成 短一點 的等待。');
    expect(plainSummary('- Fixed *the* parser. Then more.')).toBe('Fixed the parser.');
    expect(plainSummary('Kept snake_case_names and v1.2 intact')).toBe(
      'Kept snake_case_names and v1.2 intact',
    );
    expect(plainSummary('```\ncode\n```')).toBe('code');
    expect(plainSummary(undefined)).toBe('');
  });
});
