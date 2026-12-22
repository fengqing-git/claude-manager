import { renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import type { Language } from '@/ipc/types';
import { useProxyDetail } from './useProxyDetail';

const CHAINED: Record<Language, string> = {
  'zh-TW': '經前置節點',
  'zh-CN': '经前置节点',
  ja: '前段ノード経由',
  en: 'through a front node',
};

const shown = (detail: string | null | undefined) =>
  renderHook(() => useProxyDetail(detail)).result.current;

describe('useProxyDetail', () => {
  it.each(LANGUAGES)('translates “chained” and leaves the names alone (%s)', async (language) => {
    await i18n.changeLanguage(language);
    expect(shown('chained')).toBe(CHAINED[language]);
    expect(shown('TLS · chained')).toBe(`TLS · ${CHAINED[language]}`);
    expect(shown('REALITY · Vision')).toBe('REALITY · Vision');
    expect(shown(null)).toBeNull();
    expect(shown(undefined)).toBeNull();
  });
});
