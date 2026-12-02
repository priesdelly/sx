import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import type { ChildProcessWithoutNullStreams } from "node:child_process";
import { once } from "node:events";
import { test } from "node:test";
import * as msgpack from "@msgpack/msgpack";
import { jsonCodec, msgpackCodec } from "../src/index.ts";
import type { Codec } from "../src/index.ts";
import { withLength } from "../src/codec.ts";

const FIXTURE = new URL("./fixtures/plugin.ts", import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1");

function start(env: Record<string, string> = {}): ChildProcessWithoutNullStreams {
  return spawn(process.execPath, [FIXTURE], { env: { ...process.env, ...env } });
}

/** Reads what the plugin writes: lines of JSON, or length-prefixed MessagePack. */
class Reader {
  chunks: Buffer = Buffer.alloc(0);
  waiting: (() => void) | null = null;

  constructor(child: ChildProcessWithoutNullStreams) {
    child.stdout.on("data", (chunk: Buffer) => {
      this.chunks = Buffer.concat([this.chunks, chunk]);
      this.waiting?.();
    });
  }

  async take(codec: Codec): Promise<Record<string, unknown>> {
    for (;;) {
      if (codec === jsonCodec) {
        const end = this.chunks.indexOf(0x0a);
        if (end >= 0) {
          const line = this.chunks.subarray(0, end);
          this.chunks = this.chunks.subarray(end + 1);
          return codec.decode(line) as Record<string, unknown>;
        }
      } else if (this.chunks.length >= 4 && this.chunks.length >= 4 + this.chunks.readUInt32BE(0)) {
        const size = this.chunks.readUInt32BE(0);
        const body = this.chunks.subarray(4, 4 + size);
        this.chunks = this.chunks.subarray(4 + size);
        return codec.decode(body) as Record<string, unknown>;
      }
      await new Promise<void>((resolve) => (this.waiting = resolve));
    }
  }
}

const hello = { v: 1, id: 1, type: "hello", sx_version: "0.6.0", protocols: [1], transports: ["stdio"], encodings: ["json", "msgpack"] };

function send(child: ChildProcessWithoutNullStreams, codec: Codec, message: object): void {
  const bytes = codec.encode(message);
  child.stdin.write(codec === jsonCodec ? Buffer.concat([bytes, Buffer.from("\n")]) : withLength(bytes));
}

async function finish(child: ChildProcessWithoutNullStreams): Promise<number | null> {
  child.stdin.end();
  const [code] = await once(child, "exit");
  return code;
}

test("json: hello, sync, a hook, and exit when stdin closes", async () => {
  const child = start();
  const out = new Reader(child);

  send(child, jsonCodec, hello);
  const first = await out.take(jsonCodec);
  assert.equal(first["name"], "test.plugin");
  assert.deepEqual(first["caps"], ["hosts", "snippets", "hook.before_connect"]);
  assert.equal(first["encoding"], undefined);

  send(child, jsonCodec, { v: 1, id: 2, type: "sync", fresh: true, hosts: [{ alias: "web1" }] });
  const sync = await out.take(jsonCodec);
  assert.equal(sync["id"], 2);
  assert.deepEqual(sync["hosts"], [{ alias: "web1" }, { alias: "added", hostname: "fresh", tags: ["t"] }]);

  send(child, jsonCodec, { v: 1, id: 3, type: "before_connect", host: "bad" });
  assert.deepEqual(await out.take(jsonCodec), { v: 1, id: 3, type: "before_connect", action: "block", reason: "no" });

  send(child, jsonCodec, { v: 1, id: 4, type: "before_connect", host: "boom" });
  assert.equal((await out.take(jsonCodec))["code"], "denied");

  send(child, jsonCodec, { v: 1, id: 5, type: "before_connect", host: "crash" });
  assert.equal((await out.take(jsonCodec))["message"], "oops");

  send(child, jsonCodec, { v: 1, id: 6, type: "before_connect", host: "ok" });
  assert.deepEqual((await out.take(jsonCodec))["ssh_args"], ["-o", "ServerAliveInterval=30"]);

  assert.equal(await finish(child), 0);
});

test("json: a bad line is skipped and the plugin goes on", async () => {
  const child = start();
  const out = new Reader(child);
  child.stdin.write("not json\n\n{\"v\":1}\n");
  send(child, jsonCodec, hello);
  assert.equal((await out.take(jsonCodec))["type"], "hello");
  await finish(child);
});

test("json: a message in two chunks", async () => {
  const child = start();
  const out = new Reader(child);
  const line = JSON.stringify(hello) + "\n";
  child.stdin.write(line.slice(0, 20));
  await new Promise((resolve) => setTimeout(resolve, 50));
  child.stdin.write(line.slice(20));
  assert.equal((await out.take(jsonCodec))["type"], "hello");
  await finish(child);
});

for (const [name, library] of [
  ["@msgpack/msgpack", msgpack],
  ["notepack.io", (await import("notepack.io")).default],
] as const) {
  test(`msgpack (${name}): hello in JSON, then length-prefixed MessagePack`, async () => {
    const child = start({ ENCODING: "msgpack" });
    const out = new Reader(child);
    const pack = msgpackCodec(library);

    send(child, jsonCodec, hello);
    const first = await out.take(jsonCodec);
    assert.equal(first["encoding"], "msgpack");

    send(child, pack, { v: 1, id: 2, type: "sync", fresh: false, hosts: [{ alias: "web1", port: 22 }] });
    const sync = await out.take(pack);
    assert.equal(sync["id"], 2);
    assert.deepEqual(sync["hosts"], [{ alias: "web1", port: 22 }, { alias: "added", hostname: "cached", tags: ["t"] }]);

    send(child, pack, { v: 1, id: 3, type: "before_connect", host: "bad" });
    assert.equal((await out.take(pack))["action"], "block");

    assert.equal(await finish(child), 0);
  });
}

test("msgpack: a message that is too long ends the plugin", async () => {
  const child = start({ ENCODING: "msgpack" });
  const out = new Reader(child);
  send(child, jsonCodec, hello);
  await out.take(jsonCodec);
  child.stdin.write(Buffer.from([0xff, 0xff, 0xff, 0xff]));
  const [code] = await once(child, "exit");
  assert.equal(code, 1);
});
