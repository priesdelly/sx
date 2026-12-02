import { Buffer } from "node:buffer";
import { MAX_MESSAGE, asRequest, jsonCodec, loadMsgpack, withLength } from "./codec.ts";
import type { Codec, MsgpackLibrary } from "./codec.ts";
import { dispatch, frame } from "./plugin.ts";
import type { Plugin } from "./plugin.ts";

export interface StdioOptions {
  /** The MessagePack package. Without it, the SDK looks for `@msgpack/msgpack`, then `notepack.io`. */
  msgpack?: MsgpackLibrary | { default: MsgpackLibrary };
}

/**
 * Runs the plugin on stdin and stdout, as sx starts it. It returns when stdin closes.
 *
 * Stdout belongs to the protocol, so `console.log` is sent to stderr from here on.
 */
export async function runStdio(plugin: Plugin, options: StdioOptions = {}): Promise<void> {
  const msgpack = plugin.encoding === "msgpack" ? await loadMsgpack(options.msgpack) : null;
  console.log = console.info = console.debug = (...args: unknown[]) => console.error(...args);

  let codec: Codec = jsonCodec;
  let pending: Buffer = Buffer.alloc(0);
  let queue: Promise<void> = Promise.resolve();

  // JSON messages are lines. After `hello`, a plugin that chose MessagePack gets length-prefixed messages.
  const next = (): Uint8Array | null | "too long" => {
    if (codec === jsonCodec) {
      const end = pending.indexOf(0x0a);
      if (end < 0) return pending.length > MAX_MESSAGE ? "too long" : null;
      const line = pending.subarray(0, end);
      pending = pending.subarray(end + 1);
      return line;
    }
    if (pending.length < 4) return null;
    const size = pending.readUInt32BE(0);
    if (size > MAX_MESSAGE) return "too long";
    if (pending.length < 4 + size) return null;
    const message = pending.subarray(4, 4 + size);
    pending = pending.subarray(4 + size);
    return message;
  };

  const write = (bytes: Uint8Array): void => {
    process.stdout.write(codec === jsonCodec ? Buffer.concat([bytes, Buffer.from("\n")]) : withLength(bytes));
  };

  const drain = async (): Promise<void> => {
    for (;;) {
      const bytes = next();
      if (bytes === null) return;
      if (bytes === "too long") {
        console.error(`a message is longer than ${MAX_MESSAGE} bytes`);
        process.exit(1);
      }
      if (bytes.length === 0 || (codec === jsonCodec && Buffer.from(bytes).toString().trim() === "")) continue;

      let request;
      try {
        request = asRequest(codec.decode(bytes));
      } catch (e) {
        console.error(`cannot read a message: ${e instanceof Error ? e.message : e}`);
        continue;
      }
      if (!request) {
        console.error("a message has no id or no type");
        continue;
      }

      const reply = await dispatch(plugin, request, "stdio");
      write(codec.encode(frame(request, reply)));
      // The answer to `hello` is JSON. The messages after it use the encoding that it names.
      if (reply.type === "hello" && reply.encoding === "msgpack" && msgpack) codec = msgpack;
    }
  };

  await new Promise<void>((resolve) => {
    process.stdin.on("data", (chunk: Buffer) => {
      pending = pending.length === 0 ? chunk : Buffer.concat([pending, chunk]);
      queue = queue.then(drain);
    });
    process.stdin.on("end", () => void queue.then(resolve));
  });
}
