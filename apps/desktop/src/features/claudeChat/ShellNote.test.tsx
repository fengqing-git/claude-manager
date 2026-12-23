import { screen } from '@testing-library/react';
import { beforeEach, describe, expect, it } from 'vitest';
import { renderWithProviders } from '@/test/renderWithProviders';
import { useChatStore } from './chatStore';
import { actAsViewer, showChat } from './chatTestKit';
import { ShellNote } from './ShellNote';

const TAB = 'shell-note';

describe('ShellNote', () => {
  beforeEach(() => {
    actAsViewer();
    showChat(TAB);
  });

  it.each(['!git status', '！git status'])(
    'says that %s is not run from the box, and opens the terminal, where it is',
    async (text) => {
      const { user } = renderWithProviders(<ShellNote tabId={TAB} text={text} />);
      expect(await screen.findByRole('status')).toHaveTextContent('這裡不會執行 ! 指令');
      await user.click(screen.getByRole('button', { name: '開啟終端機' }));
      expect(useChatStore.getState().chats[TAB]?.pane).toBe('terminal');
    },
  );

  it.each(['', '!', '! ', '!!', '！', '！！', 'Fix it!', 'run !ls'])(
    'says nothing of %j',
    (text) => {
      renderWithProviders(<ShellNote tabId={TAB} text={text} />);
      expect(screen.queryByRole('status')).toBeNull();
    },
  );
});
