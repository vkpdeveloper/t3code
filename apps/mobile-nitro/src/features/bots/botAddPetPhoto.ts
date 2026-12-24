import { IMAGE_ATTACHMENT_MAX_EDGE } from "@t3tools/client-runtime/image-attachment-size";
import { fileAttachmentTooLargeMessage } from "@t3tools/client-runtime/state/attachments";
import {
  PROVIDER_SEND_TURN_MAX_IMAGE_BYTES,
  PROVIDER_SEND_TURN_SUPPORTED_IMAGE_MIME_TYPES,
} from "@t3tools/contracts/chatAttachment";
import { type PickedAttachment, T3UIKit } from "app-t3uikit";
import { msg } from "gt-i18n";
import { ImageLoader } from "nitro-ui-renderer/hybrids";

import type { MessageResolver } from "../../i18n/messages.ts";
import { randomUUID, t3Platform } from "../../platform/native.ts";
import { discardAttachmentFiles } from "../../state/attachmentCache.ts";
import type { DraftAttachment } from "../../state/composerAttachments.ts";
import { readPreferences } from "../../state/preferences.ts";

export interface PetPhoto {
  readonly attachment: DraftAttachment;
  /** The photo as shown on the page, read from the app's cache. */
  readonly image: ImageLoader;
}

export type PickedPetPhoto =
  | { readonly _tag: "Picked"; readonly photo: PetPhoto }
  | { readonly _tag: "Failed"; readonly message: string }
  | { readonly _tag: "Cancelled" };

let picker: T3UIKit | undefined;
// The composer's "keep the original size": the native picker reads 0 as its own default.
const UNBOUNDED_EDGE = 1_000_000;

/** One photo from the composer's native library picker, copied into the app's cache. */
export async function pickPetPhoto(m: MessageResolver): Promise<PickedPetPhoto> {
  picker ??= new T3UIKit();
  let result: { readonly attachments: PickedAttachment[]; readonly failedNames: string[] };
  try {
    result = await picker.pickMedia({
      selectionLimit: 1,
      includeVideos: false,
      maxImageBytes: PROVIDER_SEND_TURN_MAX_IMAGE_BYTES,
      maxImageEdge: readPreferences().resizeImageAttachments
        ? IMAGE_ATTACHMENT_MAX_EDGE
        : UNBOUNDED_EDGE,
      imageMimeTypes: [...PROVIDER_SEND_TURN_SUPPORTED_IMAGE_MIME_TYPES],
      maxVideoBytes: 0,
      // Only the camera shows these.
      shutterLabel: "",
      recordingLabel: "",
      startVideoLabel: "",
      stopVideoLabel: "",
    });
  } catch {
    return { _tag: "Failed", message: m(msg("Could not open the photo library.")) };
  }
  const [failedName] = result.failedNames;
  if (failedName !== undefined) {
    discardAttachmentFiles(result.attachments);
    return { _tag: "Failed", message: m(msg`Could not read '${{ name: failedName }}'.`) };
  }
  const picked = result.attachments.find((attachment) => attachment.kind === "image");
  if (picked === undefined) return { _tag: "Cancelled" };
  if (picked.sizeBytes > PROVIDER_SEND_TURN_MAX_IMAGE_BYTES) {
    discardAttachmentFiles([picked]);
    return {
      _tag: "Failed",
      message: fileAttachmentTooLargeMessage(picked.name, PROVIDER_SEND_TURN_MAX_IMAGE_BYTES, m),
    };
  }
  return {
    _tag: "Picked",
    photo: {
      attachment: { ...picked, kind: "image", id: randomUUID() },
      image: new ImageLoader(() => t3Platform().readCacheFileBytes(picked.path), {
        allowCaching: true,
      }),
    },
  };
}

/** Deletes the cached copy of a photo that was replaced, sent or left behind. */
export const discardPetPhoto = (photo: PetPhoto) => discardAttachmentFiles([photo.attachment]);
