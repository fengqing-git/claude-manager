import { afterEach, describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { joinNames } from './useNames';

afterEach(() => i18n.changeLanguage('zh-TW'));

describe('joinNames', () => {
  it.each([
    ['zh-CN', 'Claude 和 Codex', 'Claude、Codex 和 Antigravity'],
    ['zh-TW', 'Claude 和 Codex', 'Claude、Codex 和 Antigravity'],
    ['en', 'Claude and Codex', 'Claude, Codex and Antigravity'],
    ['ja', 'Claude と Codex', 'Claude、Codex と Antigravity'],
  ])('has two and three of them as %s does', async (language, two, three) => {
    await i18n.changeLanguage(language);
    expect(joinNames(i18n.t, ['Claude'])).toBe('Claude');
    expect(joinNames(i18n.t, ['Claude', 'Codex'])).toBe(two);
    expect(joinNames(i18n.t, ['Claude', 'Codex', 'Antigravity'])).toBe(three);
  });
});
