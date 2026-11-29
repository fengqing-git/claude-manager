import { fireEvent, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { apiError, DaemonError } from '@/ipc/errors';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { ids } from '@/ipc/mock/fixtures';
import type { InstanceView } from '@/ipc/types';
import { isMac } from '@/lib/platform';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useInstructionDrafts } from './instructionDrafts';
import { PersonalizationSection } from './PersonalizationSection';

const SAVE_KEY = isMac() ? '{Meta>}s{/Meta}' : '{Control>}s{/Control}';

async function fixture(id: string) {
  const connection = createMockConnection({ live: false, latency: 0 });
  const accounts = await connection.client.call('instance.list', null);
  const view = accounts.find((candidate) => candidate.instance.id === id);
  if (!view) throw new Error('missing test account');
  return { connection, view };
}

function render(connection: MockConnection, view: InstanceView) {
  let setView: (next: InstanceView) => void = () => {};
  function Harness() {
    const [current, set] = useState(view);
    setView = set;
    return <PersonalizationSection view={current} />;
  }
  const rendered = renderWithProviders(<Harness />, { connection });
  return { ...rendered, setView: (next: InstanceView) => setView(next) };
}

function withState(view: InstanceView, state: InstanceView['status']['state']): InstanceView {
  return { ...view, status: { ...view.status, state } };
}

const editor = () => screen.findByRole('textbox', { name: 'CLAUDE.md 內容' });
const value = (element: HTMLElement) => (element as HTMLTextAreaElement).value;
const saveButton = () => screen.getByRole('button', { name: /^儲存/ });

afterEach(() => useInstructionDrafts.setState({ drafts: {} }));

describe('personal instructions for Claude Code', () => {
  it('reads the file from Linux and saves edits with the shortcut', async () => {
    const { connection, view } = await fixture(ids.personal);
    const { user, unmount } = render(connection, view);

    const text = await editor();
    expect(value(text)).toContain('一律使用台灣繁體中文回覆');
    expect(screen.getByText('/home/george/.claude/CLAUDE.md')).toBeInTheDocument();
    expect(saveButton()).toBeDisabled();

    await user.click(text);
    await user.keyboard('{Control>}{End}{/Control}- 先寫測試。');
    expect(screen.getByText('尚未儲存')).toBeInTheDocument();
    expect(saveButton()).toBeEnabled();
    await user.keyboard(SAVE_KEY);

    await screen.findByText('已儲存');
    expect(saveButton()).toBeDisabled();
    const saved = await connection.client.call('instructions.get', { instance: view.instance.id });
    expect(saved.content).toMatch(/- 先寫測試。$/);
    expect(saved.content).toBe(value(text));
    unmount();
  });

  it('starts empty for a file that does not exist yet and creates it on save', async () => {
    const { connection, view } = await fixture(ids.work);
    const { user, unmount } = render(connection, view);

    const text = await editor();
    expect(text).toHaveValue('');
    expect(screen.getByText('尚未建立，儲存後會建立')).toBeInTheDocument();
    await user.type(text, '用英文回覆');
    await user.click(saveButton());

    await screen.findByText('已儲存');
    const saved = await connection.client.call('instructions.get', { instance: view.instance.id });
    expect(saved).toMatchObject({ content: '用英文回覆', revision: expect.any(String) });
    unmount();
  });

  it('offers to start a stopped Linux instead of reading the file', async () => {
    const { connection, view } = await fixture(ids.research);
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = render(connection, view);

    await screen.findByText('沙箱沒有在執行');
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
    expect(call.mock.calls.some(([method]) => method === 'instructions.get')).toBe(false);
    await user.click(screen.getByRole('button', { name: '啟動沙箱' }));
    expect(call).toHaveBeenCalledWith('instance.start', {
      instance: view.instance.id,
      wait: false,
    });
    unmount();
  });

  it('offers no start for a copy the company keeps stopped here, and says why', async () => {
    const { connection, view } = await fixture(ids.research);
    const blocked = { ...view, status: { ...view.status, copyBlocked: true } };
    const call = vi.spyOn(connection.client, 'call');
    const { unmount } = render(connection, blocked);

    await screen.findByText('沙箱沒有在執行');
    expect(screen.getByRole('button', { name: '啟動沙箱' })).toBeDisabled();
    expect(screen.getByText('公司不允許在這裡使用')).toBeVisible();
    expect(screen.queryByText('超過方案上限')).toBeNull();
    expect(call.mock.calls.some(([method]) => method === 'instance.start')).toBe(false);
    unmount();
  });

  it('says Linux is starting and loads the file once it runs', async () => {
    const { connection, view } = await fixture(ids.personal);
    const { setView, unmount } = render(
      connection,
      withState(view, { kind: 'starting', phase: 'waitingForLinux' }),
    );

    await screen.findByText('沙箱正在啟動');
    expect(screen.getByText('正在等待沙箱回應…')).toBeInTheDocument();
    setView(view);
    expect(value(await editor())).toContain('# 個人指示');
    unmount();
  });

  it('keeps a draft while Linux is stopped and saves it once Linux runs again', async () => {
    const { connection, view } = await fixture(ids.personal);
    const { user, setView, unmount } = render(connection, view);
    const text = await editor();
    await user.type(text, '草稿');

    setView(withState(view, { kind: 'stopped' }));
    await screen.findByText(/沙箱已停止。你的修改會保留在這裡/);
    expect(value(await editor())).toMatch(/草稿$/);
    expect(saveButton()).toBeDisabled();

    setView(view);
    await waitFor(() => expect(saveButton()).toBeEnabled());
    expect(screen.queryByText(/沙箱已停止/)).not.toBeInTheDocument();
    await user.click(saveButton());
    await screen.findByText('已儲存');
    unmount();
  });

  it('keeps unsaved edits when the section is left and opened again', async () => {
    const { connection, view } = await fixture(ids.personal);
    const first = render(connection, view);
    await first.user.type(await editor(), '還沒存');
    first.unmount();

    const second = render(connection, view);
    expect(value(await editor())).toMatch(/還沒存$/);
    expect(screen.getByText('尚未儲存')).toBeInTheDocument();
    await second.user.click(screen.getByRole('button', { name: '捨棄變更' }));
    expect(value(await editor())).toMatch(/驗證結果。\n$/);
    second.unmount();
  });

  it('asks what to keep when Linux changed the file meanwhile', async () => {
    const { connection, view } = await fixture(ids.personal);
    const instance = view.instance.id;
    const { user, unmount } = render(connection, view);
    const text = await editor();
    await user.type(text, '我的修改');

    const current = await connection.client.call('instructions.get', { instance });
    await connection.client.call('instructions.set', {
      instance,
      content: '# Claude Code 存的記憶\n',
      revision: current.revision,
    });
    await user.click(saveButton());

    await screen.findByText(/你編輯時，沙箱裡的 CLAUDE.md 被改過了/);
    expect(saveButton()).toBeDisabled();
    expect(value(text)).toMatch(/我的修改$/);

    await user.click(screen.getByRole('button', { name: '保留我的版本' }));
    await waitFor(() => expect(saveButton()).toBeEnabled());
    await user.click(saveButton());
    await screen.findByText('已儲存');
    const saved = await connection.client.call('instructions.get', { instance });
    expect(saved.content).toMatch(/我的修改$/);
    unmount();
  });

  it('can drop the edits for the version Linux saved', async () => {
    const { connection, view } = await fixture(ids.personal);
    const instance = view.instance.id;
    const { user, unmount } = render(connection, view);
    await user.type(await editor(), '我的修改');
    const current = await connection.client.call('instructions.get', { instance });
    await connection.client.call('instructions.set', {
      instance,
      content: '沙箱的版本\n',
      revision: current.revision,
    });
    await user.click(saveButton());

    await user.click(await screen.findByRole('button', { name: '載入新版本' }));
    await waitFor(async () => expect(await editor()).toHaveValue('沙箱的版本\n'));
    expect(screen.queryByText(/被改過了/)).not.toBeInTheDocument();
    unmount();
  });

  it('refuses to save text over the limit', async () => {
    const { connection, view } = await fixture(ids.personal);
    const { unmount } = render(connection, view);
    const text = await editor();

    fireEvent.change(text, { target: { value: 'a'.repeat(256 * 1024 + 1) } });
    expect(await screen.findByText('超過 256 KB 上限，請精簡後再儲存')).toBeInTheDocument();
    expect(saveButton()).toBeDisabled();
    fireEvent.change(text, { target: { value: '中'.repeat(1000) } });
    expect(screen.getByText('2.9 KB / 256 KB')).toBeInTheDocument();
    expect(saveButton()).toBeEnabled();
    unmount();
  });

  it('explains a file it cannot edit, from the daemon’s error', async () => {
    const { connection, view } = await fixture(ids.personal);
    const path = '/home/george/.claude/CLAUDE.md';
    const native = connection.client.call.bind(connection.client);
    connection.client.call = ((method, params) =>
      method === 'instructions.get'
        ? Promise.reject(
            new DaemonError(
              apiError('instructions_unsupported', 'symbolic link', { path, reason: 'link' }),
            ),
          )
        : native(method, params)) as typeof connection.client.call;
    const { unmount } = render(connection, view);

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent(`無法在這裡編輯「${path}」`);
    expect(alert).toHaveTextContent('請在沙箱的終端機裡修改');
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: '重試' })).toBeInTheDocument();
    unmount();
  });
});
