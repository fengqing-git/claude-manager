import { webUrl } from '../toolDetail';

/** The address only when it is a web page someone may open: http or https, nothing else. */
export function openableUrl(url: string): string | null {
  if (webUrl(url) === null) return null;
  try {
    const { protocol } = new URL(url);
    return protocol === 'http:' || protocol === 'https:' ? url : null;
  } catch {
    return null;
  }
}

/** `docs.example.com` out of a page's address; the address itself when it has no host. */
export function hostOf(url: string): string {
  try {
    return new URL(url).host || url;
  } catch {
    return url;
  }
}
