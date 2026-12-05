// The files a chat tab's messages name in the preview: `chat.addFile` takes one whole or in
// parts, and answers where the account's Linux would have it.
import type { AddChatFile, ChatFileAdded } from '@/gen/proto';
import { apiError, DaemonError } from '../../errors';
import { decoded } from './tabImages';

interface Upload {
  name: string;
  /** The decoded bytes so far. */
  received: number;
  total: number;
}

/** About what the daemon makes of a name: one that stays itself after `@`. */
function safeName(name: string): string {
  return name.replace(/[^\p{L}\p{M}\p{N}._-]/gu, '_').replace(/^\.+|\.+$/g, '') || 'file';
}

export class TabFiles {
  private readonly uploads = new Map<string, Upload>();

  add({ name, data, upload, offset, total }: AddChatFile): ChatFileAdded {
    const length = decoded(data).length;
    const earlier = upload ? this.uploads.get(upload) : undefined;
    if (upload && !earlier) throw new DaemonError(apiError('not_found', 'no such upload'));
    const received = earlier?.received ?? 0;
    if ((offset ?? 0) !== received) {
      throw new DaemonError(apiError('invalid_request', 'not the next part'));
    }
    const file = earlier ?? { name, received: 0, total: total ?? length };
    file.received += length;
    const id = upload ?? crypto.randomUUID().replaceAll('-', '');
    if (file.received < file.total) {
      this.uploads.set(id, file);
      return { id, next: file.received };
    }
    this.uploads.delete(id);
    return { id, path: `/home/claude/.cache/cm/attachments/${id}/${safeName(file.name)}` };
  }
}
