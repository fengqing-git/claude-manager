import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { apiError } from '@/ipc/errors';
import type { Language } from '@/ipc/types';
import { ids } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from '../chatStore';
import { showChat } from '../chatTestKit';
import { readDraft, setDraftText, useDraftStore } from '../draft/draftStore';
import { changeAgent } from '../engine/agentChange';
import { forgetFolderPrefs } from '../prefs/folderPrefs';
import { providerToStart } from '../prefs/startProvider';
import { FolderQuestion } from './FolderQuestion';
import { asksAboutFolder, folderConsent, forgetConsent } from './folderConsent';

const error = apiError('provider_folder_not_trusted', 'nobody said it may work here', {
  provider: 'Antigravity',
  folder: '/Users/me/projects/shop',
});
const TAB = {
  id: 'tab-1',
  provider: 'antigravity',
  cwd: '/Users/me/projects/shop',
  error,
} as const;

function show({ isStarting = false, language = 'zh-TW' as Language } = {}) {
  const [onStart, onClose] = [vi.fn(), vi.fn()];
  const panel = (
    <FolderQuestion
      tab={TAB}
      instance={ids.personal}
      isStarting={isStarting}
      onStart={onStart}
      onClose={onClose}
    />
  );
  return { onStart, onClose, ...renderWithProviders(panel, { language }) };
}

afterEach(() => forgetConsent(TAB.id));

describe('a folder its agent was never used in', () => {
  it('says what would run there, and which folder it is', async () => {
    show();
    expect(await screen.findByRole('status')).toHaveTextContent(
      '要讓 Antigravity 在「shop」裡工作嗎？',
    );
    expect(screen.getByText(/別人寫好的 hook（會自動執行的指令）和 MCP 工具/)).toBeVisible();
    expect(screen.getByText('/Users/me/projects/shop')).toBeVisible();
    expect(screen.getByText('允許以後，這個帳號不再為這個資料夾詢問。')).toBeVisible();
  });

  it('takes no key pressed for what was here before as a yes', async () => {
    const { user, onStart } = show();
    await screen.findByRole('status');
    await user.keyboard('{Enter} ');
    expect(onStart).not.toHaveBeenCalled();
    expect(folderConsent(TAB.id)).toEqual({});
  });

  it('starts it with the person’s yes, by keyboard alone', async () => {
    const { user, onStart } = show();
    await screen.findByRole('status');
    await user.tab();
    expect(screen.getByRole('button', { name: '允許' })).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(onStart).toHaveBeenCalledOnce();
    expect(folderConsent(TAB.id)).toEqual({ trustsFolder: true });
    expect(folderConsent('another-tab')).toEqual({});
  });

  it('leaves without one', async () => {
    const { user, onClose } = show();
    await user.click(await screen.findByRole('button', { name: '關閉' }));
    expect(onClose).toHaveBeenCalledOnce();
    expect(folderConsent(TAB.id)).toEqual({});
  });
});

describe('a conversation that was with another agent before', () => {
  const FOLDER = '/Users/me/projects/shop';
  const account = { id: ids.personal, hasAntigravity: true };
  const terminal = () => useTerminalStore.getState();

  function change() {
    const first = terminal().openTab(2, 'claude', FOLDER, { chat: true });
    showChat(first);
    setDraftText(first, 'Look into this');
    const id = changeAgent(first, ids.personal, 'antigravity') ?? '';
    // As it is where the daemon turned the start down: no conversation came of it.
    terminal().updateTab(id, { phase: 'failed', error });
    const onStart = vi.fn();
    const view = renderWithProviders(
      <FolderQuestion
        tab={terminal().tabs[id] as TerminalTab}
        instance={ids.personal}
        isStarting={false}
        onStart={onStart}
        onClose={vi.fn()}
      />,
    );
    return { ...view, id, onStart };
  }

  afterEach(() => {
    terminal().closeAll();
    useChatStore.setState({ chats: {}, viewers: {} });
    useDraftStore.setState({ drafts: {} });
    forgetFolderPrefs();
  });

  it('goes back there with what is written, as the folder’s next one does', async () => {
    const { user, id } = change();
    const back = await screen.findByRole('button', { name: '換回 Claude' });
    expect(providerToStart(account, FOLDER)).toBe('claude');
    await user.click(back);
    const opened = terminal().active[2] ?? '';
    expect(opened).not.toBe(id);
    expect(terminal().tabs[id]).toBeUndefined();
    expect(terminal().tabs[opened]).toMatchObject({ kind: 'claude', cwd: FOLDER });
    expect(terminal().tabs[opened]).not.toHaveProperty('provider');
    expect(readDraft(opened).text).toBe('Look into this');
    expect(providerToStart(account, FOLDER)).toBe('claude');
  });

  it('is what the folder’s next one starts with once the person allows it', async () => {
    const { user, id, onStart } = change();
    await user.click(await screen.findByRole('button', { name: '允許' }));
    expect(onStart).toHaveBeenCalledOnce();
    expect(providerToStart(account, FOLDER)).toBe('antigravity');
    expect(readDraft(id).text).toBe('Look into this');
    forgetConsent(id);
  });

  it('has nobody to go back to where it began with this one', async () => {
    show();
    await screen.findByRole('status');
    expect(screen.queryByRole('button', { name: /換回/ })).toBeNull();
  });
});

describe('which tabs ask', () => {
  it.each([
    ['failed', error, true],
    ['starting', error, false],
    ['failed', apiError('provider_signed_out', 'nobody'), false],
    ['failed', null, false],
  ] as const)('%s with %j', (phase, reason, asks) => {
    expect(asksAboutFolder({ phase, error: reason })).toBe(asks);
  });
});
