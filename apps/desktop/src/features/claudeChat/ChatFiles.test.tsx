import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { ChatFiles } from './ChatFiles';

describe('ChatFiles', () => {
  it('lists each file by its name, the whole path on hover', async () => {
    const path = `/home/leah/.cache/cm/attachments/${'a'.repeat(32)}/report.pdf`;
    renderWithProviders(<ChatFiles files={[{ path, name: 'report.pdf' }]} />);
    const files = await screen.findByRole('list', { name: '已加入的檔案' });
    const file = within(files).getByRole('listitem');
    expect(file).toHaveTextContent('report.pdf');
    expect(file).not.toHaveTextContent('/home/leah');
    expect(file).toHaveAttribute('title', path);
  });

  it('draws nothing for a message without files', () => {
    renderWithProviders(<ChatFiles files={[]} />);
    expect(screen.queryByRole('list')).toBeNull();
  });
});
