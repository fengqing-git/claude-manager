import {
  type DesktopWindow,
  type DesktopWindowOptions,
  startDesktopWindow,
} from '../desktopWindow';
import type { PageLanguage, Platform } from '../protocol';
import type { RendererKind } from '../renderer';
import { type CheckResult, runPixelCheck } from './check';
import { HarnessHost } from './harnessHost';
import { measure, type PerfCase } from './perf';

// `desktop.html?harness` in a browser during development: the page against a made-up stream.
//   &platform=windows|macos   which shell to pretend to be (default: this computer's)
//   &renderer=webgl|2d        force a fallback renderer
//   &inset=28                 the title strip above the surfaces that macOS windows get
//   &corners=12               transparent rounded top corners on the toplevel
//   &caret=late               the caret's rectangle only after the first preedit, as Linux does
//   &perf                     time decoding and uploading a full frame and small damage
//   &check                    draw known pixels and read them back
//   &quiet                    no log panel
//   &picker[=multiple]        Claude asks for a folder (or several) once the window is up;
//                             F8 in the window, or the buttons at the top, ask again
//   &session[=away]           someone else operates this computer (and lost the connection)
//   &linked[=name]            in a linked window: the computer of Ada, or of that name
//   &fullscreen               as in full screen: no strip but for the app's bar
//   &app=chrome               the account's Google Chrome instead of Claude Desktop
//   &sound=on|none|off        the mute button while something sounds, nothing does, it is muted
//   &tone                     a faint tone, to hear and to mute
//   &lang=zh-TW|zh-CN|ja|en   the language of the picker and the bar (default zh-TW)

export interface HarnessReport {
  renderer: RendererKind;
  devicePixelRatio: number;
  perf?: PerfCase[];
  check?: CheckResult[];
  error?: string;
}

declare global {
  interface Window {
    __desktopHarness?: { host: HarnessHost; desktop?: DesktopWindow; report?: HarnessReport };
  }
}

export async function startHarness(
  elements: Pick<DesktopWindowOptions, 'canvas' | 'field' | 'titleBar' | 'session' | 'mute'>,
): Promise<void> {
  const { canvas, titleBar } = elements;
  const params = new URLSearchParams(window.location.search);
  const platform: Platform =
    params.get('platform') === 'windows' ||
    (!params.has('platform') && /Windows/.test(navigator.userAgent))
      ? 'windows'
      : 'macos';
  const isChecking = params.has('check') || params.has('perf');
  const number = (name: string) =>
    Math.min(256, Math.max(0, Math.round(Number(params.get(name)) || 0)));
  const language = params.get('lang');
  const host = new HarnessHost(platform, {
    stream: !isChecking,
    topInset: number('inset'),
    cornerRadius: number('corners'),
    isCaretLate: params.get('caret') === 'late',
    language: isPageLanguage(language) ? language : undefined,
    isFullscreen: params.has('fullscreen'),
    app: params.get('app') === 'chrome' ? 'chrome' : 'claude',
  });
  window.__desktopHarness = { host };
  const panel = params.has('quiet') ? null : createPanel();
  host.onLog = () => panel && render(panel, host, window.__desktopHarness?.report);

  const prefer = params.get('renderer');
  const desktop = await startDesktopWindow({
    ...elements,
    host,
    prefer: prefer === 'webgl' || prefer === '2d' ? prefer : undefined,
  });
  window.__desktopHarness.desktop = desktop;
  if (params.has('linked')) host.showLinked(params.get('linked') || 'Ada');
  const sound = params.get('sound');
  if (sound) host.sound.show(sound === 'on', sound === 'off');
  if (params.has('tone')) host.sound.startTone();
  const report: HarnessReport = {
    renderer: desktop.renderer.kind,
    devicePixelRatio: window.devicePixelRatio,
  };
  try {
    if (params.has('check')) report.check = runPixelCheck(desktop, canvas);
    if (params.has('perf')) report.perf = measure(desktop.renderer, canvas);
  } catch (error) {
    report.error = String(error);
  }
  window.__desktopHarness.report = report;
  if (panel) setInterval(() => render(panel, host, report), 500);
  if (!isChecking) {
    addPickerButtons(host, titleBar);
    if (params.has('picker'))
      setTimeout(() => host.openPicker(params.get('picker') === 'multiple'), 400);
    if (params.has('session'))
      setTimeout(() => host.startSession(params.get('session') !== 'away'), 400);
  }
}

function isPageLanguage(value: string | null): value is PageLanguage {
  return value === 'zh-TW' || value === 'zh-CN' || value === 'ja' || value === 'en';
}

/** Two small buttons in the corner, standing in for Claude's "Open folder…". */
function addPickerButtons(host: HarnessHost, titleBar?: HTMLElement): void {
  const bar = document.createElement('div');
  Object.assign(bar.style, {
    position: 'fixed',
    left: '84px',
    top: titleBar && !titleBar.hidden ? '2px' : '6px',
    display: 'flex',
    gap: '6px',
    zIndex: '2',
  });
  for (const [label, multiple] of [
    ['Folder…', false],
    ['Folders…', true],
  ] as const) {
    const button = document.createElement('button');
    button.type = 'button';
    button.textContent = label;
    Object.assign(button.style, {
      font: '11px/1 ui-monospace, monospace',
      padding: '5px 8px',
      border: '0',
      borderRadius: '6px',
      color: '#e8e8e8',
      background: 'rgb(20 20 20 / 0.6)',
    });
    button.addEventListener('click', () => host.openPicker(multiple));
    bar.append(button);
  }
  document.body.append(bar);
}

function createPanel(): HTMLPreElement {
  const panel = document.createElement('pre');
  Object.assign(panel.style, {
    position: 'fixed',
    right: '8px',
    bottom: '8px',
    maxWidth: '46vw',
    maxHeight: '45vh',
    overflow: 'hidden',
    margin: '0',
    padding: '8px 10px',
    font: '11px/1.4 ui-monospace, monospace',
    color: '#e8e8e8',
    background: 'rgb(20 20 20 / 0.78)',
    borderRadius: '8px',
    pointerEvents: 'none',
    whiteSpace: 'pre-wrap',
    zIndex: '2',
  });
  document.body.append(panel);
  return panel;
}

function render(panel: HTMLPreElement, host: HarnessHost, report: HarnessReport | undefined): void {
  const lines = [
    `renderer ${report?.renderer ?? '…'}  dpr ${window.devicePixelRatio}`,
    `frames sent ${host.stats.framesSent}  acknowledged ${host.stats.framesAcknowledged}`,
    `desktop_input calls ${host.stats.inputCalls}  events ${host.stats.inputEvents}`,
  ];
  for (const result of report?.perf ?? []) {
    lines.push(
      `${result.name}: decode ${result.decodeMs} ms, upload ${result.uploadMs} ms (GPU done ${result.uploadFinishedMs}), whole frame ${result.receiveMs} ms, ${result.compressedBytes} B`,
    );
  }
  for (const result of report?.check ?? []) {
    lines.push(
      `${result.ok ? 'ok  ' : 'FAIL'} ${result.name} ${result.ok ? '' : `${result.actual} ≠ ${result.expected}`}`,
    );
  }
  if (report?.error) lines.push(`error ${report.error}`);
  lines.push('', ...host.log.slice(-10).map((entry) => `${entry.at}  ${entry.what}`));
  panel.textContent = lines.join('\n');
}
