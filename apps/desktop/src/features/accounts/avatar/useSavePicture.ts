import type { CroppedPicture } from '@/features/avatarCrop/AvatarCropSheet';
import { useInstanceMutation } from '@/ipc/mutations';
import type { InstanceId } from '@/ipc/types';
import { base64Of, type Picture, SERVICE_READS, squareAsPng } from './pictureFile';

/**
 * Keeps the chosen square as the account's avatar. The background service gets the file as it
 * was read and the square in its pixels, so it crops and scales from the original; a picture
 * only the web view decodes goes as a PNG of the square instead.
 */
export function useSavePicture(instance: InstanceId) {
  const save = useInstanceMutation('instance.setAvatar');
  return async (picture: Picture, { image, rect }: CroppedPicture) => {
    if (SERVICE_READS.has(picture.kind)) {
      const bytes = new Uint8Array(await picture.file.arrayBuffer());
      return save.mutateAsync({
        instance,
        image: base64Of(bytes),
        crop: { x: rect.sx, y: rect.sy, size: rect.size },
      });
    }
    return save.mutateAsync({ instance, image: base64Of(await squareAsPng(image, rect)) });
  };
}
