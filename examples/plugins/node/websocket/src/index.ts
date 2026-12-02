// An example plugin for sx that is a WebSocket server: it adds one host and one snippet.
//
// sx connects to this server for each run and sends one JSON message in each text frame.
// Start it with:  npm install, then  npm start
// Then add it with:  sx plugin add example --url ws://127.0.0.1:8765
// And turn it on with:  sx plugin enable example
// To ask for a token, start the server with PLUGIN_TOKEN set, and add the plugin with --token-env.
// Node 22.18 or later runs the TypeScript file as it is. `npm run check` type-checks it.
// The guide is docs/plugins.md in the sx repository.
import type { IncomingMessage } from "node:http";
import { WebSocketServer } from "ws";

interface Host {
  alias: string;
  hostname?: string;
  user?: string;
  port?: number;
  tags?: string[];
  meta?: Record<string, string>;
}

interface Request {
  id: number;
  type: string;
  hosts?: Host[];
}

const HOST: Host = {
  alias: "example1",
  hostname: "192.0.2.10",
  user: "admin",
  tags: ["example"],
  meta: { note: "added by the example plugin" },
};
const SNIPPET = { name: "example-hello", content: "alias hello='echo hello from the example plugin'\n" };
const TOKEN = process.env["PLUGIN_TOKEN"];
const PORT = Number(process.env["PORT"] ?? "8765");

function answer(msg: Request): object {
  switch (msg.type) {
    case "hello":
      return { type: "hello", protocol: 1, name: "example.node-websocket", version: "1.0.0", caps: ["hosts", "snippets"], transports: ["websocket"] };
    case "sync": {
      // sx sends the list as it is. The plugin answers with the list it wants,
      // so it sends back every host it got, and adds its own. It answers with its
      // snippets in the same message.
      const hosts = (msg.hosts ?? []).filter((h) => h.alias !== HOST.alias);
      return { type: "sync", hosts: [...hosts, HOST], snippets: [SNIPPET] };
    }
    default:
      return { type: "error", code: "unsupported", message: "unknown request" };
  }
}

// The server listens on this machine only. sx sends the token in the request that opens the connection.
const server = new WebSocketServer({
  host: "127.0.0.1",
  port: PORT,
  verifyClient: (info: { req: IncomingMessage }) => TOKEN === undefined || info.req.headers.authorization === `Bearer ${TOKEN}`,
});

server.on("connection", (socket) => {
  socket.on("message", (data, isBinary) => {
    if (isBinary) return;
    let msg: Request;
    try {
      msg = JSON.parse(data.toString()) as Request;
    } catch {
      return;
    }
    socket.send(JSON.stringify({ v: 1, id: msg.id, ...answer(msg) }));
  });
});

console.error(`listening on ws://127.0.0.1:${PORT}`);
