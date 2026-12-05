import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatItem } from '../chatModel';
import { NoticeRow } from './SystemRows';

type Notice = Extract<ChatItem, { kind: 'notice' }>;

const notice = (code: Notice['code'], detail: string): Notice => ({
  kind: 'notice',
  id: 'n1',
  code,
  detail,
});

describe('a message the terminal did not take', () => {
  it.each([
    ['draft', '終端機的輸入框裡還有沒送出的文字'],
    ['dialog', '終端機正在等你回答'],
  ])('says why when the box answered %s, and opens the terminal', async (reason, words) => {
    const onShowTerminal = vi.fn();
    renderWithProviders(
      <NoticeRow item={notice('submit_blocked', reason)} onShowTerminal={onShowTerminal} />,
    );
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(words);
    expect(alert).toHaveTextContent('訊息沒有送出');
    await userEvent.click(screen.getByRole('button', { name: '到終端機看' }));
    expect(onShowTerminal).toHaveBeenCalledTimes(1);
  });

  it('says an answer to a card that moved to the terminal was not sent, and opens it', async () => {
    const onShowTerminal = vi.fn();
    renderWithProviders(
      <NoticeRow item={notice('answer_expired', '')} onShowTerminal={onShowTerminal} />,
    );
    expect(await screen.findByRole('alert')).toHaveTextContent(
      '這個問題已轉到電腦的終端機，你的回答沒有送出。請在這段對話的終端機回答。',
    );
    await userEvent.click(screen.getByRole('button', { name: '到終端機看' }));
    expect(onShowTerminal).toHaveBeenCalledTimes(1);
  });

  it.each([
    ['file_failed', '檔案沒有送出，請再試一次。'],
    ['disk_full', '沙箱的磁碟空間不足，附件沒有送出。'],
    ['message_too_long', '加上檔案路徑後訊息太長了。請縮短文字，或移除一個檔案。'],
  ] as const)('says why a message with files was not sent: %s', async (code, words) => {
    renderWithProviders(<NoticeRow item={notice(code, '')} onShowTerminal={() => {}} />);
    expect(await screen.findByRole('alert')).toHaveTextContent(words);
  });

  it('still shows the engine’s own reason for other refusals', async () => {
    renderWithProviders(
      <NoticeRow item={notice('submit_failed', 'held by a hook')} onShowTerminal={() => {}} />,
    );
    expect(await screen.findByRole('alert')).toHaveTextContent('held by a hook');
  });
});

it('says quietly that a turn was cut short only to answer the person', async () => {
  renderWithProviders(
    <NoticeRow item={notice('turn_stopped_for_person', '')} onShowTerminal={() => {}} />,
  );
  expect(await screen.findByText('先回你，再接著做')).toBeInTheDocument();
  expect(screen.queryByRole('alert')).toBeNull();
});

describe('a switch that lets the prompt cache go', () => {
  it.each([
    [
      'model_reread',
      'Sonnet 5.5',
      '已切換到 Sonnet 5.5；下一則回覆會重新讀取整段對話，會慢一點、多用一些 token',
    ],
    [
      'effort_reread',
      'Low',
      '思考強度已改為 Low；下一則回覆會重新讀取整段對話，會慢一點、多用一些 token',
    ],
  ] as const)('says what %s costs, quietly', async (code, name, words) => {
    renderWithProviders(<NoticeRow item={notice(code, name)} onShowTerminal={() => {}} />);
    expect(await screen.findByText(words)).toBeInTheDocument();
    expect(screen.queryByRole('alert')).toBeNull();
  });
});
