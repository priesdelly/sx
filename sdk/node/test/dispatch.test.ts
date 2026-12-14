import assert from "node:assert/strict";
import { test } from "node:test";
import { PluginError, definePlugin, dispatch } from "../src/index.ts";
import type { Request } from "../src/index.ts";

const hello: Request = { v: 1, id: 1, type: "hello", sx_version: "0.6.0", protocols: [1], transports: ["stdio"], encodings: ["json", "msgpack"] };

test("the name must have a namespace", () => {
  assert.throws(() => definePlugin({ name: "inventory", version: "1" }), /namespace\.name/);
  assert.throws(() => definePlugin({ name: "Acme.Inventory", version: "1" }), /namespace\.name/);
});

test("a sync handler must say what it provides", () => {
  assert.throws(() => definePlugin({ name: "a.b", version: "1", sync: () => ({}) }), /provides/);
});

test("the capabilities come from what the plugin has", () => {
  const plugin = definePlugin({
    name: "a.b",
    version: "1",
    provides: ["hosts", "envs"],
    persistent: true,
    sync: () => ({}),
    beforeConnect: () => {},
    afterDisconnect: () => {},
  });
  assert.deepEqual(plugin.caps, ["hosts", "envs", "hook.before_connect", "hook.after_disconnect", "session.persistent"]);
});

test("provides does nothing without a sync handler", () => {
  assert.deepEqual(definePlugin({ name: "a.b", version: "1", provides: ["hosts"], beforeConnect: () => {} }).caps, ["hook.before_connect"]);
});

test("hello names the plugin", async () => {
  const plugin = definePlugin({ name: "a.b", version: "2.0.0", provides: ["hosts"], sync: () => ({}) });
  assert.deepEqual(await dispatch(plugin, hello), {
    type: "hello",
    protocol: 1,
    name: "a.b",
    version: "2.0.0",
    caps: ["hosts"],
    transports: ["stdio"],
  });
});

test("hello says websocket for a server", async () => {
  const plugin = definePlugin({ name: "a.b", version: "1" });
  const reply = await dispatch(plugin, hello, "websocket");
  assert.deepEqual(reply.type === "hello" && reply.transports, ["websocket"]);
});

test("hello picks msgpack only when sx offers it", async () => {
  const plugin = definePlugin({ name: "a.b", version: "1", encoding: "msgpack" });
  const chosen = await dispatch(plugin, hello);
  assert.equal(chosen.type === "hello" && chosen.encoding, "msgpack");
  const json = await dispatch(plugin, { ...hello, type: "hello", encodings: ["json"] });
  assert.equal(json.type === "hello" && json.encoding, undefined);
});

test("hello refuses a protocol that the plugin does not speak", async () => {
  const plugin = definePlugin({ name: "a.b", version: "1" });
  const reply = await dispatch(plugin, { ...hello, type: "hello", protocols: [2] });
  assert.equal(reply.type, "error");
});

test("sync gets the hosts and the flag, and answers with the result", async () => {
  const plugin = definePlugin({
    name: "a.b",
    version: "1",
    provides: ["hosts"],
    sync: ({ hosts, fresh }) => ({
      hosts: [...hosts, { alias: fresh ? "new" : "old" }],
      stop: true,
    }),
  });
  const reply = await dispatch(plugin, { v: 1, id: 2, type: "sync", fresh: true, hosts: [{ alias: "web1" }] });
  assert.deepEqual(reply, { type: "sync", hosts: [{ alias: "web1" }, { alias: "new" }], stop: true });
});

test("a host keeps its keepalive in the answer of sync", async () => {
  const plugin = definePlugin({
    name: "a.b",
    version: "1",
    provides: ["hosts"],
    sync: ({ hosts }) => ({ hosts: [...hosts, { alias: "cloud1", keepalive: 30 }] }),
  });
  const reply = await dispatch(plugin, { v: 1, id: 2, type: "sync", fresh: false, hosts: [] });
  assert.deepEqual(reply, { type: "sync", hosts: [{ alias: "cloud1", keepalive: 30 }] });
});

test("a sync that returns nothing leaves everything as it was", async () => {
  const plugin = definePlugin({ name: "a.b", version: "1", provides: ["hosts"], sync: () => {} });
  assert.deepEqual(await dispatch(plugin, { v: 1, id: 2, type: "sync", fresh: false, hosts: [] }), { type: "sync" });
});

test("a hook that returns nothing allows the connection", async () => {
  const plugin = definePlugin({ name: "a.b", version: "1", beforeConnect: () => {} });
  assert.deepEqual(await dispatch(plugin, { v: 1, id: 3, type: "before_connect", host: "web1" }), { type: "before_connect", action: "allow" });
});

test("a hook can block", async () => {
  const plugin = definePlugin({
    name: "a.b",
    version: "1",
    beforeConnect: () => ({
      action: "block",
      reason: "closed",
    }),
  });
  assert.deepEqual(await dispatch(plugin, { v: 1, id: 3, type: "before_connect", host: "web1" }), {
    type: "before_connect",
    action: "block",
    reason: "closed",
  });
});

test("after_disconnect is answered", async () => {
  let seen = "";
  const plugin = definePlugin({
    name: "a.b",
    version: "1",
    afterDisconnect: ({ host, exit_code }) => {
      seen = `${host} ${exit_code}`;
    },
  });
  assert.deepEqual(await dispatch(plugin, { v: 1, id: 4, type: "after_disconnect", host: "web1", exit_code: 3, duration_ms: 10 }), { type: "after_disconnect" });
  assert.equal(seen, "web1 3");
});

test("a request that the plugin has no handler for is unsupported", async () => {
  const plugin = definePlugin({ name: "a.b", version: "1" });
  for (const request of [
    { v: 1, id: 2, type: "sync", fresh: false, hosts: [] },
    { v: 1, id: 3, type: "before_connect", host: "x" },
    { v: 1, id: 4, type: "after_disconnect", host: "x", exit_code: 0, duration_ms: 0 },
    { v: 1, id: 5, type: "something_new" },
  ] as Request[]) {
    const reply = await dispatch(plugin, request);
    assert.equal(reply.type === "error" && reply.code, "unsupported", request.type);
  }
});

test("a handler that throws gives an error and does not stop the plugin", async () => {
  const plugin = definePlugin({
    name: "a.b",
    version: "1",
    provides: ["hosts"],
    sync: () => {
      throw new Error("server down");
    },
    beforeConnect: () => {
      throw new PluginError("not now", "denied");
    },
  });
  assert.deepEqual(await dispatch(plugin, { v: 1, id: 2, type: "sync", fresh: false, hosts: [] }), {
    type: "error",
    code: "internal",
    message: "server down",
  });
  assert.deepEqual(await dispatch(plugin, { v: 1, id: 3, type: "before_connect", host: "x" }), {
    type: "error",
    code: "denied",
    message: "not now",
  });
});
