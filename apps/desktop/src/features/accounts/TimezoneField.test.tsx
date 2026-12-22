import { screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { TimezoneField } from './TimezoneField';

afterEach(() => vi.restoreAllMocks());

describe('the time zone field', () => {
  it('shows the current time zone when the engine lists that place by its old name only', async () => {
    vi.spyOn(Intl, 'supportedValuesOf').mockReturnValue(['Asia/Calcutta', 'Asia/Tokyo', 'UTC']);
    const onChange = vi.fn();
    const { user } = renderWithProviders(
      <TimezoneField value="Asia/Kolkata" onChange={onChange} />,
    );
    const field = await screen.findByRole('combobox', { name: '時區' });
    expect(field).toHaveValue('Asia/Kolkata');

    await user.clear(field);
    await user.type(field, 'Tokyo');
    await user.click(await screen.findByRole('option', { name: 'Asia/Tokyo' }));
    expect(onChange).toHaveBeenLastCalledWith('Asia/Tokyo');
  });
});
