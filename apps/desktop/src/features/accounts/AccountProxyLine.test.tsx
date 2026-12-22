import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { connectionWithChainedSocks5 } from '@/features/proxies/proxyTestKit';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AccountProxyLine } from './AccountProxyLine';
import { ProxySelect } from './ProxySelect';

describe('an account’s proxy, in short', () => {
  it('tags a proxy that isn’t SOCKS5 with its protocol', async () => {
    const linked = renderWithProviders(<AccountProxyLine view={sampleInstance('clientA')} />);
    expect(await screen.findByText('Singapore')).toBeVisible();
    expect(screen.getByText('VLESS')).toBeVisible();
    linked.unmount();

    const plain = renderWithProviders(<AccountProxyLine view={sampleInstance('research')} />);
    expect(await screen.findByText('Taipei')).toBeVisible();
    expect(plain.container).not.toHaveTextContent('SOCKS5');
    plain.unmount();
  });

  it('tags a SOCKS5 server behind a front node, which is not a plain one', async () => {
    const { connection, proxy } = await connectionWithChainedSocks5();
    const view = structuredClone(sampleInstance('research'));
    view.instance.proxyId = proxy.id;
    const { unmount } = renderWithProviders(<AccountProxyLine view={view} />, { connection });
    expect(await screen.findByText('Static IP')).toBeVisible();
    expect(screen.getByText('SOCKS5')).toBeVisible();
    unmount();
  });

  it('names the protocol where a proxy is picked', async () => {
    const { user, unmount } = renderWithProviders(<ProxySelect value={null} onChange={() => {}} />);
    await user.click(await screen.findByRole('button', { name: /代理伺服器/ }));
    const listbox = await screen.findByRole('listbox');
    expect(within(listbox).getByText(/^VLESS · sg\.example\.net:443/)).toBeVisible();
    expect(within(listbox).getByText(/^Hysteria 2 · osaka-home\.example\.org:8443/)).toBeVisible();
    expect(within(listbox).getByText(/^tokyo1\.example\.net:1080/)).toBeVisible();
    unmount();
  });
});
