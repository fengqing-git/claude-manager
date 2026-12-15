/** Whether the stylesheet's rule for exactly `selector` cuts off what overflows its box. */
export function clips(css: string, selector: string): boolean {
  const text = css.replace(/\/\*[\s\S]*?\*\//g, '');
  return [...text.matchAll(/([^{}]*)\{([^{}]*)\}/g)].some(
    ([, found = '', body = '']) =>
      found.trim() === selector &&
      body.split(';').some((declaration) => declaration.trim() === 'overflow: hidden'),
  );
}
