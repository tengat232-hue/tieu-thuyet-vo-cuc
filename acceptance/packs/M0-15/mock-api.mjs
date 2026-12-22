// Mock of the public API for the page packs (M0-15, M0-16). Protected (ADR-048): do not edit.
//
// Port MOCK_API_PORT: the API the web server calls. Every /api/ request is counted.
// Port MOCK_FRONT_PORT (optional): a same-origin front, like nginx: /api/ goes to the
// mock, everything else to the web server.
import http from "node:http";

const state = { responses: {}, down: false, calls: {}, cookies: 0, reads: [] };

function envelope(code) {
  return { error: { code, message: code, requestId: "mock-request" } };
}

function send(res, status, body) {
  res.writeHead(status, {
    "content-type": "application/json",
    // The real API sends these; page caching must not depend on them.
    "cache-control": status === 200 ? "public, s-maxage=60" : "public, s-maxage=30",
  });
  res.end(body === undefined ? "" : JSON.stringify(body));
}

function readBody(req) {
  return new Promise((resolve) => {
    const chunks = [];
    req.on("data", (c) => chunks.push(c));
    req.on("end", () => resolve(Buffer.concat(chunks).toString("utf8")));
  });
}

async function api(req, res) {
  const path = decodeURIComponent(new URL(req.url, "http://mock").pathname);
  if (path === "/_mock/state") return send(res, 200, state);
  if (path === "/_mock/set") {
    const patch = JSON.parse(await readBody(req));
    Object.assign(state.responses, patch.responses ?? {});
    for (const key of patch.remove ?? []) delete state.responses[key];
    if (patch.down !== undefined) state.down = patch.down;
    return send(res, 200, {});
  }
  if (req.method === "POST" && path === "/api/v1/reads") {
    state.reads.push(JSON.parse(await readBody(req)));
    res.writeHead(204);
    return res.end();
  }
  state.calls[path] = (state.calls[path] ?? 0) + 1;
  if (req.headers.cookie) state.cookies += 1;
  if (state.down) return send(res, 503, envelope("server.not_ready"));
  const body = state.responses[path];
  if (body) return send(res, 200, body);
  const code = path.includes("/chapters/") ? "catalog.chapter_not_found" : "catalog.story_not_found";
  return send(res, 404, envelope(code));
}

function front(req, res) {
  if (req.url.startsWith("/api/v1/")) return void api(req, res);
  const upstream = http.request(
    { host: "127.0.0.1", port: process.env.MOCK_WEB_PORT, path: req.url, method: req.method, headers: req.headers },
    (up) => {
      res.writeHead(up.statusCode ?? 502, up.headers);
      up.pipe(res);
    },
  );
  upstream.on("error", () => {
    res.writeHead(502);
    res.end();
  });
  req.pipe(upstream);
}

if (process.env.MOCK_FRONT_PORT) {
  http.createServer(front).listen(Number(process.env.MOCK_FRONT_PORT), "127.0.0.1");
}
http.createServer((req, res) => void api(req, res)).listen(Number(process.env.MOCK_API_PORT), "127.0.0.1");
