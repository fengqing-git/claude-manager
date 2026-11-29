import { fireEvent, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import chat from '@/features/claudeChat/Composer.module.css';
import { useDraftStore } from '@/features/claudeChat/draft/draftStore';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { sampleJobs } from '@/ipc/mock/teamSamples';
import type { TeamInput, TeamJob } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TaskComposer } from './TaskComposer';

const LIVE: TeamInput = { isLive: true, canContinue: true };
const QUEUED: TeamInput = { isLive: false, canContinue: true };
// Enough of a PNG for the mock daemon to know it as one.
const PNG_BYTES = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13]);

function sample(id: string, patch: Partial<TeamJob> = {}): TeamJob {
  const job = sampleJobs(Date.now()).find((candidate) => candidate.id === id);
  if (!job) throw new Error(`no sample task ${id}`);
  return { ...job, ...patch };
}

const photo = (type = 'image/png', size?: number) => {
  const file = new File([PNG_BYTES], 'shot.png', { type });
  if (size !== undefined) Object.defineProperty(file, 'size', { value: size });
  return file;
};

let connection: MockConnection;

async function renderComposer(ui: React.ReactNode) {
  connection = createMockConnection({ live: false, latency: 0 });
  const real = connection.client.call.bind(connection.client);
  const call = vi.spyOn(connection.client, 'call');
  const rendered = renderWithProviders(ui, { connection });
  await screen.findByRole('textbox', { name: /的訊息$/ });
  return { ...rendered, call, real };
}

const field = () => screen.getByRole('textbox', { name: /的訊息$/ });
const previews = () => screen.queryAllByRole('img', { name: '相片預覽' });
const steers = (call: ReturnType<typeof vi.fn>) =>
  call.mock.calls.filter(([method]) => method === 'team.steer').map(([, params]) => params);

beforeEach(() => {
  useDraftStore.setState({ drafts: {} });
  URL.createObjectURL = vi.fn(() => 'blob:preview');
  URL.revokeObjectURL = vi.fn();
});

afterEach(() => {
  connection.dispose();
});

describe('the message box under a task', () => {
  it('sends to a helper that reads as it works, at its next step', async () => {
    const { user, call } = await renderComposer(
      <TaskComposer job={sample('t7k2a')} input={LIVE} />,
    );
    expect(field()).toHaveAttribute('placeholder', '想做什麼都可以');
    expect(screen.getByText('Personal 正在工作，會在下一步讀到你的訊息')).toBeVisible();
    await user.type(field(), '密碼欄也要能按 Enter 送出');
    expect(screen.getByRole('button', { name: '傳送' })).toBeEnabled();
    expect(screen.queryByRole('button', { name: '暫停任務' })).toBeNull();
    await user.keyboard('{Enter}');
    await waitFor(() =>
      expect(call).toHaveBeenCalledWith('team.steer', {
        job: 't7k2a',
        message: '密碼欄也要能按 Enter 送出',
        images: [],
        when: 'now',
      }),
    );
    await waitFor(() => expect(field()).toHaveValue(''));
    // Right after sending, the one button rests as Send before it turns back into Pause.
    expect(screen.getByRole('button', { name: '傳送' })).toBeDisabled();
    expect(await screen.findByRole('button', { name: '暫停任務' })).toBeEnabled();
  });

  it('is built as the chat box is: ＋, the field in its cell, then Send, on one row', async () => {
    await renderComposer(<TaskComposer job={sample('t9m4c')} input={LIVE} />);
    const cell = field().parentElement as HTMLElement;
    const row = field().closest('[data-field-row]') as HTMLElement;
    // The chat's row, measured by useFieldLayout: the field sits in a cell, never on its own.
    expect(chat.slot).toBeTruthy();
    expect(cell).toHaveClass(chat.slot as string);
    expect(row).toHaveClass(chat.input as string);
    expect(cell.parentElement).toBe(row);
    const order = [
      screen.getByRole('button', { name: '新增相片' }),
      cell,
      screen.getByRole('button', { name: '傳送' }),
    ];
    expect(order.every((element) => row.contains(element))).toBe(true);
    for (const [before, after] of [
      [order[0], order[1]],
      [order[1], order[2]],
    ] as const) {
      expect(before?.compareDocumentPosition(after as Node)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    }
  });

  it('leaves Enter to an input method that is still composing', async () => {
    const { call } = await renderComposer(<TaskComposer job={sample('t9m4c')} input={LIVE} />);
    fireEvent.change(field(), { target: { value: '先升級' } });
    fireEvent.keyDown(field(), { key: 'Enter', isComposing: true });
    fireEvent.keyDown(field(), { key: 'Enter', keyCode: 229 });
    // Time for a mistaken send to reach the daemon and empty the box.
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(steers(call)).toEqual([]);
    expect(field()).toHaveValue('先升級');
    fireEvent.keyDown(field(), { key: 'Enter' });
    await waitFor(() =>
      expect(steers(call)).toEqual([{ job: 't9m4c', message: '先升級', images: [], when: 'now' }]),
    );
  });

  it('keeps Esc to itself, so a conversation around its card goes on', async () => {
    await renderComposer(<TaskComposer job={sample('t7k2a')} input={LIVE} />);
    fireEvent.change(field(), { target: { value: '等一下' } });
    const esc = new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true });
    field().dispatchEvent(esc);
    expect(esc.defaultPrevented).toBe(true);
    // What is written stays.
    expect(field()).toHaveValue('等一下');
  });

  it('pauses a running task from an empty box, at the end of its step', async () => {
    const { user, call } = await renderComposer(
      <TaskComposer job={sample('t7k2a')} input={LIVE} />,
    );
    expect(screen.queryByRole('button', { name: '傳送' })).toBeNull();
    await user.click(screen.getByRole('button', { name: '暫停任務' }));
    await waitFor(() => expect(call).toHaveBeenCalledWith('team.pause', { job: 't7k2a' }));
    expect(steers(call)).toEqual([]);
  });

  it('shows a pausing task’s button as on its way', async () => {
    await renderComposer(<TaskComposer job={sample('t7k2a', { state: 'pausing' })} input={LIVE} />);
    expect(screen.getByRole('button', { name: '正在暫停' })).toBeDisabled();
  });

  it('lets a helper that can’t read while it works get it after the step, or be interrupted', async () => {
    const { user, call } = await renderComposer(
      <TaskComposer job={sample('ta1x7')} input={QUEUED} />,
    );
    // It says what happens when Codex finishes before the step ends: the message waits.
    expect(
      screen.getByText(
        'Codex 工作時讀不到新訊息，會等這一步結束後送出；如果它先完成任務，會等你下次回覆時一起送出',
      ),
    ).toBeVisible();
    expect(screen.getByRole('button', { name: '暫停任務' })).toBeEnabled();
    expect(screen.queryByRole('button', { name: '其他送出方式' })).toBeNull();
    await user.type(field(), 'POST 先不要重試{Enter}');
    await waitFor(() => expect(field()).toHaveValue(''));
    await user.type(field(), '重試改成 5 次');
    await user.click(screen.getByRole('button', { name: '其他送出方式' }));
    await user.click(await screen.findByRole('menuitem', { name: /中斷並送出/ }));
    await waitFor(() => expect(field()).toHaveValue(''));
    await user.type(field(), '還有 PUT{Meta>}{Enter}{/Meta}');
    await waitFor(() => expect(field()).toHaveValue(''));
    await user.type(field(), '最後一件事');
    await user.click(screen.getByRole('button', { name: '這一步結束後送出' }));
    await waitFor(() => expect(steers(call)).toHaveLength(4));
    expect(steers(call).map((params) => [params.message, params.when])).toEqual([
      ['POST 先不要重試', 'after_run'],
      ['重試改成 5 次', 'interrupt'],
      ['還有 PUT', 'interrupt'],
      ['最後一件事', 'after_run'],
    ]);
  });

  it('starts another run of a paused or finished task', async () => {
    const paused = await renderComposer(<TaskComposer job={sample('t9m4c')} input={LIVE} />);
    expect(screen.getByText('Personal 已暫停，送出後會帶著你的訊息繼續')).toBeVisible();
    expect(screen.getByRole('button', { name: '傳送' })).toBeDisabled();
    expect(screen.queryByRole('button', { name: '其他送出方式' })).toBeNull();
    await paused.user.type(field(), '先升級到 5.2 就好');
    await paused.user.click(screen.getByRole('button', { name: '傳送' }));
    await waitFor(() =>
      expect(steers(paused.call)).toEqual([
        { job: 't9m4c', message: '先升級到 5.2 就好', images: [], when: 'now' },
      ]),
    );
    paused.unmount();
    connection.dispose();

    const done = await renderComposer(<TaskComposer job={sample('t3q9b')} input={LIVE} />);
    expect(screen.getByText('送出後，Research 會接著這個任務做')).toBeVisible();
    await done.user.type(field(), '錯誤碼再加上 HTTP 狀態{Enter}');
    await waitFor(() =>
      expect(steers(done.call)).toEqual([
        { job: 't3q9b', message: '錯誤碼再加上 HTTP 狀態', images: [], when: 'now' },
      ]),
    );
  });

  it.each([
    [
      'a cancelled task',
      sample('tc8x2'),
      { isLive: true, canContinue: false },
      '任務已取消，不能再傳訊息給 Research',
    ],
    [
      'a cleaned-up task',
      sample('t3q9b', { cleaned: true }),
      LIVE,
      'worktree 已清理，不能再傳訊息給 Research',
    ],
    [
      'a task that can’t go on',
      sample('t3q9b'),
      { isLive: true, canContinue: false },
      'Research 沒辦法接著做這個任務，不能再傳訊息',
    ],
  ])('says plainly why %s takes no message', async (_name, job, input, reason) => {
    await renderComposer(<TaskComposer job={job} input={input} />);
    expect(field()).toBeDisabled();
    expect(field()).toHaveAttribute('placeholder', reason);
    expect(screen.getByRole('button', { name: '傳送' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '新增相片' })).toBeDisabled();
  });

  it('waits for the transcript before taking anything', async () => {
    await renderComposer(<TaskComposer job={sample('t7k2a')} input={null} />);
    expect(field()).toBeDisabled();
    expect(screen.getByRole('button', { name: '新增相片' })).toBeDisabled();
    // Pausing needs no transcript.
    expect(screen.getByRole('button', { name: '暫停任務' })).toBeEnabled();
  });

  it('takes up to five PNG, JPEG, GIF or WebP photos of 8 MB or less', async () => {
    await renderComposer(<TaskComposer job={sample('t7k2a')} input={LIVE} />);
    fireEvent.paste(field(), { clipboardData: { files: [photo(), photo('image/jpeg'), photo()] } });
    await waitFor(() => expect(previews()).toHaveLength(3));
    fireEvent.paste(field(), { clipboardData: { files: [photo('image/webp'), photo(), photo()] } });
    await waitFor(() => expect(previews()).toHaveLength(5));
    expect(await screen.findByText('一則訊息最多 5 張相片')).toBeVisible();
    fireEvent.click(screen.getAllByRole('button', { name: '移除相片' })[0] as HTMLElement);
    fireEvent.paste(field(), {
      clipboardData: { files: [photo('image/png', 8 * 1024 * 1024 + 1)] },
    });
    expect(await screen.findByText('相片超過 8 MB')).toBeVisible();
    fireEvent.paste(field(), { clipboardData: { files: [photo('image/bmp')] } });
    expect(await screen.findByText('只能加入 PNG、JPEG、GIF 或 WebP 相片')).toBeVisible();
    expect(previews()).toHaveLength(4);
  });

  it('uploads each photo first, then sends the message naming them', async () => {
    const { user, call } = await renderComposer(
      <TaskComposer job={sample('t7k2a')} input={LIVE} />,
    );
    fireEvent.paste(field(), { clipboardData: { files: [photo(), photo()] } });
    await waitFor(() => expect(previews()).toHaveLength(2));
    await user.type(field(), '照這兩張改{Enter}');
    await waitFor(() => expect(steers(call)).toHaveLength(1));
    const order = call.mock.calls
      .map(([method]) => method)
      .filter((method) => method === 'team.addImage' || method === 'team.steer');
    expect(order).toEqual(['team.addImage', 'team.addImage', 'team.steer']);
    const uploads = call.mock.calls.flatMap(([method, params], index) =>
      method === 'team.addImage' ? [{ params, result: call.mock.results[index]?.value }] : [],
    );
    expect(uploads[0]?.params).toEqual({
      job: 't7k2a',
      data: btoa(String.fromCharCode(...PNG_BYTES)),
    });
    const ids = await Promise.all(uploads.map(async (upload) => (await upload.result).id));
    expect(steers(call)).toEqual([
      { job: 't7k2a', message: '照這兩張改', images: ids, when: 'now' },
    ]);
    await waitFor(() => expect(previews()).toHaveLength(0));
  });

  it('keeps the draft when the message is refused', async () => {
    const { user, call, real } = await renderComposer(
      <TaskComposer job={sample('t7k2a')} input={LIVE} />,
    );
    call.mockImplementation(((method: string, params: unknown) =>
      method === 'team.steer'
        ? Promise.reject(new DaemonError(apiError('invalid_request', 'cannot send')))
        : real(method as never, params as never)) as never);
    fireEvent.paste(field(), { clipboardData: { files: [photo()] } });
    await waitFor(() => expect(previews()).toHaveLength(1));
    await user.type(field(), '這段不要丟{Enter}');
    await waitFor(() => expect(steers(call)).toHaveLength(1));
    await waitFor(() => expect(field()).not.toHaveAttribute('readonly'));
    expect(field()).toHaveValue('這段不要丟');
    expect(previews()).toHaveLength(1);
    await waitFor(() =>
      expect(document.querySelector('[data-toast-region] [data-tone="error"]')).not.toBeNull(),
    );
  });

  it('keeps a draft for each task while switching between them', async () => {
    function Switcher() {
      const [id, setId] = useState('t7k2a');
      return (
        <>
          <button type="button" onClick={() => setId(id === 't7k2a' ? 't9m4c' : 't7k2a')}>
            switch
          </button>
          <TaskComposer job={sample(id)} input={LIVE} />
        </>
      );
    }
    const { user } = await renderComposer(<Switcher />);
    await user.type(field(), '給登入頁的');
    await user.click(screen.getByRole('button', { name: 'switch' }));
    expect(field()).toHaveValue('');
    await user.type(field(), '給圖表的');
    await user.click(screen.getByRole('button', { name: 'switch' }));
    expect(field()).toHaveValue('給登入頁的');
  });

  it('holds a message past 32 KB back and says so', async () => {
    await renderComposer(<TaskComposer job={sample('t7k2a')} input={LIVE} />);
    fireEvent.change(field(), { target: { value: '字'.repeat(11_000) } });
    expect(screen.getByText('訊息太長：32.2 KB，最多 32 KB')).toBeVisible();
    expect(screen.getByRole('button', { name: '傳送' })).toBeDisabled();
    expect(field()).toHaveAttribute('aria-invalid', 'true');
  });
});
