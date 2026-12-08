import { PROTOCOL } from "./types.ts";
import type {
  AfterDisconnectRequest,
  BeforeConnectRequest,
  ErrorCode,
  HookDecision,
  Provides,
  Reply,
  ReplyFrame,
  Request,
  SyncRequest,
  SyncResult,
} from "./types.ts";

/** What a plugin author writes. */
export interface PluginOptions {
  /** The name, in the form `namespace.name`: `a-z`, `0-9` and `-` on each side of one dot. */
  name: string;
  version: string;
  /**
   * What `sync` gives. The user approves each one, so list only what you use.
   * Leave it out for a plugin that only has hooks.
   */
  provides?: Provides[];
  /** Keep the process running between requests. It has no use for a WebSocket server. */
  persistent?: boolean;
  /**
   * The encoding of the messages after `hello`. `msgpack` needs `@msgpack/msgpack` or `notepack.io`.
   * sx must offer it, or the plugin falls back to JSON.
   */
  encoding?: "json" | "msgpack";
  /** Answers `sync`: gets the host list, returns what the plugin gives. */
  sync?: (request: SyncRequest) => SyncResult | void | Promise<SyncResult | void>;
  /** Runs before ssh starts. Return a `block` to refuse, or `ssh_args` to add options. */
  beforeConnect?: (request: BeforeConnectRequest) => HookDecision | void | Promise<HookDecision | void>;
  /** Runs when a connection ends. The answer is ignored. */
  afterDisconnect?: (request: AfterDisconnectRequest) => void | Promise<void>;
}

/** A plugin, ready to run. */
export interface Plugin extends PluginOptions {
  /** The capabilities for `hello`. */
  readonly caps: string[];
}

/** Throw it from a handler to answer with an error that has this code. */
export class PluginError extends Error {
  readonly code: ErrorCode;

  constructor(message: string, code: ErrorCode = "internal") {
    super(message);
    this.name = "PluginError";
    this.code = code;
  }
}

const NAME = /^[a-z0-9-]+\.[a-z0-9-]+$/;

/** Checks the options and works out the capabilities. */
export function definePlugin(options: PluginOptions): Plugin {
  if (!NAME.test(options.name)) {
    throw new Error(`the plugin name "${options.name}" must have the form namespace.name, with a-z, 0-9 and - only`);
  }
  if (options.sync && !options.provides?.length) {
    throw new Error('a plugin with a sync handler must say what it provides, for example provides: ["hosts"]');
  }
  const caps: string[] = [...(options.sync ? (options.provides ?? []) : [])];
  if (options.beforeConnect) caps.push("hook.before_connect");
  if (options.afterDisconnect) caps.push("hook.after_disconnect");
  if (options.persistent) caps.push("session.persistent");
  return {
    ...options,
    caps,
  };
}

function error(code: ErrorCode, message: string): Reply {
  return {
    type: "error",
    code,
    message,
  };
}

/**
 * Answers one request. A handler that throws gives an `error` reply, so the plugin does not stop.
 * Use it to test a plugin without a process.
 */
export async function dispatch(plugin: Plugin, request: Request, transport: string = "stdio"): Promise<Reply> {
  try {
    switch (request.type) {
      case "hello": {
        if (!request.protocols.includes(PROTOCOL)) {
          return error("unsupported", `sx offers protocols ${request.protocols.join(", ")}, this plugin speaks ${PROTOCOL}`);
        }
        const hello: Reply = {
          type: "hello",
          protocol: PROTOCOL,
          name: plugin.name,
          version: plugin.version,
          caps: plugin.caps,
          transports: [transport],
        };
        // sx must offer the encoding. If it does not, the messages stay JSON.
        if (plugin.encoding === "msgpack" && request.encodings?.includes("msgpack")) hello.encoding = "msgpack";
        return hello;
      }

      case "sync": {
        if (!plugin.sync) return error("unsupported", "this plugin does not answer sync");
        const result = (await plugin.sync(request)) ?? {};
        return {
          type: "sync",
          ...result,
        };
      }

      case "before_connect": {
        if (!plugin.beforeConnect) return error("unsupported", "this plugin has no before_connect hook");
        // A hook that returns nothing allows the connection.
        const decision = await plugin.beforeConnect(request);
        return {
          type: "before_connect",
          action: "allow",
          ...decision,
        };
      }

      case "after_disconnect": {
        if (!plugin.afterDisconnect) return error("unsupported", "this plugin has no after_disconnect hook");
        await plugin.afterDisconnect(request);
        return {
          type: "after_disconnect",
        };
      }

      default:
        // A request type that a later sx adds. The guide says to refuse what you do not know.
        return error("unsupported", `unknown request "${(request as { type?: string }).type}"`);
    }
  } catch (e) {
    if (e instanceof PluginError) return error(e.code, e.message);
    return error("internal", e instanceof Error ? e.message : String(e));
  }
}

/** The reply with the header of its request. */
export function frame(request: { id: number }, reply: Reply): ReplyFrame {
  return {
    v: PROTOCOL,
    id: request.id,
    ...reply,
  } as ReplyFrame;
}
