import styles from './desktop.module.css';

/** Development only: something like a screen behind the cards, to judge them by. */
export function paintDesktop(): void {
  const desktop = document.createElement('div');
  desktop.className = styles.desktop ?? '';
  desktop.setAttribute('aria-hidden', 'true');
  const pane = document.createElement('div');
  pane.className = styles.window ?? '';
  for (const width of [38, 86, 74, 92, 61, 80, 45, 88, 70, 52, 83, 66]) {
    const line = document.createElement('i');
    line.style.width = `${width}%`;
    pane.append(line);
  }
  desktop.append(pane);
  document.body.prepend(desktop);
}
