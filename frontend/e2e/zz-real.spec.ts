// TEMPORARY: the "run for real" step of M0-35 on the stack of `just up-full`. Reverted before the PR is ready.
import { spawnSync } from "node:child_process";
import { setTimeout as sleep } from "node:timers/promises";
import { test } from "@playwright/test";
import { apiRequests, compose, down, run, up } from "../e2e-stack/stack";

const env = ["compose", "--env-file", "../.env.full", "-f", "../deploy/compose.yml"];
const sh = (cmd: string) => {
  const p = spawnSync("bash", ["-c", cmd], { encoding: "utf8" });
  console.log(`$ ${cmd}\n${p.stdout}${p.stderr}`);
};
const home = () => sh(`curl -si http://127.0.0.1:3131/ | sed 's/<script.*//' | grep -aoE '^HTTP.*|^(Cache-Control|x-nextjs-cache):.*|<h2.*</section>' | sed -E 's/ class="[^"]*"//g'`);
const list = () => sh(`curl -si http://127.0.0.1:8131/api/v1/stories | grep -iE '^(HTTP|cache-control|\\{)'`);

test("real", async ({}, info) => {
  test.skip(info.project.name !== "laptop-1440");
  test.setTimeout(1_100_000);
  try {
    up({ api: 8131, web: 3131 }, "http://127.0.0.1:3131");
    list();
    home();
    await sleep(11_000);
    home(); await sleep(2_000); home();
    for (const [title, author] of [["Truyện Kiều", "Nguyễn Du"], ["Số Đỏ", "Vũ Trọng Phụng"]]) {
      const args = ["add-story", "--title", title, "--author", author, "--chapter-title", "Mở đầu", "--file", "-"];
      const p = spawnSync("docker", [...env, "exec", "-T", "api", "vocuc", ...args], { input: "Trăm năm trong cõi người ta.", encoding: "utf8" });
      console.log(`$ vocuc ${args.join(" ")}\n${p.stdout}${p.stderr}`);
      await sleep(8_000);
      list(); home(); home();
    }
    console.log("API requests:", JSON.stringify((await apiRequests()).map((r) => `${r.route} ${r.status}`)));
    compose(["stop", "api"]);
    await sleep(62_000);
    home(); await sleep(6_000); home(); await sleep(35_000);
    console.log(run("docker", ["ps", "-a", "--format", "{{.Names}} {{.Status}}"]));
    console.log(compose(["logs", "--no-color", "--no-log-prefix", "--tail", "5", "web"]));
    compose(["start", "api"]);
    await sleep(25_000);
    home(); await sleep(2_000); home();
  } finally {
    down();
  }
});
