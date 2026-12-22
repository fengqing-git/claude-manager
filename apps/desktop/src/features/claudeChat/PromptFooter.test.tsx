import { act, fireEvent, screen, waitFor } from '@testing-library/react';
import { useState } from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { pretendPlatform } from '@/test/fixtures';
import { pressChord } from '@/test/keys';
import { renderWithProviders } from '@/test/renderWithProviders';
import { patchChat, showChat } from './chatTestKit';
import { type FooterPanel, PromptFooter } from './PromptFooter';

vi.mock('./chatActions', () => ({
  refreshContext: vi.fn(),
  refreshUsage: vi.fn(),
}));
vi.mock('./modeControl', () => ({ switchMode: vi.fn(), syncMode: vi.fn() }));
vi.mock('./ultracodeControl', () => ({ switchUltracode: vi.fn() }));

const TAB = 'tab';

function Footer() {
  const [panel, setPanel] = useState<FooterPanel>(null);
  return <PromptFooter tabId={TAB} panel={panel} onPanelChange={setPanel} readDraft={() => null} />;
}

type User = ReturnType<typeof renderWithProviders>['user'];

/** The keys in a button's tooltip, which keyboard focus shows at once. */
async function keysShownFor(user: User, button: HTMLElement) {
  await user.tab();
  act(() => button.focus());
  await waitFor(() => expect(button).toHaveAttribute('aria-describedby'));
  const tooltip = document.getElementById(button.getAttribute('aria-describedby') ?? '');
  return tooltip?.querySelector('kbd')?.textContent ?? '';
}

/** Presses `chord` where the keyboard is; the window hears it from there. */
function press(chord: string) {
  fireEvent.keyDown(document.activeElement ?? document.body, pressChord(chord));
}

describe('the keys of the footer’s menus', () => {
  beforeEach(() => {
    showChat(TAB, { cli: '2.1.325', model: 'claude-opus-5-5', effort: 'high' });
  });

  it.each([
    ['mac', '權限模式', /手動核准/, '⇧⌘M'],
    ['mac', '模型', /Opus 5\.5/, '⇧⌘I'],
    ['windows', '權限模式', /手動核准/, 'Ctrl+Shift+M'],
    ['windows', '模型', /Opus 5\.5/, 'Ctrl+Shift+I'],
  ] as const)(
    'on %s, the hint for %s is the keys that open it',
    async (platform, menu, name, keys) => {
      pretendPlatform(platform);
      const { user } = renderWithProviders(<Footer />);
      const shown = await keysShownFor(user, await screen.findByRole('button', { name }));
      expect(shown).toBe(keys);

      press(shown);
      expect(await screen.findByRole('menu')).toHaveAttribute('aria-label', menu);
    },
  );

  it.each([
    ['⌃⇧M', '權限模式'],
    ['⌃⇧I', '模型'],
  ])('on mac, %s still opens %s, with Ctrl in place of ⌘', async (chord, menu) => {
    pretendPlatform('mac');
    renderWithProviders(<Footer />);
    await screen.findByRole('button', { name: /Opus 5\.5/ });
    press(chord);
    expect(await screen.findByRole('menu')).toHaveAttribute('aria-label', menu);
  });
});

describe('the permission mode', () => {
  it('is not shown until the CLI’s own is known, and its menu does not open by itself then', async () => {
    pretendPlatform('mac');
    showChat(TAB, { isModeKnown: false });
    renderWithProviders(<Footer />);
    await screen.findByRole('button', { name: /Opus 5\.5/ });
    expect(screen.queryByRole('button', { name: /手動核准/ })).toBeNull();
    press('⇧⌘M');
    act(() => patchChat(TAB, { mode: 'auto', isModeKnown: true }));
    expect(await screen.findByRole('button', { name: '自動' })).toBeInTheDocument();
    expect(screen.queryByRole('menu')).toBeNull();
  });

  it('shows the one it is switching to even then', async () => {
    showChat(TAB, { isModeKnown: false, switchingMode: 'plan' });
    renderWithProviders(<Footer />);
    expect(await screen.findByRole('button', { name: /規劃模式/ })).toBeDisabled();
  });
});
