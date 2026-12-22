/** Load plan of L1–L6 (ROADMAP §2.2, ALGORITHMS-MATH §14). Plain data: no k6 import. */
export const THINK_SECONDS = [20, 90];
export const CHAPTERS = [1, 5];
export const RUNS = { l1: 3, l2: 1, l3: 1, l4: 1, l5: 1, l6: 1 };

const mean = ([a, b]) => (a + b) / 2;
const HOLD_SECONDS = 600;
const PAGE_BAR = { "http_req_duration{type:page}": ["p(95)<800"] };

const readers = (target, ramp) => ({
  executor: "ramping-vus",
  exec: "readers",
  startVUs: 0,
  stages: [
    { duration: ramp, target },
    { duration: `${HOLD_SECONDS}s`, target },
  ],
});
/** 10% on top of the readers' page views. */
const bots = (vus) => ({
  executor: "constant-arrival-rate",
  exec: "bots",
  rate: Math.ceil((vus / mean(THINK_SECONDS)) * 6),
  timeUnit: "60s",
  duration: `${HOLD_SECONDS}s`,
  preAllocatedVUs: 20,
});

export const PLAN = {
  l1: {
    scenarios: { readers: readers(300, "2m"), bots: bots(300) },
    thresholds: { ...PAGE_BAR, http_req_failed: ["rate<0.001"] },
  },
  l2: { scenarios: { readers: readers(1000, "10m"), bots: bots(1000) } },
  l3: {
    scenarios: {
      cold: { executor: "constant-arrival-rate", exec: "cold", rate: 20, duration: "3m", preAllocatedVUs: 200 },
    },
  },
  l4: {
    scenarios: {
      spike: {
        executor: "ramping-arrival-rate",
        exec: "spike",
        startRate: 50,
        timeUnit: "1s",
        stages: [
          { duration: "20s", target: 60 },
          { duration: "40s", target: 26 },
        ],
        preAllocatedVUs: 500,
      },
    },
    thresholds: PAGE_BAR,
  },
  l5: {
    scenarios: {
      beacons: {
        executor: "constant-arrival-rate",
        exec: "beacons",
        rate: 25,
        timeUnit: "6s",
        duration: "10m",
        preAllocatedVUs: 50,
      },
    },
  },
  l6: { scenarios: { readers: readers(300, "2m") } },
};

export function plannedSamples(name) {
  if (name === "l4") return { chapter: 20 * 55 + 40 * 43 };
  if (name === "l5") return { reads: (25 / 6) * 600 };
  const target = Math.max(...(PLAN[name].scenarios.readers?.stages ?? []).map((s) => s.target));
  const views = (target / mean(THINK_SECONDS)) * HOLD_SECONDS * RUNS[name];
  const perVisit = 1 + mean(CHAPTERS);
  return { story: views / perVisit, chapter: (views * mean(CHAPTERS)) / perVisit };
}
