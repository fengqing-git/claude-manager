import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { ids } from '@/ipc/mock/fixtures';
import type { ImportSshServers } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ImportSshSheet } from './ImportSshSheet';

function open() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const sent: ImportSshServers[] = [];
  const call = connection.client.call.bind(connection.client);
  connection.client.call = (async (method: string, params: unknown) => {
    if (method === 'sshServer.import') sent.push(params as ImportSshServers);
    return call(method as never, params as never);
  }) as typeof connection.client.call;
  const view = renderWithProviders(<ImportSshSheet isOpen onOpenChange={() => {}} />, {
    connection,
  });
  return { ...view, sent };
}

async function hostRow(alias: string) {
  const box = await screen.findByRole('checkbox', { name: new RegExp(`^${alias}`) });
  const row = box.closest('li');
  if (!row) throw new Error(`no row for ${alias}`);
  return { box, row };
}

describe('importing from ~/.ssh/config', () => {
  it('lists each host with its key and known_hosts, ready ones checked, others quiet', async () => {
    const { unmount } = open();
    const devbox = await hostRow('devbox');
    expect(devbox.box).toBeChecked();
    expect(within(devbox.row).getByText('金鑰可以使用')).toBeVisible();
    expect(within(devbox.row).getByText('known_hosts 有主機金鑰')).toBeVisible();

    const build = await hostRow('build-server');
    expect(build.box).not.toBeChecked();
    expect(within(build.row).getByText('需要密語')).toBeVisible();
    expect(within(build.row).getByText('主機金鑰待確認')).toBeVisible();

    expect((await hostRow('old-vps')).box).toBeDisabled();
    expect((await hostRow('client-box')).box).toBeDisabled();
    const staging = await hostRow('staging');
    expect(staging.box).toBeDisabled();
    expect(within(staging.row).getByText('已登記')).toBeVisible();
    expect(within((await hostRow('east-app')).row).getByText('經 jump-east')).toBeVisible();
    expect(screen.getByRole('button', { name: '匯入 3 台' })).toBeEnabled();
    unmount();
  });

  it('asks for a passphrase or password for the hosts that need one, then shows each result', async () => {
    const { user, sent, unmount } = open();
    const build = await hostRow('build-server');
    const pi = await hostRow('raspberry');
    await user.click(build.box);
    await user.click(pi.box);
    const passphrase = within(build.row).getByLabelText('「build-server」的密語', {
      selector: 'input',
    });
    const password = within(pi.row).getByLabelText('「raspberry」的密碼', { selector: 'input' });

    await user.click(screen.getByRole('button', { name: '匯入 5 台' }));
    expect(await screen.findByText('請填寫勾選的主機需要的密語或密碼。')).toBeVisible();
    expect(sent).toHaveLength(0);

    await user.type(passphrase, 'secret');
    await user.type(password, 'raspberry');
    await user.click(screen.getByRole('switch', { name: '讓 Work 使用' }));
    await user.click(screen.getByRole('button', { name: '匯入 5 台' }));

    await waitFor(() => expect(sent).toHaveLength(1));
    const hosts = Object.fromEntries(sent[0]?.hosts.map((host) => [host.alias, host]) ?? []);
    expect(hosts['build-server']).toEqual({
      alias: 'build-server',
      name: null,
      passphrase: 'secret',
      password: null,
    });
    expect(hosts.raspberry).toMatchObject({ passphrase: null, password: 'raspberry' });
    expect(hosts.devbox).toMatchObject({ passphrase: null, password: null });
    expect(sent[0]?.accounts).toEqual([ids.work]);

    const results = await screen.findByRole('list', { name: '主機' });
    expect(within(results).getByText('已新增「build-server」')).toBeVisible();
    expect(within(results).getByText('pi@raspberrypi.local:22')).toBeVisible();
    expect(await screen.findByText('已匯入 5 台伺服器。')).toBeVisible();
    unmount();
  });

  it('brings a jump host along when a host behind it is chosen', async () => {
    const { user, unmount } = open();
    const jump = await hostRow('jump-east');
    await user.click(jump.box);
    expect(jump.box).not.toBeChecked();
    const east = await hostRow('east-app');
    await user.click(east.box);
    await user.click(east.box);
    expect(east.box).toBeChecked();
    expect(jump.box).toBeChecked();
    unmount();
  });
});
