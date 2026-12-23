import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import type { ChatItem } from '../chatModel';
import { useTasksPanelStore } from '../tasks/tasksPanelStore';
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

  it('says that the box’s attachments were not kept, with nothing to look at in the terminal', async () => {
    renderWithProviders(
      <NoticeRow item={notice('file_failed', 'notKept')} onShowTerminal={() => {}} />,
    );
    expect(await screen.findByText('輸入框裡的附件沒有保留，請重新加入。')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '到終端機看' })).toBeNull();
  });

  it.each([
    ['answer', '你的回答沒有送出，請再按一次。'],
    ['stop', '沒有停下，請再按一次。'],
    ['disconnected', '和背景服務的連線中斷了'],
    ['accountStopped', '請先啟動帳號'],
  ])('says what did not go, or why: %s', async (detail, words) => {
    renderWithProviders(
      <NoticeRow item={notice('submit_failed', detail)} onShowTerminal={() => {}} />,
    );
    expect(await screen.findByRole('alert')).toHaveTextContent(words);
  });

  it.each([
    ['zh-TW', '訊息沒有送出：held by a hook'],
    ['zh-CN', '消息未发送：held by a hook'],
    ['ja', 'メッセージを送信できませんでした：held by a hook'],
    ['en', 'The message was not sent: held by a hook'],
  ] as const)(
    'still shows the engine’s own reason for other refusals, in %s',
    async (language, words) => {
      renderWithProviders(
        <NoticeRow item={notice('submit_failed', 'held by a hook')} onShowTerminal={() => {}} />,
        { language },
      );
      expect(await screen.findByText(words)).toBeInTheDocument();
    },
  );
});

it('says which message started no turn, all of it there to copy, and opens the terminal', async () => {
  const onShowTerminal = vi.fn();
  renderWithProviders(
    <NoticeRow
      item={notice('turn_not_started', 'fix the login')}
      onShowTerminal={onShowTerminal}
    />,
  );
  const alert = await screen.findByRole('alert');
  expect(alert).toHaveTextContent('Claude 沒有及時開始回答');
  expect(screen.getByText('fix the login')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: '到終端機看' }));
  expect(onShowTerminal).toHaveBeenCalledTimes(1);
});

it('says that a turn was cut off, with nothing to look at in the terminal', async () => {
  renderWithProviders(
    <NoticeRow item={notice('turn_interrupted', '')} onShowTerminal={() => {}} />,
  );
  expect(await screen.findByText(/^上一輪意外中斷，沒有做完。/)).toBeInTheDocument();
  expect(screen.queryByRole('button')).toBeNull();
});

describe('a turn the person stopped', () => {
  it('leaves it at that when nothing goes on', async () => {
    renderWithProviders(
      <NoticeRow tabId="t1" item={notice('turn_stopped', '')} onShowTerminal={() => {}} />,
    );
    expect(await screen.findByText('已停止這一輪。')).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('says how many tasks go on in the background, and opens their panel', async () => {
    renderWithProviders(
      <NoticeRow tabId="t1" item={notice('turn_stopped', '2')} onShowTerminal={() => {}} />,
    );
    expect(await screen.findByText(/還有 2 個背景任務在執行/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: '在背景任務面板中查看' }));
    expect(useTasksPanelStore.getState().tabs.t1?.isOpen).toBe(true);
  });
});

it('says quietly that a turn was cut short only to answer the person', async () => {
  renderWithProviders(
    <NoticeRow item={notice('turn_stopped_for_person', '')} onShowTerminal={() => {}} />,
  );
  expect(await screen.findByText('先回你，再接著做')).toBeInTheDocument();
  expect(screen.queryByRole('alert')).toBeNull();
});

it('says quietly which mode a conversation without its full access went on in', async () => {
  renderWithProviders(
    <NoticeRow item={notice('full_access_ended', 'default')} onShowTerminal={() => {}} />,
  );
  expect(
    await screen.findByText(
      '權限模式已變回「手動核准」：Claude Code 意外重新啟動後，完整訪問權限需要重新開啟。',
    ),
  ).toBeInTheDocument();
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
