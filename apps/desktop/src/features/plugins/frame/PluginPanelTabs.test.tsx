import { screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { PanelTabs } from '@/features/crew/board/PanelTabs';
import { i18n, LANGUAGES } from '@/i18n';
import { renderWithProviders } from '@/test/renderWithProviders';
import { PluginPanelTabs } from './PluginPanelTabs';

// The mock lists plugins with pages when the address says so, as the browser preview does.
beforeEach(() => window.history.replaceState(null, '', '/?pluginFrames'));
afterEach(() => window.history.replaceState(null, '', '/'));

/** The crew panel, its own tabs under the row that a plugin's page adds. */
function Panel() {
  return (
    <PluginPanelTabs>
      <PanelTabs
        tab="tasks"
        panels={{ tasks: 'tasks', board: 'board' }}
        tasks={null}
        forYou={0}
        isBoardOff={false}
        onTab={() => undefined}
      />
    </PluginPanelTabs>
  );
}

describe('the crew panel with a plugin’s page in it', () => {
  it.each(LANGUAGES)('calls the crew’s tab what the sidebar calls it, in %s', async (language) => {
    const t = i18n.getFixedT(language);
    renderWithProviders(<Panel />, { language });
    await screen.findByRole('tab', { name: 'Radar' });
    const row = screen.getByRole('tablist', { name: t('pluginFrames.panelTabs') });
    expect(within(row).getAllByRole('tab')[0]).toHaveAccessibleName(t('nav.team'));
    // The crew's own first tab keeps its name, which no other tab has.
    expect(screen.getAllByRole('tab', { name: t('crew.rail.title') })).toHaveLength(1);
  });
});
