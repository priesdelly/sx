// A plugin for the tests. The variables, or the argument `msgpack`, choose how it runs.
import { PluginError, definePlugin, runStdio, serveWebSocket } from "../../src/index.ts";

const plugin = definePlugin({
  name: "test.plugin",
  version: "1.2.3",
  provides: ["hosts", "snippets"],
  encoding: process.env["ENCODING"] === "msgpack" || process.argv[2] === "msgpack" ? "msgpack" : "json",
  async sync({ hosts, fresh }) {
    console.log("a log line that must not reach stdout");
    return {
      hosts: [...hosts, { alias: "added", hostname: fresh ? "fresh" : "cached", port: undefined, tags: ["t"] }],
      snippets: [{ name: "hello", content: "echo hi\n" }],
    };
  },
  beforeConnect({ host }) {
    if (host === "bad") {
      return {
        action: "block",
        reason: "no",
      };
    }
    if (host === "boom") throw new PluginError("denied by rule", "denied");
    if (host === "crash") throw new Error("oops");
    return {
      action: "allow",
      ssh_args: ["-o", "ServerAliveInterval=30"],
    };
  },
});

if (process.env["SERVE"] === "ws") {
  const token = process.env["TOKEN"];
  const server = await serveWebSocket(plugin, { port: 0, ...(token ? { token } : {}) });
  console.error(`port ${server.port}`);
} else {
  await runStdio(plugin);
}
