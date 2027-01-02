// Mock API and front of the reader tests (UI-04). Protected (ADR-048): do not edit.
//
// API_PORT: the API that the web server asks for chapters, and the door of the tests (/_t/).
// FRONT_PORT: what the browser sees, like nginx. Each request is recorded; /api/ gets the
// planned answer, and a request that nobody planned is remembered as such.
import http from "node:http";

const fresh = () => ({ answers: {}, log: [], unplanned: [], csp: null });
const chapters = {};
let state = fresh();

const always = {
  "POST /api/v1/reads": { status: 204 },
  "POST /api/v1/presence": { status: 204 },
};

function json(res, status, body) {
  res.writeHead(status, { "content-type": "application/json" });
  res.end(body === undefined ? "" : JSON.stringify(body));
}

const failure = (code) => ({ error: { code, message: code, requestId: "mock-request" } });

async function text(req) {
  const chunks = [];
  for await (const chunk of req) chunks.push(chunk);
  return Buffer.concat(chunks).toString("utf8");
}

async function inside(req, res) {
  const path = new URL(req.url, "http://mock").pathname;
  if (path === "/_t/log") return json(res, 200, { log: state.log, unplanned: state.unplanned });
  if (path === "/_t/reset") {
    state = fresh();
    return json(res, 200, {});
  }
  if (path === "/_t/set") {
    const patch = JSON.parse(await text(req));
    Object.assign(chapters, patch.chapters ?? {});
    Object.assign(state.answers, patch.answers ?? {});
    if (patch.csp !== undefined) state.csp = patch.csp;
    return json(res, 200, {});
  }
  const chapter = chapters[path];
  return chapter ? json(res, 200, chapter) : json(res, 404, failure("catalog.chapter_not_found"));
}

async function front(req, res) {
  const url = new URL(req.url, "http://mock");
  const body = await text(req);
  const entry = {
    method: req.method,
    path: url.pathname,
    query: Object.fromEntries(url.searchParams),
    body: body && url.pathname.startsWith("/api/") ? JSON.parse(body) : undefined,
    csrf: req.headers["x-csrf-token"] ?? null,
  };
  state.log.push(entry);
  if (url.pathname.startsWith("/api/v1/")) {
    const key = `${req.method} ${url.pathname}`;
    const cursor = url.searchParams.get("cursor");
    const answer = state.answers[cursor ? `${key}?cursor=${cursor}` : key] ?? always[key];
    if (!answer) {
      state.unplanned.push(key);
      return json(res, 500, failure("internal.error"));
    }
    return json(res, answer.status, answer.status >= 400 ? failure(answer.code ?? "internal.error") : answer.json);
  }
  const csp = state.csp;
  const upstream = http.request(
    { host: "127.0.0.1", port: process.env.WEB_PORT, path: req.url, method: req.method, headers: req.headers },
    (up) => {
      res.writeHead(up.statusCode ?? 502, csp ? { ...up.headers, "content-security-policy": csp } : up.headers);
      up.pipe(res);
    },
  );
  upstream.on("error", () => {
    res.writeHead(502);
    res.end();
  });
  upstream.end(body);
}

http.createServer((req, res) => void inside(req, res)).listen(Number(process.env.API_PORT), "127.0.0.1");
http.createServer((req, res) => void front(req, res)).listen(Number(process.env.FRONT_PORT), "127.0.0.1");
