import { describe, expect, it } from 'vitest';
import { i18n, languageTag } from '@/i18n';
import { DaemonError } from '@/ipc/errors';
import type { ErrorCode, Language } from '@/ipc/types';
import { formatDateTime } from '@/lib/format';
import { communityErrorText } from './communityErrors';

const UNTIL = '2027-01-18T05:41:00Z';

function refused(code: ErrorCode, params?: Record<string, string>): DaemonError {
  return new DaemonError({ code, message: code, ...(params ? { params } : {}) });
}

function text(error: DaemonError, language: Language): string {
  return communityErrorText(error, i18n.getFixedT(language), language);
}

describe('communityErrorText', () => {
  it('says what a mute stops and until when, in every language', () => {
    const end = (language: Language) => formatDateTime(UNTIL, languageTag(language));
    const muted = refused('muted', { until: UNTIL });
    expect(text(muted, 'zh-TW')).toBe(`${end('zh-TW')} 以前，你不能留言、評分或檢舉插件。`);
    expect(text(muted, 'zh-CN')).toBe(`${end('zh-CN')} 之前，你不能留言、评分或举报插件。`);
    expect(text(muted, 'en')).toBe(
      `You can’t comment on, rate or report plugins until ${end('en')}.`,
    );
    expect(text(muted, 'ja')).toBe(
      `${end('ja')} まで、プラグインへのコメント・評価・報告はできません。`,
    );
  });

  it('says a suspension without an end holds for now, and one with an end until then', () => {
    const suspended = refused('store_suspended');
    expect(text(suspended, 'zh-TW')).toBe('你目前不能留言、評分、檢舉插件，也不能申請成為開發者。');
    expect(text(suspended, 'zh-CN')).toBe('你目前不能留言、评分、举报插件，也不能申请成为开发者。');
    expect(text(suspended, 'en')).toBe(
      'You can’t comment on, rate or report plugins, or apply to be a developer, for now.',
    );
    expect(text(suspended, 'ja')).toBe(
      '現在、プラグインへのコメント・評価・報告と、開発者への申請はできません。',
    );
    const ending = refused('store_suspended', { until: UNTIL });
    for (const language of ['zh-TW', 'zh-CN', 'en', 'ja'] as const) {
      const sentence = text(ending, language);
      expect(sentence).toContain(formatDateTime(UNTIL, languageTag(language)));
      expect(sentence).not.toContain('{until}');
    }
    // An end that is not a time says nothing of it.
    expect(text(refused('muted', { until: 'soon' }), 'zh-TW')).toBe(
      '你目前不能留言、評分或檢舉插件。',
    );
  });
});
