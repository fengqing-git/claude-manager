import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { PendingImage } from './composerFiles';
import { sendMessage } from './composerSend';

const mocks = vi.hoisted(() => ({
  inputTerminal: vi.fn(),
  readTerminalTail: vi.fn(() => ''),
  noteHandover: vi.fn(),
  fillPrompt: vi.fn(async () => 'unavailable' as string),
  uploadImage: vi.fn(async () => '/cache/image.png' as string | null),
  notify: vi.fn(),
  addSentImages: vi.fn(),
  setTerminalMenu: vi.fn(),
}));

vi.mock('@/features/terminal/terminalRegistry', () => ({
  inputTerminal: mocks.inputTerminal,
  readTerminalTail: mocks.readTerminalTail,
}));
vi.mock('./bridgeSession', () => ({
  fillPrompt: mocks.fillPrompt,
  uploadImage: mocks.uploadImage,
  noteHandover: mocks.noteHandover,
  showChatPane: vi.fn(),
  stopTurn: vi.fn(),
}));
vi.mock('./modelDialog', () => ({ dialogClosed: () => Promise.resolve() }));
vi.mock('./chatStore', () => ({
  useChatStore: {
    getState: () => ({
      notify: mocks.notify,
      addSentImages: mocks.addSentImages,
      setTerminalMenu: mocks.setTerminalMenu,
      chats: {},
    }),
  },
}));

const image: PendingImage = {
  id: 'i',
  ext: 'png',
  file: new File(['x'], 'x.png', { type: 'image/png' }),
  preview: 'blob:x',
};

const pasted = () => mocks.inputTerminal.mock.calls.map(([, text]) => text as string);

describe('sendMessage', () => {
  beforeEach(() => {
    for (const mock of Object.values(mocks)) mock.mockClear();
    mocks.readTerminalTail.mockReturnValue('');
    mocks.uploadImage.mockResolvedValue('/cache/image.png');
    mocks.fillPrompt.mockResolvedValue('unavailable');
  });

  it('enters plain words in the terminal’s box as a person would: filled, then Enter', async () => {
    mocks.fillPrompt.mockResolvedValue('filled');
    expect(await sendMessage('tab', 'hello', [])).toBe(true);
    expect(mocks.fillPrompt).toHaveBeenCalledWith('tab', 'hello ', 'replace');
    expect(pasted()).toEqual(['\r']);
    expect(mocks.noteHandover).toHaveBeenCalledWith('tab');
    expect(mocks.notify).not.toHaveBeenCalled();
  });

  it('pastes plain words only when the plugin cannot fill the box', async () => {
    expect(await sendMessage('tab', 'hello\nworld', [])).toBe(true);
    expect(pasted()).toEqual(['\u001b[200~hello\nworld\u001b[201~', '\r']);
    expect(mocks.noteHandover).toHaveBeenCalledWith('tab');
  });

  it.each(['dialog', 'draft'])(
    'keeps plain words and says so when the box answers %s',
    async (outcome) => {
      mocks.fillPrompt.mockResolvedValue(outcome);
      expect(await sendMessage('tab', 'hello', [])).toBe(false);
      expect(mocks.inputTerminal).not.toHaveBeenCalled();
      expect(mocks.notify).toHaveBeenCalledWith('tab', 'submit_blocked', outcome);
      expect(mocks.noteHandover).not.toHaveBeenCalled();
    },
  );

  it.each([
    ['!rm -rf build', ' !rm -rf build '],
    ['# keep answers short', ' # keep answers short '],
    ['#1 is the bug', ' #1 is the bug '],
  ])('fills %j with a space before it, so the box stays a prompt', async (text, box) => {
    mocks.fillPrompt.mockResolvedValue('filled');
    expect(await sendMessage('tab', text, [])).toBe(true);
    expect(mocks.fillPrompt).toHaveBeenCalledWith('tab', box, 'replace');
  });

  it('pastes a space before a leading `!` too, where the plugin cannot fill', async () => {
    expect(await sendMessage('tab', '!ls', [])).toBe(true);
    // A control character the paste drops does not hide the `!` behind it.
    expect(await sendMessage('tab', '\u0007#note', [])).toBe(true);
    expect(pasted()).toEqual([
      '\u001b[200~ !ls\u001b[201~',
      '\r',
      '\u001b[200~ #note\u001b[201~',
      '\r',
    ]);
  });

  it('leaves a `!` or `#` that does not open the box as written', async () => {
    mocks.fillPrompt.mockResolvedValue('filled');
    expect(await sendMessage('tab', 'fix #12 now!', [])).toBe(true);
    expect(mocks.fillPrompt).toHaveBeenCalledWith('tab', 'fix #12 now! ', 'replace');
  });

  it('types a slash command into the terminal, safely bracketed', async () => {
    expect(await sendMessage('tab', '/compact', [])).toBe(true);
    expect(pasted()).toEqual(['\u001b[200~/compact\u001b[201~', '\r']);
    expect(mocks.fillPrompt).not.toHaveBeenCalled();
    // A command starts no turn of its own to wait for.
    expect(mocks.noteHandover).not.toHaveBeenCalled();
  });

  it('pastes the image path, waits for the CLI to attach it, then pastes the words where the plugin cannot fill', async () => {
    mocks.readTerminalTail.mockReturnValue('> [Image #1]');
    expect(await sendMessage('tab', 'what is this', [image])).toBe(true);
    expect(pasted()).toEqual([
      '\u001b[200~/cache/image.png\u001b[201~',
      '\u001b[200~ what is this\u001b[201~',
      '\r',
    ]);
    expect(mocks.addSentImages).toHaveBeenCalledWith('tab', ['blob:x']);
    expect(mocks.noteHandover).toHaveBeenCalledWith('tab');
  });

  it('keeps the message and says so when the image cannot be saved', async () => {
    mocks.uploadImage.mockResolvedValue(null);
    expect(await sendMessage('tab', 'x', [image])).toBe(false);
    expect(mocks.notify).toHaveBeenCalledWith('tab', 'image_failed', '');
    expect(mocks.inputTerminal).not.toHaveBeenCalled();
  });

  it('never presses Enter when the CLI did not attach the image', async () => {
    vi.useFakeTimers();
    try {
      const sent = sendMessage('tab', 'x', [image]);
      await vi.advanceTimersByTimeAsync(5000);
      expect(await sent).toBe(false);
    } finally {
      vi.useRealTimers();
    }
    expect(pasted()).toEqual(['\u001b[200~/cache/image.png\u001b[201~']);
    expect(mocks.notify).toHaveBeenCalledWith('tab', 'image_failed', '');
  });
});

describe('sending a message that mentions a file', () => {
  beforeEach(() => {
    for (const mock of Object.values(mocks)) mock.mockClear();
    mocks.readTerminalTail.mockReturnValue('> [Image #1]');
    mocks.uploadImage.mockResolvedValue('/cache/image.png');
  });

  it('has the plugin fill the terminal’s box with it and one space, then presses Enter', async () => {
    mocks.fillPrompt.mockResolvedValue('filled');
    expect(await sendMessage('tab', 'read @src/auth.rs', [])).toBe(true);
    expect(mocks.fillPrompt).toHaveBeenCalledWith('tab', 'read @src/auth.rs ', 'replace');
    expect(pasted()).toEqual(['\r']);
    expect(mocks.noteHandover).toHaveBeenCalledWith('tab');
  });

  it.each(['dialog', 'draft'])('keeps it and says so when the box answers %s', async (outcome) => {
    mocks.fillPrompt.mockResolvedValue(outcome);
    expect(await sendMessage('tab', '@README.md', [])).toBe(false);
    expect(mocks.inputTerminal).not.toHaveBeenCalled();
    expect(mocks.notify).toHaveBeenCalledWith('tab', 'submit_blocked', outcome);
    expect(mocks.noteHandover).not.toHaveBeenCalled();
  });

  it('pastes it only when the plugin cannot fill the box', async () => {
    mocks.fillPrompt.mockResolvedValue('unavailable');
    expect(await sendMessage('tab', 'read @src/auth.rs', [])).toBe(true);
    expect(pasted()).toEqual(['\u001b[200~read @src/auth.rs \u001b[201~', '\r']);
    expect(mocks.notify).not.toHaveBeenCalled();
  });

  it('fills the words in after the photos, between two spaces', async () => {
    mocks.fillPrompt.mockResolvedValue('filled');
    expect(await sendMessage('tab', 'what is this', [image])).toBe(true);
    expect(pasted()).toEqual(['\u001b[200~/cache/image.png\u001b[201~', '\r']);
    expect(mocks.fillPrompt).toHaveBeenCalledWith('tab', ' what is this ', 'append');
    expect(mocks.addSentImages).toHaveBeenCalledWith('tab', ['blob:x']);
  });

  it('never presses Enter when the box would not take the words after the photos', async () => {
    mocks.fillPrompt.mockResolvedValue('dialog');
    expect(await sendMessage('tab', 'what is this', [image])).toBe(false);
    expect(pasted()).toEqual(['\u001b[200~/cache/image.png\u001b[201~']);
    expect(mocks.addSentImages).not.toHaveBeenCalled();
  });

  it('takes an `@` inside a word for no mention: pasted without the space after it', async () => {
    mocks.fillPrompt.mockResolvedValue('unavailable');
    expect(await sendMessage('tab', 'mail me@example.com', [])).toBe(true);
    expect(mocks.fillPrompt).toHaveBeenCalledWith('tab', 'mail me@example.com ', 'replace');
    expect(pasted()).toEqual(['\u001b[200~mail me@example.com\u001b[201~', '\r']);
  });

  it('fills a leading `!` after the photos as written: the photos open the box', async () => {
    mocks.fillPrompt.mockResolvedValue('filled');
    expect(await sendMessage('tab', '!ls', [image])).toBe(true);
    expect(mocks.fillPrompt).toHaveBeenCalledWith('tab', ' !ls ', 'append');
  });
});
