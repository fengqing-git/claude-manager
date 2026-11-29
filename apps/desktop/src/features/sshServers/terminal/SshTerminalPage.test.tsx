import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockConnection, type MockConnection } from '@/ipc/mock';
import { sshIds } from '@/ipc/mock/sshServers';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useSshTestStore } from '../useSshTests';
import { SshTerminalPage } from './SshTerminalPage';
import { closeSshTab, openSshTerminal } from './sshTabActions';
import { tabTitle, useSshTerminalStore } from './sshTerminalStore';

vi.mock('@xterm/xterm', () => ({
  Terminal: class {
    options = {};
    cols = 80;
    rows = 24;
    unicode = { activeVersion: '' };
    attachCustomKeyEventHandler() {}
    onData = () => ({ dispose() {} });
    onBinary = () => ({ dispose() {} });
    onResize = () => ({ dispose() {} });
    onWriteParsed = () => ({ dispose() {} });
    onRender = () => ({ dispose() {} });
    loadAddon() {}
    open(element: HTMLElement) {
      element.append(document.createElement('textarea'));
    }
    write(_data: unknown, done?: () => void) {
      done?.();
    }
    reset() {}
    refresh() {}
    focus() {}
    blur() {}
    dispose() {}
    hasSelection = () => false;
    clearSelection() {}
  },
}));
vi.mock('@xterm/addon-fit', () => ({
  FitAddon: class {
    fit() {}
  },
}));
vi.mock('@xterm/addon-search', () => ({ SearchAddon: class {} }));
vi.mock('@xterm/addon-unicode11', () => ({ Unicode11Addon: class {} }));
vi.mock('@xterm/addon-web-links', () => ({ WebLinksAddon: class {} }));
vi.mock('@xterm/addon-webgl', () => ({
  WebglAddon: class {
    onContextLoss() {}
  },
}));

async function terminalsOn(connection: MockConnection, server: string) {
  const activity = await connection.client.call('sshServer.activity', null);
  return activity.find((entry) => entry.server === server)?.terminals ?? 0;
}

/** The page, and a way to leave it and come back, as navigating does. */
function Away() {
  const [shown, setShown] = useState(true);
  return (
    <>
      {shown && <SshTerminalPage />}
      <button type="button" onClick={() => setShown((value) => !value)}>
        away
      </button>
    </>
  );
}

function phaseOf(id: string) {
  return useSshTerminalStore.getState().tabs[id]?.phase;
}

beforeEach(() => {
  vi.spyOn(Element.prototype, 'clientWidth', 'get').mockReturnValue(800);
  vi.spyOn(Element.prototype, 'clientHeight', 'get').mockReturnValue(600);
});

afterEach(() => {
  for (const id of [...useSshTerminalStore.getState().order]) closeSshTab(id);
  useSshTestStore.setState({ results: {}, testing: {}, accepted: {} });
  vi.restoreAllMocks();
});

describe('SSH terminal tabs', () => {
  it('number the tabs of one server only while there is more than one', () => {
    const first = useSshTerminalStore.getState().openTab(sshIds.staging, 'staging');
    const second = useSshTerminalStore.getState().openTab(sshIds.staging, 'staging');
    const other = useSshTerminalStore.getState().openTab(sshIds.prodWeb, 'prod-web');
    const tabs = Object.values(useSshTerminalStore.getState().tabs);
    const titleOf = (id: string) => {
      const tab = useSshTerminalStore.getState().tabs[id];
      if (!tab) throw new Error('no tab');
      return tabTitle(tab, tabs, tab.name);
    };
    expect([titleOf(first), titleOf(second), titleOf(other)]).toEqual([
      'staging 1',
      'staging 2',
      'prod-web',
    ]);
    expect(useSshTerminalStore.getState().active).toBe(other);
    useSshTerminalStore.getState().closeTab(other);
    expect(useSshTerminalStore.getState().active).toBe(second);
  });

  it('open a shell, keep it while away from the page, and end it when closed', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const id = openSshTerminal({ id: sshIds.staging, name: 'staging' });
    const { user, unmount } = renderWithProviders(<Away />, { connection });
    expect(await screen.findByRole('tab', { name: 'staging' })).toBeVisible();
    await waitFor(() => expect(phaseOf(id)).toBe('ready'));
    expect(await terminalsOn(connection, sshIds.staging)).toBe(1);

    // Leaving the page only hides the terminal.
    await user.click(screen.getByRole('button', { name: 'away' }));
    expect(screen.queryByRole('tab', { name: 'staging' })).toBeNull();
    expect(phaseOf(id)).toBe('ready');
    expect(await terminalsOn(connection, sshIds.staging)).toBe(1);

    await user.click(screen.getByRole('button', { name: 'away' }));
    fireEvent.contextMenu(await screen.findByRole('tab', { name: 'staging' }));
    const menu = await screen.findByRole('menu', { name: 'SSH 終端機分頁' });
    await user.click(within(menu).getByRole('menuitem', { name: '關閉' }));
    await waitFor(() => expect(useSshTerminalStore.getState().order).toHaveLength(0));
    await waitFor(async () => expect(await terminalsOn(connection, sshIds.staging)).toBe(0));
    expect(await screen.findByRole('heading', { name: '沒有開啟的 SSH 終端機' })).toBeVisible();
    unmount();
  });

  it('ask about an unknown host key in the tab, then open the shell once trusted', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const id = openSshTerminal({ id: sshIds.tokyoGpu, name: 'tokyo-gpu' });
    const { user, unmount } = renderWithProviders(<SshTerminalPage />, { connection });
    await waitFor(() => expect(phaseOf(id)).toBe('failed'));
    expect(useSshTerminalStore.getState().tabs[id]?.error?.code).toBe('ssh_host_key_unknown');
    const card = await screen.findByRole('region', { name: '第一次連到這台伺服器' });
    await user.click(within(card).getByRole('button', { name: '信任並繼續' }));
    await waitFor(() => expect(phaseOf(id)).toBe('ready'));
    unmount();
  });
});
