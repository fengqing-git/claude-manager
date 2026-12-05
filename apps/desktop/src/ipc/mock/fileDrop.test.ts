import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { planDrop } from '@/features/claudeChat/mention/fileDrop';
import type { FileDropEvent } from '../client';
import { HOVER_MS } from './fileDrop';
import { HOME } from './fixtures';
import { createMockConnection, type MockConnection } from './index';

let connection: MockConnection;

beforeEach(() => {
  vi.useFakeTimers();
  connection = createMockConnection({ live: false, latency: 0 });
});

afterEach(() => {
  connection.dispose();
  vi.useRealTimers();
});

/** A drag event as a browser fires it on the window, with what it carries and where. */
function drag(
  type: string,
  carries: { types: string[]; files?: File[] },
  at?: { x: number; y: number },
): Event {
  const dragged = new Event(type, { bubbles: true, cancelable: true });
  Object.defineProperty(dragged, 'dataTransfer', {
    value: { types: carries.types, files: carries.files ?? [] },
  });
  if (at) Object.defineProperties(dragged, { clientX: { value: at.x }, clientY: { value: at.y } });
  window.dispatchEvent(dragged);
  return dragged;
}

function listen(): FileDropEvent[] {
  const heard: FileDropEvent[] = [];
  connection.host.onFileDrop((dropped) => heard.push(dropped));
  return heard;
}

describe('the mock host’s file drops', () => {
  it('hands over files dropped on the window without a path, once per window entry', () => {
    const heard = listen();
    const files = { types: ['Files'], files: [new File(['x'], 'shot.png', { type: 'image/png' })] };
    expect(drag('dragenter', files).defaultPrevented).toBe(true);
    drag('dragenter', files);
    drag('dragleave', files);
    expect(drag('dragover', files).defaultPrevented).toBe(true);
    expect(heard).toEqual([{ phase: 'enter' }]);

    const dropped = drag('drop', files);
    expect(dropped.defaultPrevented).toBe(true);
    expect(heard).toEqual([
      { phase: 'enter' },
      { phase: 'drop', files: [{ path: null, file: files.files[0], name: 'shot.png' }] },
    ]);

    drag('dragenter', files);
    drag('dragleave', files);
    expect(heard.slice(2)).toEqual([{ phase: 'enter' }, { phase: 'leave' }]);
  });

  it('says where the pointer is, once per move, as the desktop shell does', () => {
    const heard = listen();
    const files = { types: ['Files'], files: [new File(['x'], 'cat.png', { type: 'image/png' })] };
    drag('dragenter', files, { x: 10, y: 20 });
    drag('dragover', files, { x: 10, y: 20 });
    drag('dragover', files, { x: 40, y: 22 });
    drag('dragover', files, { x: 40, y: 22 });
    drag('drop', files, { x: 41, y: 23 });
    expect(heard).toEqual([
      { phase: 'enter', position: { x: 10, y: 20 } },
      { phase: 'over', position: { x: 40, y: 22 } },
      {
        phase: 'drop',
        files: [{ path: null, file: files.files[0], name: 'cat.png' }],
        position: { x: 41, y: 23 },
      },
    ]);
  });

  it('leaves a drag of anything but files to the page', () => {
    const heard = listen();
    const text = { types: ['text/plain'] };
    expect(drag('dragenter', text).defaultPrevented).toBe(false);
    expect(drag('dragover', text).defaultPrevented).toBe(false);
    expect(drag('drop', text).defaultPrevented).toBe(false);
    expect(heard).toEqual([]);
  });

  it('plays a drop for whoever listens: it hovers first, then lands', async () => {
    const heard = listen();
    const files = [{ path: `${HOME}/Desktop/notes.txt`, file: null, name: 'notes.txt' }];
    connection.host.simulateFileDrop(files);
    expect(heard).toEqual([{ phase: 'enter' }]);
    await vi.advanceTimersByTimeAsync(HOVER_MS);
    expect(heard).toEqual([{ phase: 'enter' }, { phase: 'drop', files }]);
  });

  it('keeps a drop played with nothing listening for the next message box that shows', async () => {
    connection.scenarios.dropFiles('shared');
    await vi.advanceTimersByTimeAsync(5000);
    const heard = listen();
    await vi.advanceTimersByTimeAsync(HOVER_MS);
    expect(heard).toEqual([{ phase: 'enter' }]);
    await vi.advanceTimersByTimeAsync(HOVER_MS);
    expect(heard[1]).toEqual({
      phase: 'drop',
      files: [{ path: `${HOME}/Developer/app/src/auth.rs`, file: null, name: 'auth.rs' }],
    });
    const later = listen();
    await vi.advanceTimersByTimeAsync(5000);
    expect(later).toEqual([]);
  });

  it('drops a file from a shared folder, one from elsewhere and a picture from elsewhere', async () => {
    const plans = [];
    for (const kind of ['shared', 'outside', 'image'] as const) {
      const heard = listen();
      connection.scenarios.dropFiles(kind);
      await vi.advanceTimersByTimeAsync(HOVER_MS);
      const drop = heard.find((dropped) => dropped.phase === 'drop');
      if (drop?.phase !== 'drop') throw new Error(`no drop for ${kind}`);
      plans.push(
        planDrop(drop.files, {
          sharedFolders: [`${HOME}/Developer/app`],
          folder: `${HOME}/Developer/app`,
        }),
      );
    }
    const read = (path: string, name: string, mention: string | null = null) => ({
      name,
      path,
      mention,
      isUnsafeName: false,
    });
    expect(plans.map((plan) => plan.attach)).toEqual([
      [read(`${HOME}/Developer/app/src/auth.rs`, 'auth.rs', 'src/auth.rs')],
      [read(`${HOME}/Desktop/notes.txt`, 'notes.txt')],
      [read(`${HOME}/Desktop/shot.png`, 'shot.png')],
    ]);
  });

  it('reads what its drops name, a picture as one, and nothing else', async () => {
    const picture = await connection.host.readDroppedFile(`${HOME}/Desktop/shot.png`);
    expect([...new Uint8Array(await picture.slice(0, 4).arrayBuffer())]).toEqual([
      0x89, 0x50, 0x4e, 0x47,
    ]);
    const notes = await connection.host.readDroppedFile(`${HOME}/Desktop/notes.txt`);
    expect(notes.size).toBeGreaterThan(0);
    await expect(connection.host.readDroppedFile('/etc/passwd')).rejects.toMatchObject({
      code: 'not_found',
    });
  });
});
