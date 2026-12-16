// oxlint-disable effecttsgo/global-timers -- Runs as the browser's native messaging host, before and outside the CLI runtime.
import * as NodeNet from "node:net";

/** Native messaging's framing, which T3 Code's socket uses too: a uint32 length, then JSON. */
export const encodeFrame = (message: unknown) => {
  const body = Buffer.from(JSON.stringify(message), "utf8");
  const header = Buffer.alloc(4);
  // Chrome uses native byte order; every platform T3 Code runs on is little-endian.
  header.writeUInt32LE(body.length);
  return Buffer.concat([header, body]);
};

/** Cuts a byte stream into whole frames, each with its header. */
export class FrameReader {
  private buffered = Buffer.alloc(0);

  push(chunk: Buffer): Array<Buffer> {
    this.buffered = Buffer.concat([this.buffered, chunk]);
    const frames: Array<Buffer> = [];
    while (this.buffered.length >= 4) {
      const end = 4 + this.buffered.readUInt32LE(0);
      if (this.buffered.length < end) break;
      frames.push(this.buffered.subarray(0, end));
      this.buffered = this.buffered.subarray(end);
    }
    return frames;
  }

  clear() {
    this.buffered = Buffer.alloc(0);
  }
}

export const decodeFrame = (frame: Buffer): unknown =>
  JSON.parse(frame.subarray(4).toString("utf8"));

/**
 * The T3 Code extension's native messaging host. Chrome starts it for the extension and keeps it
 * while the extension runs; it passes whole frames between the extension and T3 Code's socket,
 * waiting for T3 Code while it is not running. It tells T3 Code which browser it serves first,
 * and tells the extension to let go of its tabs when T3 Code goes away.
 */
export const runBrowserHost = (socketPath: string, browser: string) => {
  const fromBrowser = new FrameReader();
  const fromServer = new FrameReader();
  let server: NodeNet.Socket | undefined;

  process.stdin.on("data", (chunk: Buffer) => {
    for (const frame of fromBrowser.push(chunk)) server?.write(frame);
  });
  process.stdin.on("end", () => process.exit(0));

  const connect = () => {
    const socket = NodeNet.connect(socketPath);
    socket.on("connect", () => {
      server = socket;
      socket.write(encodeFrame({ browser }));
    });
    socket.on("data", (chunk: Buffer) => {
      for (const frame of fromServer.push(chunk)) process.stdout.write(frame);
    });
    socket.on("error", () => undefined);
    socket.on("close", () => {
      if (server === socket) {
        server = undefined;
        process.stdout.write(encodeFrame({ reset: true }));
      }
      fromServer.clear();
      setTimeout(connect, 1_000);
    });
  };
  connect();
};
