/**
 * The key event a person makes by pressing `chord` (`⇧⌘F`, `Ctrl+Shift+F`) on a US keyboard.
 * Written apart from the app's own parser, so a test can tell a label from what it binds.
 */
export function pressChord(chord: string, patch: Partial<KeyboardEvent> = {}) {
  const event = {
    type: 'keydown',
    key: '',
    code: '',
    metaKey: false,
    ctrlKey: false,
    altKey: false,
    shiftKey: false,
    isComposing: false,
  };
  let rest = chord;
  const symbols: Record<string, 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'> = {
    '⌘': 'metaKey',
    '⌃': 'ctrlKey',
    '⌥': 'altKey',
    '⇧': 'shiftKey',
  };
  for (let symbol = symbols[rest.charAt(0)]; symbol && rest.length > 1; ) {
    event[symbol] = true;
    rest = rest.slice(1);
    symbol = symbols[rest.charAt(0)];
  }
  for (const [name, modifier] of [
    ['Ctrl+', 'ctrlKey'],
    ['Alt+', 'altKey'],
    ['Shift+', 'shiftKey'],
  ] as const) {
    if (rest.startsWith(name) && rest.length > name.length) {
      event[modifier] = true;
      rest = rest.slice(name.length);
    }
  }
  Object.assign(event, keyOf(rest, event.shiftKey));
  return { ...event, ...patch };
}

const NAMED: Record<string, string> = {
  '←': 'ArrowLeft',
  '→': 'ArrowRight',
  '↑': 'ArrowUp',
  '↓': 'ArrowDown',
  '⌫': 'Backspace',
  '⌦': 'Delete',
  '↩': 'Enter',
  Esc: 'Escape',
};

const PUNCTUATION: Record<string, [code: string, key: string, shifted: string]> = {
  ',': ['Comma', ',', '<'],
  '.': ['Period', '.', '>'],
  '[': ['BracketLeft', '[', '{'],
  ']': ['BracketRight', ']', '}'],
  '`': ['Backquote', '`', '~'],
  '+': ['Equal', '=', '+'],
  '=': ['Equal', '=', '+'],
  '−': ['Minus', '-', '_'],
  '-': ['Minus', '-', '_'],
};

function keyOf(name: string, shift: boolean): { key: string; code: string } {
  if (/^[A-Z]$/.test(name)) return { key: shift ? name : name.toLowerCase(), code: `Key${name}` };
  if (/^[0-9]$/.test(name)) return { key: name, code: `Digit${name}` };
  const punctuation = PUNCTUATION[name];
  if (punctuation) {
    const [code, plain, shifted] = punctuation;
    return { key: shift ? shifted : plain, code };
  }
  const named = NAMED[name] ?? name;
  return { key: named, code: named };
}
