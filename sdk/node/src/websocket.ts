import { timingSafeEqual } from "node:crypto";
import type { AddressInfo } from "node:net";
import type { IncomingMessage } from "node:http";
import { MAX_MESSAGE, asRequest, jsonCodec, loadMsgpack } from "./codec.ts";
import type { Codec, MsgpackLibrary } from "./codec.ts";
import { dispatch, frame } from "./plugin.ts";
import type { Plugin } from "./plugin.ts";

export interface WebSocketOptions {
  /** The port. The default is 8765. Use 0 to let the system pick one. */
  port?: number;
  /** The address to listen on. The default is this machine only: sx refuses `ws://` to another host. */
  host?: string;
  /** sx sends it as `Authorization: Bearer <token>`. A connection without it is refused. */
  token?: string;
  /** The MessagePack package. Without it, the SDK looks for `@msgpack/msgpack`, then `notepack.io`. */
  msgpack?: MsgpackLibrary | { default: MsgpackLibrary };
}

export interface RunningServer {
  /** The port that the server listens on. */
  port: number;
  close(): Promise<void>;
}

function sameToken(sent: string | undefined, token: string): boolean {
  const want = Buffer.from(`Bearer ${token}`);
  const got = Buffer.from(sent ?? "");
  return got.length === want.length && timingSafeEqual(got, want);
}

/** Runs the plugin as a WebSocket server. It needs the package `ws`. */
export async function serveWebSocket(plugin: Plugin, options: WebSocketOptions = {}): Promise<RunningServer> {
  const msgpack = plugin.encoding === "msgpack" ? await loadMsgpack(options.msgpack) : null;

  let ws: typeof import("ws");
  try {
    ws = await import("ws");
  } catch (e) {
    if ((e as { code?: string }).code !== "ERR_MODULE_NOT_FOUND") throw e;
    throw new Error("a WebSocket plugin needs the package ws: install it");
  }

  const { token } = options;
  const server = new ws.WebSocketServer({
    host: options.host ?? "127.0.0.1",
    port: options.port ?? 8765,
    maxPayload: MAX_MESSAGE,
    verifyClient: (info: { req: IncomingMessage }) => token === undefined || sameToken(info.req.headers.authorization, token),
  });

  server.on("connection", (socket) => {
    // Each connection is one run. It starts with JSON, and `hello` can change that.
    let codec: Codec = jsonCodec;
    let queue: Promise<void> = Promise.resolve();

    socket.on("message", (data, isBinary) => {
      queue = queue.then(async () => {
        if (isBinary !== (codec !== jsonCodec)) {
          socket.close(1003, `expected a ${codec === jsonCodec ? "text" : "binary"} frame`);
          return;
        }
        let request;
        try {
          request = asRequest(codec.decode(data as Buffer));
        } catch (e) {
          console.error(`cannot read a message: ${e instanceof Error ? e.message : e}`);
          return;
        }
        if (!request) {
          console.error("a message has no id or no type");
          return;
        }

        const reply = await dispatch(plugin, request, "websocket");
        const bytes = codec.encode(frame(request, reply));
        if (codec === jsonCodec) socket.send(Buffer.from(bytes).toString("utf8"));
        else socket.send(bytes, { binary: true });
        if (reply.type === "hello" && reply.encoding === "msgpack" && msgpack) codec = msgpack;
      });
    });
  });

  await new Promise<void>((resolve, reject) => {
    server.once("listening", resolve);
    server.once("error", reject);
  });

  return {
    port: (server.address() as AddressInfo).port,
    close: () =>
      new Promise<void>((resolve) => {
        for (const client of server.clients) client.terminate();
        server.close(() => resolve());
      }),
  };
}
