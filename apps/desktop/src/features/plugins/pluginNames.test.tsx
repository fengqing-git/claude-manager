import { screen } from '@testing-library/react';
import { afterEach, expect, it } from 'vitest';
import { pluginIdOf } from '@/ipc/mock/pluginIds';
import type { PluginActor } from '@/ipc/types';
import { renderWithProviders } from '@/test/renderWithProviders';
import {
  forgetPluginNames,
  pluginNameNow,
  quotedIn,
  shownPluginName,
  useKeepPluginNames,
  usePluginNames,
} from './pluginNames';

const installed = [{ id: 'p1', name: '整理助手' }];

afterEach(() => forgetPluginNames());

it('names an installed plugin as the list does, in the app’s language', () => {
  expect(shownPluginName({ id: 'p1', slug: 'tidy', name: 'Tidy' }, installed)).toBe('整理助手');
});

it('names a removed one as its record kept it, else by its slug', () => {
  expect(shownPluginName({ id: 'p2', slug: 'tidy', name: 'Tidy' }, installed)).toBe('Tidy');
  expect(shownPluginName({ id: 'p2', slug: 'tidy', name: '  ' }, installed)).toBe('tidy');
  expect(shownPluginName({ id: 'p1', slug: 'tidy', name: 'Tidy' }, undefined)).toBe('Tidy');
});

it('never takes the name of another plugin for one a record named only by name', () => {
  expect(shownPluginName({ id: '', slug: '', name: 'Tidy' }, [{ id: '', name: 'Other' }])).toBe(
    'Tidy',
  );
});

it('steps corner quotes down inside corner quotes only', () => {
  expect(quotedIn('插件「」開的', '「片語」庫')).toBe('『片語』庫');
  expect(quotedIn('Opened by plugin “”', '「片語」庫')).toBe('「片語」庫');
});

const snippets: PluginActor = {
  id: pluginIdOf('prompt-snippets'),
  slug: 'prompt-snippets',
  name: 'Prompt Snippets',
};

function Named({ plugin }: { plugin: PluginActor }) {
  useKeepPluginNames();
  const nameOf = usePluginNames();
  return <p>{nameOf(plugin)}</p>;
}

it('follows the installed list, for rows and for words put together outside React', async () => {
  expect(pluginNameNow(snippets)).toBe('Prompt Snippets');
  const { unmount } = renderWithProviders(<Named plugin={snippets} />);
  expect(await screen.findByText('提示詞片語庫')).toBeInTheDocument();
  expect(pluginNameNow(snippets)).toBe('提示詞片語庫');
  expect(pluginNameNow({ id: 'gone', slug: 'gone', name: '' })).toBe('gone');
  unmount();
});
