import { type InputMessage, sendableText, type TextInputMessage, utf8Length } from './protocol';

export interface TextInputSink {
  input(event: InputMessage): void;
}

/** The field's layout width in desktop.css. */
const FIELD_WIDTH = 4096;
/** A line's height, for while Linux has not said where its caret is. */
const GUESSED_HEIGHT = 18;

/** Where a surface sits in the window, in logical pixels. */
export type SurfaceOrigin = (id: number) => { x: number; y: number } | null;

/**
 * The hidden text field the system's input method types into. It sits on Linux's caret, so
 * candidate windows open there; what is composed in it goes to Linux as preedit and commit
 * text, and it is emptied after each commit.
 *
 * Linux may give the caret's rectangle only after the first composition began, while macOS
 * asks where the caret is as the composition starts: until then the field sits where the
 * person last pressed, which is the text field they clicked. A rectangle that arrives during
 * a composition moves the field; WebKit answers caret queries from the live layout, so macOS
 * moves its candidate window when it next asks, at the next keystroke.
 */
export class TextInput {
  private caret: TextInputMessage | null = null;
  /** The last press in the window, in its logical pixels. */
  private pressed: { x: number; y: number } | null = null;
  private isComposing = false;
  private compositionText = '';
  /** When the composition last changed, on the page's clock. */
  private composedAt = 0;
  /** The preedit sent last, for as long as its composition goes on. */
  private sent: { text: string; from: number; to: number } | null = null;

  constructor(
    private readonly field: HTMLTextAreaElement,
    private readonly sink: TextInputSink,
    private readonly origin: SurfaceOrigin,
  ) {
    field.addEventListener('compositionstart', this.onCompositionStart);
    field.addEventListener('compositionupdate', this.onCompositionUpdate);
    field.addEventListener('compositionend', this.onCompositionEnd);
    field.addEventListener('input', this.onInput);
  }

  /** Whether Linux has a text field focused that takes composed text. */
  get isActive(): boolean {
    return this.caret !== null;
  }

  update(message: TextInputMessage): void {
    this.caret = message.active ? message : null;
    this.place();
  }

  /** A press in the window, in its logical pixels. */
  pressedAt(x: number, y: number): void {
    this.pressed = { x, y };
    if (this.caret && !hasRectangle(this.caret)) this.place();
  }

  /** Puts the field back on the caret after its surface moved. */
  place(): void {
    if (!this.caret) return;
    const rectangle = this.rectangle(this.caret);
    if (!rectangle) return;
    const { left, top, height } = rectangle;
    const style = this.field.style;
    // The stylesheet lays it out wide, so text never scrolls inside it; this squeezes it.
    style.transform = `translate(${left}px, ${top}px) scaleX(${1 / FIELD_WIDTH})`;
    style.height = `${height}px`;
    style.fontSize = `${height}px`;
    style.lineHeight = `${height}px`;
  }

  forget(id: number): void {
    if (this.caret?.id === id) this.caret = null;
  }

  /** The caret in the window: Linux's when it gave one, else a guess, never the corner. */
  private rectangle(caret: TextInputMessage): { left: number; top: number; height: number } | null {
    if (hasRectangle(caret)) {
      const origin = this.origin(caret.id);
      if (!origin) return null;
      return { left: origin.x + caret.x, top: origin.y + caret.y, height: caret.height };
    }
    const point = this.pressed ?? { x: window.innerWidth / 8, y: window.innerHeight / 3 };
    return { left: point.x, top: point.y - GUESSED_HEIGHT / 2, height: GUESSED_HEIGHT };
  }

  private readonly onCompositionStart = (): void => {
    this.isComposing = true;
    this.compositionText = '';
    this.sent = null;
  };

  private readonly onCompositionUpdate = (event: CompositionEvent): void => {
    this.compositionText = event.data ?? '';
    this.composedAt = event.timeStamp;
    this.sendPreedit(this.compositionText.length, this.compositionText.length);
  };

  private readonly onCompositionEnd = (event: CompositionEvent): void => {
    this.isComposing = false;
    const text = sendableText(event.data ?? '');
    const time = event.timeStamp;
    if (text) this.sink.input({ type: 'commit', text, time });
    this.sink.input({ type: 'preedit', text: '', cursor_begin: 0, cursor_end: 0, time });
    this.compositionText = '';
    this.sent = null;
    // Emptied after the engine has finished with the composition.
    setTimeout(() => {
      if (!this.isComposing) this.field.value = '';
    }, 0);
  };

  private readonly onInput = (event: Event): void => {
    const input = event as InputEvent;
    if (this.isComposing || input.isComposing) {
      // The caret inside the composition is known only once the field holds it. WebKit selects
      // the whole composition instead of showing the caret; that reads as a caret at its end.
      const start = this.field.value.length - this.compositionText.length;
      if (input.inputType !== 'insertCompositionText' || start < 0) return;
      const begin = this.field.selectionStart - start;
      const end = this.field.selectionEnd - start;
      const isWhole = begin <= 0 && end >= this.compositionText.length;
      const caret = this.compositionText.length;
      this.sendPreedit(isWhole ? caret : begin, isWhole ? caret : end);
      return;
    }
    if (input.inputType === 'insertText' || input.inputType === 'insertReplacementText') {
      const text = sendableText(input.data ?? this.field.value);
      if (text) this.sink.input({ type: 'commit', text, time: input.timeStamp });
    }
    this.field.value = '';
  };

  /**
   * Sends the composition with its caret or selection, `begin`..`end` in UTF-16 units. The
   * composition and then the field report every keystroke: they send it once if they agree.
   */
  private sendPreedit(begin: number, end: number): void {
    const text = sendableText(this.compositionText);
    // Linux takes offsets on character boundaries only, never inside a surrogate pair.
    const clamp = (at: number) => {
      const inside = Math.min(Math.max(0, at), text.length);
      const unit = text.charCodeAt(inside);
      return unit >= 0xdc00 && unit <= 0xdfff ? inside + 1 : inside;
    };
    const from = Math.min(clamp(begin), clamp(end));
    const to = Math.max(clamp(begin), clamp(end));
    const { sent } = this;
    if (sent?.text === text && sent.from === from && sent.to === to) return;
    this.sent = { text, from, to };
    this.sink.input({
      type: 'preedit',
      text,
      cursor_begin: utf8Length(text.slice(0, from)),
      cursor_end: utf8Length(text.slice(0, to)),
      time: this.composedAt,
    });
  }
}

/** Linux sends a caret of no height (all zeros) until it knows where the caret is. */
function hasRectangle(caret: TextInputMessage): boolean {
  return caret.height > 0;
}
