import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { SearchResults } from './SearchResults';

describe('SearchResults', () => {
  it('shows files with their matching lines, the shared folder said once', async () => {
    renderWithProviders(
      <SearchResults
        text={
          '/w/src/auth.rs:12:fn refresh() {\n/w/src/auth.rs:40:refresh();\n/w/src/lib.rs:3:mod auth;'
        }
      />,
    );
    expect(await screen.findByText('2 個檔案，3 行')).toBeInTheDocument();
    expect(screen.getByText('/w/src/')).toBeInTheDocument();
    expect(screen.getByText('auth.rs')).toBeInTheDocument();
    expect(screen.getByText('fn refresh() {')).toBeInTheDocument();
    expect(screen.getByText('40')).toBeInTheDocument();
  });

  it('lists bare paths as files', async () => {
    renderWithProviders(<SearchResults text={'/w/a/one.ts\n/w/b/two.ts'} />);
    expect(await screen.findByText('2 個檔案')).toBeInTheDocument();
    expect(screen.getByText('one.ts')).toBeInTheDocument();
    expect(screen.getByText('b/')).toBeInTheDocument();
  });

  it('shows 20 rows, then the rest on request', async () => {
    const text = Array.from({ length: 30 }, (_, index) => `/w/file${index}.ts`).join('\n');
    const { user } = renderWithProviders(<SearchResults text={text} />);
    expect(await screen.findByText('file19.ts')).toBeInTheDocument();
    expect(screen.queryByText('file20.ts')).toBeNull();
    await user.click(screen.getByRole('button', { name: '還有 10 筆' }));
    expect(screen.getByText('file29.ts')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /還有/ })).toBeNull();
  });

  it('shows text of another shape as it is', async () => {
    renderWithProviders(<SearchResults text="No files found" />);
    expect(await screen.findByText('No files found')).toBeInTheDocument();
    expect(screen.queryByText(/個檔案/)).toBeNull();
  });
});
