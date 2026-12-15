import * as httpModule from "claude-manager:plugin/http@1.0.0";
import * as notifyModule from "claude-manager:plugin/notify@1.0.0";
import * as storageModule from "claude-manager:plugin/storage@1.0.0";
import * as uiModule from "claude-manager:plugin/ui@1.0.0";
import { wrap } from "./call";

/** System notifications. Needs `notify`: a title of up to 100 characters, a body of up to 1000, 10 a minute. */
export const notify = wrap(notifyModule);

/**
 * The plugin's own data, kept by the app and removed with the plugin; it needs no permission.
 * Values: keys of 1–512 bytes, values of up to 1 MiB. Files: paths of up to 8 parts of letters,
 * digits, `.`, `_` and `-`, up to 10 MiB each.
 */
export const storage = wrap(storageModule);

/**
 * Requests to the sites the manifest declares under `network`; needs `network`. Only `https`, and
 * certificates are always checked. A redirect to a site the manifest does not declare is not
 * followed: the 3xx answer comes back as it is. Any answer of the server is a response, whatever
 * its status; an error means there was none. Cookies are not kept.
 */
export const http = wrap(httpModule);

const pages = wrap(uiModule);

/** The plugin's pages. Needs `ui`. */
export const ui = {
  ...pages,
  /** Sends `message` to a page as JSON. It is lost when the page is not open. */
  post(page: string, message: unknown): Promise<void> {
    return pages.postMessage(page, JSON.stringify(message));
  },
};
