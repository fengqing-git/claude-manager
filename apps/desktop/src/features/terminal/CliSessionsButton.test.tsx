import { screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { sampleInstance } from '@/test/fixtures';
import { renderWithProviders } from '@/test/renderWithProviders';
import { CliSessionsButton } from './CliSessionsButton';

describe('sessions opened from a terminal', () => {
  it('show as a count at the tab bar’s end, named in full, and list on click', async () => {
    const { user, unmount } = renderWithProviders(
      <CliSessionsButton view={sampleInstance('work')} />,
    );
    const button = await screen.findByRole('button', { name: '另有 3 個工作階段在終端機' });
    expect(button).toHaveTextContent('3');

    await user.click(button);
    const list = await screen.findByRole('dialog', { name: '在終端機中執行' });
    const sessions = within(list).getAllByRole('listitem');
    expect(sessions).toHaveLength(3);
    expect(sessions[0]).toHaveTextContent('~/Developer/app');
    expect(sessions[0]).toHaveTextContent('ttys001');
    unmount();
  });
});
