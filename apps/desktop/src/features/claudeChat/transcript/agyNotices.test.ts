import type { TFunction } from 'i18next';
import { describe, expect, it } from 'vitest';
import { i18n } from '@/i18n';
import { agyNoticeWords } from './agyNotices';

const t: TFunction = i18n.getFixedT('zh-TW');
const words = (code: Parameters<typeof agyNoticeWords>[0]['code']) =>
  agyNoticeWords({ kind: 'notice', id: 'n1', code, detail: '' }, 'Antigravity', t);

describe('what Antigravity’s engine tells by codes of its own', () => {
  it('is said in the person’s language', () => {
    expect(words('turn_stopped_by_denial')).toBe(
      '你拒絕了，這一輪就停在這裡。要它接著做，再說一句就行。',
    );
    expect(words('agy_question_declined')).toBe(
      'Antigravity 問了一個問題。這裡還不能回答，已經替你跳過。',
    );
    expect(words('agy_written_beside')).toBe(
      '這段對話在別處（例如終端機）接著說過，那邊說的已經讀進來了。',
    );
  });

  it('says that a message was not sent where nobody could tell whether plan mode is guarded', () => {
    expect(words('agy_plugin_unsure')).toBe(
      '電腦太忙，沒能確認「規劃模式」有沒有生效，所以這句沒有送出去。請再送一次。',
    );
  });

  it('says what is missing without the app’s plugin, and what to do for each cause', () => {
    const said = words('agy_plugin_off');
    expect(said).toMatch(/^這裡用不了 Claude Manager 的工具和「規劃模式」/);
    expect(said).toContain('agy plugin enable claude-manager');
    expect(said).toContain('.agents');
    expect(said).toContain('開回來以後再送一次，「規劃模式」會自己回來');
    expect(said).toContain('等這個帳號手上的事做完，再重新啟動它');
  });

  it('leaves every other notice to whoever words it', () => {
    expect(words('turn_stopped')).toBeNull();
    expect(words('codex_compacted')).toBeNull();
  });
});
