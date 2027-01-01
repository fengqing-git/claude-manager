import { describe, expect, it } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import type { ClaudeEngines } from '@/ipc/types';
import { engineStateText } from './engineText';

/** What only a terminal has, in each language. */
const ONLY_THERE: Record<(typeof LANGUAGES)[number], RegExp> = {
  'zh-TW': /^只在終端機/,
  'zh-CN': /^只在终端/,
  en: /^Terminals only\b/,
  ja: /^ターミナルでのみ/,
};

describe('a sign-in that only terminals have', () => {
  // A narrow row cuts the end of it off, and what is left must not read as signed in.
  it.each(LANGUAGES)('says so before what it is, in %s', (language) => {
    const t = i18n.getFixedT(language);
    for (const terminalSignIn of ['api', 'token'] as const) {
      const engines: ClaudeEngines = {
        cli: { state: 'signed_out' },
        desktop: { state: 'signed_out' },
        terminalSignIn,
      };
      const { text, tone } = engineStateText(t, engines, 'cli');
      expect(text).toMatch(ONLY_THERE[language]);
      expect(tone).toBe('off');
    }
  });
});
