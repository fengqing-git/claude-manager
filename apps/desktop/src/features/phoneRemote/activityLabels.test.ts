import { describe, expect, it } from 'vitest';
import { i18n, LANGUAGES } from '@/i18n';
import { REMOTE_ACTIONS, type RemoteAction } from '@/ipc/types';

const label = (action: RemoteAction) => `settings.phone.activity.actions.${action}` as const;

describe('「最近的操作」', () => {
  it('names every action a phone can take here, in every language', () => {
    for (const language of LANGUAGES) {
      const t = i18n.getFixedT(language);
      for (const action of REMOTE_ACTIONS) {
        expect(i18n.exists(label(action), { lng: language }), `${language} ${action}`).toBe(true);
        expect(t(label(action)), `${language} ${action}`).not.toBe(label(action));
      }
    }
  });

  it('names the terminal’s actions as the person would', () => {
    const t = i18n.getFixedT('zh-TW');
    const actions: RemoteAction[] = [
      'terminalOpen',
      'terminalClose',
      'terminalKeys',
      'terminalSend',
    ];
    expect(actions.map((action) => t(label(action)))).toEqual([
      '打開終端機',
      '關閉終端機',
      '在終端機按鍵',
      '送出文字到終端機',
    ]);
  });
});
