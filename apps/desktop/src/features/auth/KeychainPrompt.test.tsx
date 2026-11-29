import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { LANGUAGES } from '@/i18n';
import { resources } from '@/i18n/resources';
import type { Language } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { KeychainPrompt } from './KeychainPrompt';

/** The keychain prompt's button, as macOS names it in each language. */
const ALWAYS_ALLOW: Record<Language, string> = {
  'zh-TW': '「永遠允許」',
  'zh-CN': '“始终允许”',
  ja: '「常に許可」',
  en: '“Always Allow”',
};

describe('the keychain panel', () => {
  it('says what macOS asks and where to look, and that it goes on by itself', async () => {
    renderWithProviders(<KeychainPrompt />);
    expect(
      await screen.findByRole('heading', { level: 1, name: '請允許 Claude Manager 使用鑰匙圈' }),
    ).toHaveAttribute('tabindex', '-1');
    const body = screen.getByText(/^macOS 正在詢問是否允許/);
    expect(body).toHaveTextContent(
      'macOS 正在詢問是否允許 Claude Manager 讀取它存在鑰匙圈裡的資料。請在跳出的視窗輸入這台 Mac 的登入密碼，然後按「永遠允許」。',
    );
    // The button's name never breaks across lines.
    expect(within(body).getByText('「永遠允許」').tagName).toBe('SPAN');
    expect(screen.getByText(/^視窗上寫的 cm-daemon/)).toHaveTextContent(
      '視窗上寫的 cm-daemon 是 Claude Manager 的背景服務。可能會連續問好幾次，每次都按「永遠允許」。',
    );
    expect(
      screen.getByText('看不到視窗？它可能被其他視窗擋住，或在另一個桌面。'),
    ).toBeInTheDocument();

    // The status line is in place before it speaks, so its words are announced.
    const status = screen.getByRole('status');
    expect(status).toBeEmptyDOMElement();
    expect(await within(status).findByText('正在等你允許，允許後會自動繼續…')).toBeInTheDocument();
    expect(screen.queryAllByRole('button')).toEqual([]);
  });

  it('speaks the chosen language', async () => {
    renderWithProviders(<KeychainPrompt />, { language: 'en' });
    expect(
      await screen.findByRole('heading', {
        level: 1,
        name: 'Allow Claude Manager to use the keychain',
      }),
    ).toBeInTheDocument();
    expect(
      await within(screen.getByRole('status')).findByText(
        'Waiting for you to allow it. It continues on its own once you do…',
      ),
    ).toBeInTheDocument();
  });

  it('has its words in every language, naming the button as macOS does there', () => {
    for (const language of LANGUAGES) {
      const words = resources[language].translation.authGate.keychain;
      expect(Object.keys(words).sort(), language).toEqual([
        'banner',
        'body',
        'hint',
        'note',
        'progress',
        'title',
      ]);
      for (const text of Object.values(words)) expect(text.trim(), language).not.toBe('');
      expect(words.body, language).toContain(ALWAYS_ALLOW[language]);
      expect(words.note, language).toContain(ALWAYS_ALLOW[language]);
      expect(words.banner, language).toContain(ALWAYS_ALLOW[language]);
    }
  });
});
