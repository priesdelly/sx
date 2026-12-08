import { Buffer } from "node:buffer";
import type { Request } from "./types.ts";

/** The longest message, in bytes, that sx reads and that this package accepts. */
export const MAX_MESSAGE = 4 * 1024 * 1024;

/** Turns a message into bytes and back. */
export interface Codec {
  readonly name: "json" | "msgpack";
  encode(message: object): Uint8Array;
  decode(bytes: Uint8Array): unknown;
}

export const jsonCodec: Codec = {
  name: "json",
  encode: (message) => Buffer.from(JSON.stringify(message)),
  decode: (bytes) => JSON.parse(Buffer.from(bytes).toString("utf8")),
};

/**
 * What a MessagePack package must have. `@msgpack/msgpack` and `notepack.io` both do:
 * pass the module (or its default export) to `msgpackCodec`.
 */
export interface MsgpackLibrary {
  encode(value: unknown): Uint8Array;
  // `notepack.io` wants a Buffer, `@msgpack/msgpack` takes any bytes. A Buffer suits both.
  decode(bytes: Buffer): unknown;
}

// MessagePack has a value for `undefined`, and sx does not read it. JSON drops such a field, so do the same.
function withoutUndefined(value: unknown): unknown {
  // JSON writes null for an undefined item of an array.
  if (Array.isArray(value)) return value.map((item) => (item === undefined ? null : withoutUndefined(item)));
  if (value !== null && typeof value === "object" && Object.getPrototypeOf(value) === Object.prototype) {
    const out: Record<string, unknown> = {};
    for (const [key, item] of Object.entries(value)) {
      if (item !== undefined) out[key] = withoutUndefined(item);
    }
    return out;
  }
  return value;
}

/** Wraps `@msgpack/msgpack` or `notepack.io`, so the plugin code is the same with both. */
export function msgpackCodec(library: MsgpackLibrary | { default: MsgpackLibrary }): Codec {
  // With `import()`, a CommonJS package such as `notepack.io` can have its functions under `default`.
  const lib = "encode" in library ? library : library.default;
  if (typeof lib?.encode !== "function" || typeof lib?.decode !== "function") {
    throw new Error("the MessagePack package must have encode and decode functions");
  }
  return {
    name: "msgpack",
    encode: (message) => {
      const bytes = lib.encode(withoutUndefined(message));
      return bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes);
    },
    decode: (bytes) => lib.decode(Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength)),
  };
}

/** Loads `@msgpack/msgpack`, or `notepack.io` when the first is not installed. */
export async function loadMsgpack(library?: MsgpackLibrary | { default: MsgpackLibrary }): Promise<Codec> {
  if (library) return msgpackCodec(library);
  for (const name of ["@msgpack/msgpack", "notepack.io"]) {
    try {
      return msgpackCodec(await import(name));
    } catch (e) {
      if ((e as { code?: string }).code !== "ERR_MODULE_NOT_FOUND") throw e;
    }
  }
  throw new Error('encoding "msgpack" needs a MessagePack package: install @msgpack/msgpack (or notepack.io)');
}

/** A MessagePack message on stdio has its length before it: 4 bytes, big endian. */
export function withLength(bytes: Uint8Array): Buffer {
  const out = Buffer.allocUnsafe(4 + bytes.length);
  out.writeUInt32BE(bytes.length, 0);
  out.set(bytes, 4);
  return out;
}

/** Checks that a decoded value has the header of a request. */
export function asRequest(value: unknown): Request | null {
  if (value === null || typeof value !== "object") return null;
  const { id, type } = value as { id?: unknown; type?: unknown };
  return typeof id === "number" && typeof type === "string" ? (value as Request) : null;
}
