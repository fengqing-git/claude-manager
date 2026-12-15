import { pluginIcon } from '../pluginIcons';
import { iconSvg } from './images';
import { sampleBySlug } from './model';

/**
 * A sample plugin's icon as a `data:` URL, the same in the store and on the installed list: the
 * installed list's drawing when it has one, else the store's own.
 */
export function sampleIcon(slug: string): string | null {
  const drawn = pluginIcon(slug);
  if (drawn) return drawn;
  const [hue, glyph, light] = sampleBySlug(slug)?.look ?? ['blue', null];
  return glyph ? iconSvg(hue, glyph, light === 'light') : null;
}
