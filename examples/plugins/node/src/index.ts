// An example plugin for sx: it adds one host and one snippet.
//
// sx starts this program and talks to it with one JSON message per line, on stdin and stdout.
// Add it with:  sx plugin add example -- node /path/to/example-plugin-node/src/index.ts
// Then turn it on with:  sx plugin enable example
// Node 22.18 or later runs the TypeScript file as it is. `npm install` and `npm run check` type-check it.
// The guide is docs/plugins.md in the sx repository.
import { createInterface } from "node:readline";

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

function reply(id: number, body: object): void {
  console.log(JSON.stringify({ v: 1, id, ...body }));
}

createInterface({ input: process.stdin }).on("line", (line) => {
  let msg: Request;
  try {
    msg = JSON.parse(line) as Request;
  } catch {
    return;
  }
  switch (msg.type) {
    case "hello":
      reply(msg.id, { type: "hello", protocol: 1, name: "example", version: "1.0.0", caps: ["hosts", "snippets"], transports: ["stdio"] });
      break;
    case "hosts": {
      // sx sends the list as it is. The plugin answers with the list it wants,
      // so it sends back every host it got, and adds its own.
      const hosts = (msg.hosts ?? []).filter((h) => h.alias !== HOST.alias);
      reply(msg.id, { type: "hosts", hosts: [...hosts, HOST] });
      break;
    }
    case "snippets":
      reply(msg.id, { type: "snippets", snippets: [SNIPPET] });
      break;
    default:
      reply(msg.id, { type: "error", code: "unsupported", message: "unknown request" });
  }
});
