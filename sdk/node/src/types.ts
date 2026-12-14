// The messages of the sx plugin protocol, version 1. The names are the ones on the wire,
// so they match docs/plugins.md in the sx repository.

/** The version of the message format that this package speaks. */
export const PROTOCOL = 1;

/** One host. sx sends the list it has, and the plugin answers with the list it wants. */
export interface Host {
  /** The name that ssh gets. sx tells hosts apart by it. */
  alias: string;
  hostname?: string;
  user?: string;
  port?: number;
  tags?: string[];
  meta?: Record<string, string>;
  /**
   * The profile of the host. Leave it out unless you must set it: sx enforces it,
   * and the choice of the user for the host does not count.
   */
  profile?: string;
  /** The environment of the host. Leave it out unless you must set it: sx enforces it. */
  env?: string;
  /** Snippets of this plugin (`<plugin>/<name>`) that the host must get. The user cannot take them off. */
  snippets?: string[];
  /**
   * Seconds between keep-alive messages. sx passes it to ssh as `ServerAliveInterval`, and `0`
   * turns keep-alive off for the host. The keep-alive that the user saved for the host wins.
   * More than 86400 makes sx refuse the host.
   */
  keepalive?: number;
  /** Where the host came from. sx sets it in what it sends, and ignores it in what comes back. */
  source?: string;
}

/** A snippet. The name says which kind it is, as for a snippet of the user. */
export interface Snippet {
  name: string;
  content: string;
}

/** A prompt and the snippets that go together. */
export interface Profile {
  name: string;
  snippets?: string[];
  prompt?: string;
  themes?: string[];
  title?: boolean;
  marks?: boolean;
}

/** An environment, such as production. */
export interface Env {
  name: string;
  label?: string;
  color?: string;
  patterns?: string[];
  features?: string[];
  guard?: string[];
}

/** The header of every message. */
export interface Message {
  v: number;
  id: number;
}

export interface HelloRequest extends Message {
  type: "hello";
  sx_version: string;
  protocols: number[];
  transports: string[];
  encodings?: string[];
}

export interface SyncRequest extends Message {
  type: "sync";
  /** The user asked for new data: do not answer from your own cache. */
  fresh: boolean;
  hosts: Host[];
}

export interface BeforeConnectRequest extends Message {
  type: "before_connect";
  host: string;
  hostname?: string;
  user?: string;
  port?: number;
  env?: string;
  source?: string;
}

export interface AfterDisconnectRequest extends Message {
  type: "after_disconnect";
  host: string;
  exit_code: number;
  duration_ms: number;
}

/** Every request that sx sends. The `type` field tells them apart. */
export type Request = HelloRequest | SyncRequest | BeforeConnectRequest | AfterDisconnectRequest;

export type ErrorCode = "bad_request" | "unsupported" | "internal" | "denied";

export interface HelloReply {
  type: "hello";
  protocol: number;
  name: string;
  version: string;
  caps: string[];
  transports: string[];
  encoding?: string;
}

export interface SyncReply {
  type: "sync";
  hosts?: Host[];
  stop?: boolean;
  snippets?: Snippet[];
  profiles?: Profile[];
  envs?: Env[];
}

export interface BeforeConnectReply {
  type: "before_connect";
  action: "allow" | "block";
  reason?: string;
  ssh_args?: string[];
  profile?: string;
  env?: string;
  snippets?: string[];
}

export interface AfterDisconnectReply {
  type: "after_disconnect";
}

export interface ErrorReply {
  type: "error";
  code: ErrorCode;
  message: string;
}

/** Every answer that a plugin sends, without the header. */
export type Reply = HelloReply | SyncReply | BeforeConnectReply | AfterDisconnectReply | ErrorReply;

/** A reply with its header. */
export type ReplyFrame = Reply & Message;

/** What `sync` returns. A part that is left out is not given: sx keeps the host list as it was. */
export interface SyncResult {
  hosts?: Host[];
  /** End the chain: the plugins after this one are not asked for hosts. */
  stop?: boolean;
  snippets?: Snippet[];
  profiles?: Profile[];
  envs?: Env[];
}

/** What `beforeConnect` decides. Return nothing to allow the connection. */
export interface HookDecision {
  action: "allow" | "block";
  /** Why the connection is refused. Shown to the user. */
  reason?: string;
  /** Options for ssh. sx checks them, and refuses the list when one is not allowed. */
  ssh_args?: string[];
  /** Leave it out unless you must set it: sx enforces it for this connection. */
  profile?: string;
  /** Leave it out unless you must set it: sx enforces it for this connection. */
  env?: string;
  /** Snippets of this plugin (`<plugin>/<name>`) that this connection must get. The user cannot take them off. */
  snippets?: string[];
}

/** What a plugin can provide. Each one is a capability that the user approves. */
export type Provides = "hosts" | "snippets" | "profiles" | "envs";
