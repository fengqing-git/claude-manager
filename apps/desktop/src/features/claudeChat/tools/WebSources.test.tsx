import { screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { FetchedPage, WebSources } from './WebSources';

function setup() {
  const connection = createMockConnection({ live: false, latency: 0 });
  const openExternal = vi.spyOn(connection.host, 'openExternal').mockResolvedValue();
  return { connection, openExternal };
}

describe('WebSources', () => {
  it('lists each page by title and site, and opens it in the browser', async () => {
    const { connection, openExternal } = setup();
    const { user } = renderWithProviders(
      <WebSources
        sources={[
          { title: 'Tokio tutorial', url: 'https://tokio.rs/tokio/tutorial' },
          { title: 'Docs', url: 'http://docs.example.com/a?b=c' },
        ]}
      />,
      { connection },
    );
    expect(await screen.findByText('來源')).toBeInTheDocument();
    const link = screen.getByRole('link', { name: /Tokio tutorial/ });
    expect(link).toHaveTextContent('tokio.rs');
    await user.click(link);
    expect(openExternal).toHaveBeenCalledWith('https://tokio.rs/tokio/tutorial');
    expect(screen.getByRole('link', { name: /Docs/ })).toHaveTextContent('docs.example.com');
  });

  it('never offers to open an address that is not a web page', async () => {
    const { connection, openExternal } = setup();
    const { user } = renderWithProviders(
      <WebSources
        sources={[
          { title: 'Run me', url: 'javascript:alert(1)' },
          { title: 'A file', url: 'file:///etc/passwd' },
        ]}
      />,
      { connection },
    );
    await user.click(await screen.findByText('Run me'));
    expect(screen.queryByRole('link')).toBeNull();
    expect(openExternal).not.toHaveBeenCalled();
  });
});

describe('FetchedPage', () => {
  it('names the site and the server’s answer, then the address', async () => {
    const { connection, openExternal } = setup();
    const { user } = renderWithProviders(
      <FetchedPage
        detail={{ kind: 'fetch', url: 'https://example.com/page', code: 200, bytes: 1024 }}
      />,
      { connection },
    );
    expect(await screen.findByText('example.com（200）')).toBeInTheDocument();
    await user.click(screen.getByRole('link', { name: 'https://example.com/page' }));
    expect(openExternal).toHaveBeenCalledWith('https://example.com/page');
  });
});
