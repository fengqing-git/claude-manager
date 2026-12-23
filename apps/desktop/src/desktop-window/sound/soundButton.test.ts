import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { DesktopApp } from '@/ipc/types';
import type { PageLanguage, Platform, SoundMessage } from '../protocol';
import { SoundButton } from './soundButton';
import type { SoundWords } from './soundWords';

const WORDS: Record<PageLanguage, SoundWords> = {
  'zh-CN': { mute: '静音', unmute: '打开声音' },
  'zh-TW': { mute: '靜音', unmute: '打開聲音' },
  ja: { mute: 'ミュート', unmute: 'ミュートを解除' },
  en: { mute: 'Mute', unmute: 'Turn sound on' },
};

function setup(platform: Platform, app: DesktopApp = 'chrome') {
  const element = document.createElement('button');
  element.hidden = true;
  document.body.append(element);
  const press = vi.fn();
  const loadWords = vi.fn(async (language: PageLanguage) => WORDS[language]);
  const button = new SoundButton({ button: element, platform, app, press, loadWords });
  const quiet = { type: 'sound', audible: false, muted: false, language: 'en', platform } as const;
  const say = (message: Partial<SoundMessage> = {}) => button.show({ ...quiet, ...message });
  return { element, button, say, press, loadWords };
}

const settle = () => vi.advanceTimersByTimeAsync(0);

describe('SoundButton', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    document.body.replaceChildren();
  });

  it('says what it is and what it does in the person’s language', async () => {
    const { element, button, say, loadWords } = setup('macos');
    button.setTopInset(28);
    say({ language: 'zh-CN' });
    await settle();
    expect(element).toHaveAccessibleName('静音');
    expect(element.title).toBe('静音');
    expect(element).toHaveAttribute('aria-pressed', 'false');

    // Muted it is the same button, pressed; the hint says what a click does now.
    say({ language: 'zh-CN', muted: true });
    expect(element).toHaveAccessibleName('静音');
    expect(element.title).toBe('打开声音');
    expect(element).toHaveAttribute('aria-pressed', 'true');
    expect(loadWords).toHaveBeenCalledTimes(1);

    say({ language: 'ja', muted: true });
    await settle();
    expect(element.title).toBe('ミュートを解除');
  });

  it('asks for its words again when they did not load', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const { element, button, say, loadWords } = setup('macos');
    button.setTopInset(28);
    loadWords.mockRejectedValueOnce(new Error('gone'));
    say();
    await settle();
    expect(element).not.toHaveAttribute('aria-label');
    say({ audible: true });
    await settle();
    expect(element).toHaveAccessibleName('Mute');
  });

  it('is pressed without taking the keyboard from Linux', () => {
    const { element, button, say, press } = setup('macos');
    button.setTopInset(28);
    say();
    const down = new MouseEvent('mousedown', { bubbles: true, cancelable: true });
    element.dispatchEvent(down);
    expect(down.defaultPrevented).toBe(true);
    element.click();
    expect(press).toHaveBeenCalledTimes(1);
  });

  it('looks different when something sounds, when nothing does and when it is muted', () => {
    const { element, button, say } = setup('macos');
    button.setTopInset(28);
    say();
    expect(element.dataset.sound).toBe('none');
    say({ audible: true });
    expect(element.dataset.sound).toBe('on');
    say({ muted: true });
    expect(element.dataset.sound).toBe('off');
  });

  it('stands in the strip of Chrome’s window on macOS, and goes with it', () => {
    const { element, button, say } = setup('macos');
    button.setTopInset(28);
    expect(element.hidden).toBe(true);
    say();
    expect(element.hidden).toBe(false);
    button.setTopInset(0);
    expect(element.hidden).toBe(true);
    say({ audible: true });
    expect(element.hidden).toBe(true);
    button.setTopInset(28);
    expect(element.hidden).toBe(false);
  });

  it('comes to Claude’s window with the first sound, and stays', () => {
    const { element, button, say } = setup('macos', 'claude');
    button.setTopInset(28);
    say();
    expect(element.hidden).toBe(true);
    say({ audible: true });
    say();
    vi.advanceTimersByTime(60_000);
    expect(element.hidden).toBe(false);
  });

  it('is in Claude’s window while it is muted, so it can be heard again', () => {
    const { element, button, say } = setup('macos', 'claude');
    button.setTopInset(28);
    say({ muted: true });
    expect(element.hidden).toBe(false);
  });

  it('is there on Windows only for sound, a moment longer, and while muted', () => {
    const { element, say } = setup('windows');
    say();
    expect(element.hidden).toBe(true);
    say({ audible: true });
    expect(element.hidden).toBe(false);
    say();
    vi.advanceTimersByTime(2_000);
    expect(element.hidden).toBe(false);
    vi.advanceTimersByTime(1_000);
    expect(element.hidden).toBe(true);
    say({ muted: true });
    vi.advanceTimersByTime(60_000);
    expect(element.hidden).toBe(false);
    // Turned on again, before the first sound comes.
    say();
    expect(element.hidden).toBe(false);
  });

  it('does not go from under the pointer on Windows', () => {
    const { element, say } = setup('windows');
    const matches = vi.spyOn(element, 'matches').mockReturnValue(true);
    say({ audible: true });
    say();
    vi.advanceTimersByTime(10_000);
    expect(element.hidden).toBe(false);
    matches.mockReturnValue(false);
    vi.advanceTimersByTime(3_000);
    expect(element.hidden).toBe(true);
  });

  it('never covers what Linux shows in full screen on Windows', () => {
    const { element, button, say } = setup('windows');
    say({ audible: true });
    expect(element.hidden).toBe(false);
    button.setFullscreen(true);
    expect(element.hidden).toBe(true);
    say({ muted: true });
    expect(element.hidden).toBe(true);
    button.setFullscreen(false);
    expect(element.hidden).toBe(false);
  });

  it('is there in a window that covers the whole screen without being in full screen', () => {
    vi.stubGlobal('screen', { width: window.innerWidth, height: window.innerHeight });
    const { element, say } = setup('windows');
    say({ audible: true });
    window.dispatchEvent(new Event('resize'));
    expect(element.hidden).toBe(false);
  });
});
