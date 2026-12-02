import assert from "node:assert/strict";
import { test } from "node:test";
import * as msgpack from "@msgpack/msgpack";
import notepack from "notepack.io";
import { jsonCodec, loadMsgpack, msgpackCodec } from "../src/index.ts";
import { asRequest, withLength } from "../src/codec.ts";

const message = { v: 1, id: 7, type: "sync", hosts: [{ alias: "web1", port: 22, tags: ["a"], meta: { k: "v" } }], stop: false };

for (const [name, library] of [
  ["@msgpack/msgpack", msgpack],
  ["notepack.io", notepack],
] as const) {
  test(`${name}: a message goes round`, () => {
    const codec = msgpackCodec(library);
    assert.deepEqual(codec.decode(codec.encode(message)), message);
  });

  test(`${name}: the module and its default export both work`, () => {
    const codec = msgpackCodec({ default: library });
    assert.deepEqual(codec.decode(codec.encode(message)), message);
  });

  test(`${name}: undefined is left out or null, as in JSON`, () => {
    const codec = msgpackCodec(library);
    const out = codec.decode(codec.encode({ alias: "a", port: undefined, tags: [undefined, "x"], nested: { gone: undefined } }));
    assert.deepEqual(out, { alias: "a", tags: [null, "x"], nested: {} });
  });

  test(`${name}: a message is a map with names`, () => {
    // The Rust side reads names. An array would fail there.
    const bytes = msgpackCodec(library).encode({ id: 1 });
    assert.equal(bytes[0], 0x81); // fixmap with one pair
  });
}

test("the two packages write the same bytes", () => {
  assert.deepEqual([...msgpackCodec(msgpack).encode(message)], [...msgpackCodec(notepack).encode(message)]);
});

test("loadMsgpack finds a package by itself", async () => {
  const codec = await loadMsgpack();
  assert.deepEqual(codec.decode(codec.encode(message)), message);
});

test("a package without encode and decode is refused", () => {
  assert.throws(() => msgpackCodec({} as never), /encode and decode/);
});

test("json round trip", () => {
  assert.deepEqual(jsonCodec.decode(jsonCodec.encode(message)), message);
});

test("withLength puts 4 bytes in front, big endian", () => {
  const out = withLength(new Uint8Array([1, 2, 3]));
  assert.deepEqual([...out], [0, 0, 0, 3, 1, 2, 3]);
});

test("asRequest wants an id and a type", () => {
  assert.ok(asRequest({ id: 1, type: "sync" }));
  assert.equal(asRequest({ id: "1", type: "sync" }), null);
  assert.equal(asRequest({ id: 1 }), null);
  assert.equal(asRequest(null), null);
  assert.equal(asRequest(5), null);
});
