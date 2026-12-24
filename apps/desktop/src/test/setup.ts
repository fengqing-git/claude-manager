import '@testing-library/jest-dom/vitest';
import '@/i18n/types';
import { cleanup, configure } from '@testing-library/react';
import { afterEach } from 'vitest';

// A busy computer can take seconds to get there; a test that passes waits no longer for this.
configure({ asyncUtilTimeout: 10_000 });

afterEach(() => {
  cleanup();
  localStorage.clear();
  delete window.__cmWindowShown;
});

// jsdom lacks these browser APIs; the app only needs them to exist.
if (!window.matchMedia) {
  window.matchMedia = (query: string) =>
    ({
      matches: false,
      media: query,
      onchange: null,
      addEventListener: () => {},
      removeEventListener: () => {},
      addListener: () => {},
      removeListener: () => {},
      dispatchEvent: () => false,
    }) as MediaQueryList;
}

if (!('ResizeObserver' in window)) {
  class ResizeObserverStub {
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  Object.assign(window, { ResizeObserver: ResizeObserverStub });
}

Element.prototype.scrollIntoView ??= () => {};
Element.prototype.setPointerCapture ??= () => {};
Element.prototype.releasePointerCapture ??= () => {};
Element.prototype.hasPointerCapture ??= () => false;
// Nothing animates here; react-aria's gliding selections ask what is running before they move.
Element.prototype.getAnimations ??= () => [];
window.scrollTo = () => {};
HTMLCanvasElement.prototype.getContext = (() =>
  null) as typeof HTMLCanvasElement.prototype.getContext;
