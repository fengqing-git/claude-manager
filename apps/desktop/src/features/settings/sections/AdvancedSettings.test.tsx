import { act, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { HELLO_ON } from '@/features/claudeChat/viewer/daemonTestKit';
import { createMockConnection } from '@/ipc/mock';
import { renderWithProviders } from '@/test/renderWithProviders';
import { AdvancedSettings, isEngineOn, preferenceFor } from './AdvancedSettings';

const NAME = '新版對話引擎（測試中）';

function connected(engine?: { isOn: boolean; reason?: string }) {
  const connection = createMockConnection({ live: false, latency: 0 });
  if (engine) {
    const call = connection.client.call.bind(connection.client);
    vi.spyOn(connection.client, 'call').mockImplementation(((method: string, params: unknown) =>
      method === 'chat.hello'
        ? Promise.resolve({ ...HELLO_ON, engine })
        : call(method as never, params as never)) as never);
  }
  return connection;
}

describe('advanced settings', () => {
  it('turns the new engine on and off for the tabs that open from now on', async () => {
    const connection = connected();
    const call = vi.spyOn(connection.client, 'call');
    const { user } = renderWithProviders(<AdvancedSettings />, { connection });
    const engine = await screen.findByRole('switch', { name: NAME });
    await waitFor(() => expect(engine).toBeEnabled());
    expect(engine).not.toBeChecked();
    expect(screen.getByText('只套用到之後開啟的對話分頁')).toBeVisible();
    await user.click(engine);
    expect(call).toHaveBeenCalledWith('prefs.update', { chatEngine: 'daemon' });
    await waitFor(() => expect(engine).toBeChecked());
    await user.click(engine);
    expect(call).toHaveBeenCalledWith('prefs.update', { chatEngine: 'app' });
    await waitFor(() => expect(engine).not.toBeChecked());
  });

  it('stays where it was put until the engine is read again', async () => {
    const connection = createMockConnection({ live: false, latency: 0 });
    const call = connection.client.call.bind(connection.client);
    let preference = 'auto';
    let held: Promise<void> | null = null;
    const calls = vi.spyOn(connection.client, 'call').mockImplementation((async (
      method: string,
      params: unknown,
    ) => {
      if (method === 'prefs.update') {
        preference = (params as { chatEngine?: string }).chatEngine ?? preference;
      }
      if (method !== 'chat.hello') return call(method as never, params as never);
      if (held) await held;
      // The build turns it on; choosing the app's engine turns it off.
      return {
        ...HELLO_ON,
        engine:
          preference === 'app'
            ? { isOn: false, reason: 'preference' }
            : { isOn: true, reason: preference === 'auto' ? 'build' : 'preference' },
      };
    }) as never);
    const { user } = renderWithProviders(<AdvancedSettings />, { connection });
    const engine = await screen.findByRole('switch', { name: NAME });
    await waitFor(() => expect(engine).toBeChecked());

    await user.click(engine);
    await waitFor(() => expect(engine).not.toBeChecked());
    await waitFor(() => expect(calls).toHaveBeenCalledWith('prefs.update', { chatEngine: 'app' }));
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });

    // Back on is the build's own default, `auto`; the engine says so only once read again.
    let release = () => {};
    held = new Promise((resolve) => {
      release = resolve;
    });
    await user.click(engine);
    await waitFor(() => expect(calls).toHaveBeenCalledWith('prefs.update', { chatEngine: 'auto' }));
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    expect(engine).toBeChecked();

    await act(async () => release());
    await waitFor(() => expect(engine).toBeChecked());
  });

  it('says the server paused it, and cannot be turned on', async () => {
    const connection = connected({ isOn: false, reason: 'server' });
    renderWithProviders(<AdvancedSettings />, { connection });
    const engine = await screen.findByRole('switch', { name: NAME });
    expect(await screen.findByText('伺服器已暫停這項功能')).toBeVisible();
    expect(engine).toHaveAccessibleDescription('伺服器已暫停這項功能');
    expect(engine).toBeDisabled();
    expect(engine).not.toBeChecked();
  });

  it('shows what the build decides while the person chose nothing', async () => {
    renderWithProviders(<AdvancedSettings />, {
      connection: connected({ isOn: true, reason: 'build' }),
    });
    const engine = await screen.findByRole('switch', { name: NAME });
    await waitFor(() => expect(engine).toBeChecked());
  });

  it('goes back to the build’s own default when the choice agrees with it', () => {
    expect(preferenceFor(true, false)).toBe('daemon');
    expect(preferenceFor(false, false)).toBe('auto');
    expect(preferenceFor(true, true)).toBe('auto');
    expect(preferenceFor(false, true)).toBe('app');
    expect(preferenceFor(true, null)).toBe('daemon');
    expect(isEngineOn('auto', { isOn: true, reason: 'build', capabilities: [] })).toBe(true);
    expect(isEngineOn('daemon', { isOn: false, reason: 'server', capabilities: [] })).toBe(false);
    expect(isEngineOn('daemon', undefined)).toBe(true);
    expect(isEngineOn('app', { isOn: true, reason: 'build', capabilities: [] })).toBe(false);
  });
});
