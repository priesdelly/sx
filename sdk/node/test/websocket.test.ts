import assert from "node:assert/strict";
import { test } from "node:test";
import * as msgpack from "@msgpack/msgpack";
import WebSocket from "ws";
import { definePlugin, jsonCodec, msgpackCodec, serveWebSocket } from "../src/index.ts";
import type { Plugin } from "../src/index.ts";

const hello = { v: 1, id: 1, type: "hello", sx_version: "0.6.0", protocols: [1], transports: ["websocket"], encodings: ["json", "msgpack"] };

function plugin(encoding: "json" | "msgpack" = "json"): Plugin {
  return definePlugin({
    name: "test.socket",
    version: "1.0.0",
    provides: ["hosts"],
    encoding,
    sync: ({ hosts }) => ({
      hosts: [...hosts, { alias: "added" }],
    }),
  });
}

function open(port: number, headers: Record<string, string> = {}): Promise<WebSocket> {
  return new Promise((resolve, reject) => {
    const socket = new WebSocket(`ws://127.0.0.1:${port}`, { headers });
    socket.once("open", () => resolve(socket));
    socket.once("error", reject);
  });
}

function next(socket: WebSocket): Promise<{ data: Buffer; isBinary: boolean }> {
  return new Promise((resolve) => socket.once("message", (data, isBinary) => resolve({ data: data as Buffer, isBinary })));
}

test("json: text frames", async () => {
  const server = await serveWebSocket(plugin(), { port: 0 });
  const socket = await open(server.port);

  const first = next(socket);
  socket.send(JSON.stringify(hello));
  const reply = await first;
  assert.equal(reply.isBinary, false);
  const body = jsonCodec.decode(reply.data) as Record<string, unknown>;
  assert.equal(body["name"], "test.socket");
  assert.deepEqual(body["transports"], ["websocket"]);

  const second = next(socket);
  socket.send(JSON.stringify({ v: 1, id: 2, type: "sync", fresh: false, hosts: [{ alias: "web1" }] }));
  const sync = jsonCodec.decode((await second).data) as Record<string, unknown>;
  assert.deepEqual(sync["hosts"], [{ alias: "web1" }, { alias: "added" }]);

  socket.close();
  await server.close();
});

test("msgpack: hello is text, the rest is binary", async () => {
  const server = await serveWebSocket(plugin("msgpack"), { port: 0, msgpack });
  const socket = await open(server.port);
  const pack = msgpackCodec(msgpack);

  const first = next(socket);
  socket.send(JSON.stringify(hello));
  const reply = await first;
  assert.equal(reply.isBinary, false);
  assert.equal((jsonCodec.decode(reply.data) as Record<string, unknown>)["encoding"], "msgpack");

  const second = next(socket);
  socket.send(pack.encode({ v: 1, id: 2, type: "sync", fresh: false, hosts: [] }));
  const sync = await second;
  assert.equal(sync.isBinary, true);
  assert.deepEqual((pack.decode(sync.data) as Record<string, unknown>)["hosts"], [{ alias: "added" }]);

  socket.close();
  await server.close();
});

test("msgpack: a text frame after hello closes the connection", async () => {
  const server = await serveWebSocket(plugin("msgpack"), { port: 0, msgpack });
  const socket = await open(server.port);

  const first = next(socket);
  socket.send(JSON.stringify(hello));
  await first;

  const closed = new Promise<number>((resolve) => socket.once("close", (code) => resolve(code)));
  socket.send(JSON.stringify({ v: 1, id: 2, type: "sync", fresh: false, hosts: [] }));
  assert.equal(await closed, 1003);
  await server.close();
});

test("a token is checked", async () => {
  const server = await serveWebSocket(plugin(), { port: 0, token: "secret" });

  await assert.rejects(open(server.port), /401/);
  await assert.rejects(open(server.port, { Authorization: "Bearer wrong" }), /401/);
  await assert.rejects(open(server.port, { Authorization: "Bearer secre" }), /401/);

  const socket = await open(server.port, { Authorization: "Bearer secret" });
  socket.close();
  await server.close();
});

test("a server that is closed accepts nobody", async () => {
  const server = await serveWebSocket(plugin(), { port: 0 });
  await server.close();
  await assert.rejects(open(server.port));
});
