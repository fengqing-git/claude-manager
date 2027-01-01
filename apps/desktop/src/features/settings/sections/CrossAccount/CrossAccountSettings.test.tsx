import { screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { ACME, PERSONAL_ORGANIZATION } from '@/ipc/mock/crossAccount';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CrossAccountSettings } from './CrossAccountSettings';

const ACME_SWITCH = 'Acme：替我選擇「複製並繼續」';

function withOrganizations() {
  return createMockConnection({ live: false, latency: 0, sampleOrganizations: true });
}

function consentCalls(call: { mock: { calls: unknown[][] } }) {
  return call.mock.calls.filter(([method]) => method === 'crossAccount.setConsent');
}

async function press(control: HTMLElement, user: { keyboard: (keys: string) => Promise<void> }) {
  control.focus();
  await user.keyboard(' ');
}

describe('continuing conversations across accounts', () => {
  it('offers a switch only for an organization with two emails', async () => {
    const { unmount } = renderWithProviders(<CrossAccountSettings />, {
      connection: withOrganizations(),
    });
    const acme = await screen.findByRole('switch', { name: ACME_SWITCH });
    expect(acme).not.toBeChecked();
    expect(screen.getAllByRole('switch')).toHaveLength(1);
    const group = screen.getByRole('region', { name: 'Acme' });
    expect(group).toHaveTextContent('me@example.com');
    expect(group).toHaveTextContent('lab@example.org');
    const single = screen.getByRole('region', { name: '只有一個帳號的組織' });
    expect(single).toHaveTextContent(PERSONAL_ORGANIZATION.name ?? '');
    expect(single).toHaveTextContent('hello@example.net');
    expect(within(single).queryByRole('switch')).not.toBeInTheDocument();
    unmount();
  });

  it('asks before turning on, and agrees only once the person says so', async () => {
    const connection = withOrganizations();
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<CrossAccountSettings />, { connection });
    const acme = await screen.findByRole('switch', { name: ACME_SWITCH });

    await press(acme, user);
    const dialog = await screen.findByRole('alertdialog', { name: '讓 App 替你複製對話？' });
    expect(dialog).toHaveTextContent('在「Acme」的帳號之間');
    expect(dialog).toHaveTextContent('包括 Claude 讀過的檔案');
    expect(dialog).toHaveTextContent('管理員可能看得到');
    await waitFor(() => expect(within(dialog).getByRole('button', { name: '取消' })).toHaveFocus());
    expect(acme).not.toBeChecked();
    expect(consentCalls(call)).toHaveLength(0);

    await user.click(within(dialog).getByRole('button', { name: '同意' }));
    await waitFor(() => expect(acme).toBeChecked());
    expect(call).toHaveBeenCalledWith('crossAccount.setConsent', {
      organization: ACME.id,
      agreed: true,
    });
    expect(await screen.findByText(/^已於 .+同意$/)).toBeVisible();
    unmount();
  });

  it('changes nothing when the question is cancelled', async () => {
    const connection = withOrganizations();
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<CrossAccountSettings />, { connection });
    const acme = await screen.findByRole('switch', { name: ACME_SWITCH });

    await press(acme, user);
    const dialog = await screen.findByRole('alertdialog');
    await user.click(within(dialog).getByRole('button', { name: '取消' }));
    await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
    expect(acme).not.toBeChecked();
    expect(consentCalls(call)).toHaveLength(0);
    unmount();
  });

  it('turns off at once, without asking', async () => {
    const connection = withOrganizations();
    await connection.client.call('crossAccount.setConsent', {
      organization: ACME.id,
      agreed: true,
    });
    const call = vi.spyOn(connection.client, 'call');
    const { user, unmount } = renderWithProviders(<CrossAccountSettings />, { connection });
    const acme = await screen.findByRole('switch', { name: ACME_SWITCH });
    expect(acme).toBeChecked();

    await press(acme, user);
    await waitFor(() => expect(acme).not.toBeChecked());
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    expect(call).toHaveBeenCalledWith('crossAccount.setConsent', {
      organization: ACME.id,
      agreed: false,
    });
    unmount();
  });

  it('keeps the switch of an organization already agreed for, so that it can be turned off', async () => {
    const connection = withOrganizations();
    await connection.client.call('crossAccount.setConsent', {
      organization: PERSONAL_ORGANIZATION.id,
      agreed: true,
    });
    const { unmount } = renderWithProviders(<CrossAccountSettings />, { connection });
    const personal = await screen.findByRole('switch', {
      name: `${PERSONAL_ORGANIZATION.name}：替我選擇「複製並繼續」`,
    });
    expect(personal).toBeChecked();
    expect(screen.queryByRole('region', { name: '只有一個帳號的組織' })).not.toBeInTheDocument();
    unmount();
  });

  it('lists no account that is signed in with an API', async () => {
    const connection = withOrganizations();
    connection.scenarios.engines(2, 'cliApi');
    const { unmount } = renderWithProviders(<CrossAccountSettings />, { connection });
    expect(await screen.findByRole('switch', { name: ACME_SWITCH })).toBeInTheDocument();
    expect(screen.queryByText('hello@example.net')).not.toBeInTheDocument();
    expect(screen.queryByRole('region', { name: '只有一個帳號的組織' })).not.toBeInTheDocument();
    unmount();
  });

  it('says where organizations come from while no account has told', async () => {
    const { unmount } = renderWithProviders(<CrossAccountSettings />);
    expect(await screen.findByRole('heading', { name: '還沒有組織資訊' })).toBeVisible();
    expect(screen.queryByRole('switch')).not.toBeInTheDocument();
    unmount();
  });
});
