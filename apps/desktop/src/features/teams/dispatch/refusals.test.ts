import { describe, expect, it } from 'vitest';
import { describeError } from '@/i18n/errorText';
import type { ApiError } from '@/ipc/types';

const LANGUAGES = ['zh-TW', 'zh-CN', 'en', 'ja'] as const;

describe('dispatch’s refusals', () => {
  it('say a member uses another AI than the task asks for', () => {
    const error: ApiError = {
      code: 'invalid_request',
      message: 'the task asks for codex',
      params: { reason: 'engine_mismatch' },
    };
    expect(describeError(error, 'zh-TW').title).toBe('這位成員用的 AI 和任務指定的不同');
    for (const language of LANGUAGES) {
      expect(describeError(error, language).title).not.toMatch(/codex|engine_mismatch/);
    }
  });

  it('say a card was handled already, without a raw code', () => {
    const error: ApiError = {
      code: 'conflict',
      message: 'the suggestion was already decided',
      params: { reason: 'decided', suggestion: 's1abcd' },
    };
    expect(describeError(error, 'zh-TW')).toEqual({
      title: '這張建議已經處理過了',
      hint: '畫面會更新成目前的狀態，不需要再處理。',
    });
  });

  it('say the member a card would add is gone, by name when the card had one', () => {
    const gone = (reference?: string): ApiError => ({
      code: 'not_found',
      message: 'member was not found',
      params: { what: 'member', reason: 'member_gone', ...(reference ? { reference } : {}) },
    });
    expect(describeError(gone('Gemini CLI'), 'zh-TW').title).toBe('Gemini CLI 已經不在這台電腦上');
    expect(describeError(gone(), 'zh-TW').title).toBe('這位成員已經不在這台電腦上');
    expect(describeError(gone('Gemini CLI'), 'en').title).toBe(
      'Gemini CLI is no longer on this computer',
    );
  });
});
