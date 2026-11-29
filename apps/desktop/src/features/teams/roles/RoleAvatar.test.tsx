import { waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { i18n } from '@/i18n';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { isLocalPicture, RoleAvatar } from './RoleAvatar';
import { roleName, roleSummary } from './roleName';

const PNG = 'data:image/png;base64,iVBORw0KGgo=';

describe('a role’s avatar', () => {
  it('draws a built-in picture in its color', async () => {
    const { container } = renderWithProviders(
      <RoleAvatar
        team="g1cmdv"
        role={{ id: 'coding', avatar: { kind: 'icon', icon: 'code', color: 'blue' } }}
      />,
    );
    await waitFor(() => expect(container.querySelector('[data-kind="icon"]')).not.toBeNull());
    const tile = container.querySelector('[data-kind="icon"]') as HTMLElement;
    expect(tile).toHaveAttribute('aria-hidden', 'true');
    expect(tile.style.getPropertyValue('--_tint')).toBe('var(--team-color-blue-tint)');
    expect(tile.querySelector('svg')).not.toBeNull();
  });

  it('sets one or two characters', async () => {
    const { container } = renderWithProviders(
      <RoleAvatar
        team="g1cmdv"
        role={{ id: 'r7sec1', avatar: { kind: 'text', text: '資安', color: 'red' } }}
      />,
    );
    await waitFor(() =>
      expect(container.querySelector('[data-length="2"]')).toHaveTextContent('資安'),
    );
  });

  it('shows a draft’s own picture without asking for the stored one', async () => {
    const { container } = renderWithProviders(
      <RoleAvatar
        team="draft"
        role={{ id: 'new', avatar: { kind: 'image', version: '' } }}
        picture={PNG}
      />,
    );
    await waitFor(() => expect(container.querySelector('img')).toHaveAttribute('src', PNG));
  });

  it('never loads a picture from elsewhere', async () => {
    expect(isLocalPicture(PNG)).toBe(true);
    expect(isLocalPicture('https://example.com/a.png')).toBe(false);
    expect(isLocalPicture('data:image/svg+xml;base64,PHN2Zz4=')).toBe(false);
    const { container } = renderWithProviders(
      <RoleAvatar
        team="draft"
        role={{ id: 'new', avatar: { kind: 'text', text: '測', color: 'teal' } }}
        picture="https://example.com/a.png"
      />,
    );
    await waitFor(() => expect(container.querySelector('[data-kind="text"]')).not.toBeNull());
    expect(container.querySelector('img')).toBeNull();
  });

  it('shows nothing the daemon gives that is not a picture of its own', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const asked = vi.fn();
    vi.spyOn(connection.client, 'call').mockImplementation((async (method: string) => {
      asked(method);
      return { dataUrl: 'https://example.com/a.png' };
    }) as never);
    const { container } = renderWithProviders(
      <RoleAvatar team="g1cmdv" role={{ id: 'r9pic1', avatar: { kind: 'image', version: '2' } }} />,
      { connection },
    );
    await waitFor(() => expect(asked).toHaveBeenCalledWith('teams.roleImage'));
    await new Promise((resolve) => setTimeout(resolve, 20));
    expect(container.querySelector('img')).toBeNull();
  });
});

describe('a role’s name', () => {
  it('is the preset’s own until the person names it', () => {
    const t = i18n.getFixedT('zh-TW');
    expect(roleName({ preset: 'coding' }, t)).toBe('程式設計');
    expect(roleName({ preset: 'coding', name: '後端' }, t)).toBe('後端');
    expect(roleSummary({ preset: 'lead' }, t)).toBe('主對話・拆解與派工');
    expect(roleSummary({ duty: '檢查改動是否帶來安全風險。不直接改程式。' }, t)).toBe(
      '檢查改動是否帶來安全風險',
    );
  });
});
