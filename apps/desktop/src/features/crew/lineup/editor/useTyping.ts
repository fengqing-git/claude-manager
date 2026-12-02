import { useRef } from 'react';

/**
 * Words kept as they are typed, but not while an input method still composes them: 「qian」 on its
 * way to 「前」 is nobody's name.
 */
export function useTyping(keep: (text: string) => void) {
  const isComposing = useRef(false);
  return {
    typed: (text: string) => {
      if (!isComposing.current) keep(text);
    },
    composition: {
      onCompositionStart: () => {
        isComposing.current = true;
      },
      onCompositionEnd: (event: { target: EventTarget }) => {
        isComposing.current = false;
        keep((event.target as HTMLInputElement | HTMLTextAreaElement).value);
      },
    },
  };
}
