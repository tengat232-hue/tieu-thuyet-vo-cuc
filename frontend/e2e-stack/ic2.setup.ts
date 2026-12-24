/** Starts the stack and a small front server for IC-2. Protected (ADR-048): do not edit. */
import http from "node:http";
import { down, seed, up } from "./stack";

const API = 8121;
const WEB = 3121;
const FRONT = 3122;

/** What nginx does on the site: one address, `/api/v1/` to the API and the rest to the web server. */
function front(req: http.IncomingMessage, res: http.ServerResponse): void {
  const port = req.url?.startsWith("/api/v1/") ? API : WEB;
  const upstream = http.request(
    { host: "127.0.0.1", port, path: req.url, method: req.method, headers: req.headers },
    (answer) => {
      res.writeHead(answer.statusCode ?? 502, answer.headers);
      answer.pipe(res);
    },
  );
  upstream.on("error", () => res.writeHead(502).end());
  req.pipe(upstream);
}

export default async function setup(): Promise<() => Promise<void>> {
  const server = http.createServer(front);
  const stop = async () => {
    server.closeAllConnections();
    await new Promise((resolve) => server.close(resolve));
    down();
  };
  await new Promise<void>((resolve) => server.listen(FRONT, "127.0.0.1", resolve));
  try {
    up({ api: API, web: WEB }, `http://127.0.0.1:${FRONT}`);
    seed("--stories", "8", "--chapters", "3", "--words", "400");
  } catch (error) {
    await stop();
    throw error;
  }
  return stop;
}
