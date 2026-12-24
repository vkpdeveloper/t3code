import type { EnvironmentId } from "@t3tools/contracts/baseSchemas";
import { PROVIDER_SEND_TURN_SUPPORTED_IMAGE_MIME_TYPES } from "@t3tools/contracts/chatAttachment";
import { resolveAssetUrl } from "@t3tools/client-runtime/state/assets";
import { runAttachmentUploadCycle } from "@t3tools/client-runtime/state/attachments";
import * as Effect from "effect/Effect";

import { appAtomRegistry } from "../../../rpc/atomRegistry";
import { attachmentEnvironment } from "../../../state/attachments";
import { readPreparedConnection } from "../../../state/session";

export const PET_PHOTO_MIME_TYPES: ReadonlyArray<string> =
  PROVIDER_SEND_TURN_SUPPORTED_IMAGE_MIME_TYPES;

async function postPhoto(input: {
  readonly url: string;
  readonly file: File;
  readonly mimeType: string;
  readonly signal: AbortSignal;
}): Promise<void> {
  const response = await fetch(input.url, {
    method: "POST",
    headers: { "Content-Type": input.mimeType },
    body: input.file,
    signal: input.signal,
  });
  if (!response.ok) throw new Error(`Upload rejected (${response.status})`);
}

/** Uploads the photo as a pending attachment and returns its id, or null when it failed. */
export function uploadPetPhoto(environmentId: EnvironmentId, file: File): Promise<string | null> {
  const mimeType = PROVIDER_SEND_TURN_SUPPORTED_IMAGE_MIME_TYPES.find(
    (type) => type === file.type.toLowerCase(),
  );
  if (mimeType === undefined) return Promise.resolve(null);
  return Effect.runPromise(
    runAttachmentUploadCycle({
      registry: appAtomRegistry,
      createUploadUrl: attachmentEnvironment.createUploadUrl,
      remove: attachmentEnvironment.remove,
      environmentId,
      upload: { name: file.name, mimeType, sizeBytes: file.size },
      resolveUploadUrl: (relativeUrl) => {
        const connection = readPreparedConnection(environmentId);
        return connection ? resolveAssetUrl(connection.httpBaseUrl, relativeUrl) : null;
      },
      transport: (url) =>
        Effect.tryPromise({
          try: (signal) => postPhoto({ url, file, mimeType, signal }),
          catch: () => "transfer-failed" as const,
        }),
    }),
  ).then((result) => (result.status === "uploaded" ? result.attachmentId : null));
}
