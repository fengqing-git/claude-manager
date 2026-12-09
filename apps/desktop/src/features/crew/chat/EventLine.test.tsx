import { screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { TeamLeadChange } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import { EventLine } from './EventLine';

describe('a change of leads in the conversation', () => {
  it('says the lead handed over before its usage ran out', async () => {
    const at = '2026-12-05T10:00:00Z';
    const change: TeamLeadChange = {
      from: { worker: { account: 'a1' }, name: 'Work' },
      to: { worker: { account: 'a2' }, name: 'Personal' },
      cause: 'nearly_full',
      at,
    };
    const view = renderWithProviders(
      <EventLine event={{ id: 'e1', at: Date.parse(at), change }} />,
    );
    expect(await screen.findByRole('note')).toHaveTextContent(
      /^Work 額度快用完，改由 Personal 擔任駕駛員，對話接續 · /,
    );
    view.unmount();
  });
});
