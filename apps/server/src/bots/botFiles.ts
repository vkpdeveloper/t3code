import { parseThreadSegmentFromAttachmentId } from "../attachmentStore.ts";

const isInside = (root: string, target: string, sep: string) => {
  const base = root.endsWith(sep) ? root.slice(0, -sep.length) : root;
  return target === base || target.startsWith(base + sep);
};

/**
 * Which files a bot may send: anything in its own folder, and attachments stored for its own
 * thread (the flat attachments folder names each `<thread segment>-<uuid>`). Paths are absolute
 * and normalized; the caller checks again after resolving symlinks.
 */
export function botFileAccess(input: {
  readonly target: string;
  readonly botFolder: string;
  readonly attachmentsDir: string;
  readonly botThreadSegment: string;
  readonly sep: string;
}): "folder" | "attachment" | null {
  if (isInside(input.botFolder, input.target, input.sep)) return "folder";
  if (!isInside(input.attachmentsDir, input.target, input.sep)) return null;
  const relative = input.target.slice(input.attachmentsDir.length).replace(/^[\\/]+/u, "");
  if (relative.includes(input.sep) || relative.includes("/")) return null;
  const dot = relative.indexOf(".");
  const id = dot < 0 ? relative : relative.slice(0, dot);
  return parseThreadSegmentFromAttachmentId(id) === input.botThreadSegment ? "attachment" : null;
}
