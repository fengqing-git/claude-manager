import { act, screen } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { crewMock } from '../crewTestKit';
import { PauseBanner } from './PauseBanner';

let dispose: (() => void) | null = null;
afterEach(() => {
  dispose?.();
  dispose = null;
});

it('says since when all work is paused, and which plugin paused it', async () => {
  const { connection, crew } = crewMock();
  dispose = connection.dispose;
  renderWithProviders(<PauseBanner />, { connection });

  act(() => {
    crew.setPause(true);
  });
  expect(await screen.findByText(/^\d{2}:\d{2} 暫停$/)).toBeInTheDocument();

  act(() => {
    crew.setPause(true, { id: 'p1', slug: 'tidy', name: 'Tidy' });
  });
  expect(await screen.findByText(/^插件「Tidy」在 \d{2}:\d{2} 暫停$/)).toBeInTheDocument();
  expect(screen.getByRole('button', { name: '全部繼續' })).toBeInTheDocument();
});
