// The load plan as data (ROADMAP §2.2). No import: both k6 and Node load this file.

/** A reader thinks this long after each page: uniform, in seconds. */
export const THINK_SECONDS = [20, 90];
/** Chapters that a reader opens after a story page: uniform, whole numbers. */
export const CHAPTERS = [1, 5];
/** How often each scenario is run before it is judged. */
export const RUNS = { l1: 3, l2: 1, l3: 1, l4: 1, l5: 1, l6: 1 };

const PAGES_UNDER_800_MS = { "http_req_duration{type:page}": ["p(95)<800"] };

const common = {
  discardResponseBodies: true,
  // A redirect could lead to another server, even to production: it counts as a failed request instead.
  maxRedirects: 0,
  // setup() asks the API about every story; from another continent that takes a while.
  setupTimeout: "5m",
};

/** Closed model: readers think far longer than a page takes, so a slow server hardly lowers their load. */
const readers = (target) => ({
  executor: "ramping-vus",
  exec: "reader",
  startVUs: 0,
  stages: [
    { duration: "2m", target },
    { duration: "10m", target },
  ],
});

/** Crawlers: one page per second, whatever the server does. */
const bots = {
  executor: "constant-arrival-rate",
  exec: "bot",
  rate: 1,
  timeUnit: "1s",
  duration: "12m",
  preAllocatedVUs: 10,
  maxVUs: 50,
};

/** The k6 options of each scenario. */
export const PLAN = {
  l1: {
    ...common,
    scenarios: { readers: readers(300), bots },
    thresholds: { ...PAGES_UNDER_800_MS, http_req_failed: ["rate<0.001"] },
  },
  l2: { ...common, scenarios: { readers: readers(1000), bots } },
  l3: {
    ...common,
    scenarios: {
      cold: {
        executor: "ramping-arrival-rate",
        exec: "cold",
        startRate: 1, // per second
        stages: [{ duration: "5m", target: 30 }],
        preAllocatedVUs: 50,
        maxVUs: 400,
      },
    },
  },
  l4: {
    ...common,
    // setup() waits for PUBLISH_AT, at most MAX_WAIT_SECONDS (traffic.js).
    setupTimeout: "30m",
    scenarios: {
      spike: {
        executor: "ramping-arrival-rate",
        exec: "spike",
        startRate: 75, // per second
        stages: [
          { duration: "20s", target: 75 },
          { duration: "20s", target: 15 },
          { duration: "20s", target: 15 },
        ],
        preAllocatedVUs: 200,
        maxVUs: 750,
      },
    },
    thresholds: PAGES_UNDER_800_MS,
  },
  l5: {
    ...common,
    scenarios: {
      beacons: {
        executor: "constant-arrival-rate",
        exec: "beacon",
        // 3 × 1,000 readers / 720 s = 4.17 per second; k6 takes only whole numbers.
        rate: 25,
        timeUnit: "6s",
        duration: "10m",
        preAllocatedVUs: 20,
        maxVUs: 100,
      },
    },
  },
  l6: {
    ...common,
    scenarios: { readers: { executor: "constant-vus", exec: "reader", vus: 300, duration: "10m" } },
  },
};

const mean = ([low, high]) => (low + high) / 2;

/** "90s" or "10m", the two forms used above. */
const seconds = (duration) => parseInt(duration, 10) * (duration.endsWith("m") ? 60 : 1);

/** Readers × seconds at the full number of readers. The ramp is not judged, so it does not count. */
function readerSeconds({ vus, duration, stages }) {
  if (vus) return vus * seconds(duration);
  return stages.reduce((sum, s, i) => (s.target === stages[i - 1]?.target ? sum + s.target * seconds(s.duration) : sum), 0);
}

/** Requests that an open scenario starts. The rates of the stages are per second. */
function arrivals({ rate, startRate, timeUnit, duration, stages }) {
  if (rate) return (rate / seconds(timeUnit)) * seconds(duration);
  let from = startRate;
  let sum = 0;
  for (const s of stages) {
    sum += ((from + s.target) / 2) * seconds(s.duration);
    from = s.target;
  }
  return sum;
}

function samplesPerRun({ readers: closed, spike, cold, beacons }) {
  if (beacons) return { reads: arrivals(beacons) };
  if (spike) return { chapter: arrivals(spike) };
  if (cold) return { story: 0, chapter: arrivals(cold) };
  const views = readerSeconds(closed) / mean(THINK_SECONDS);
  const story = views / (1 + mean(CHAPTERS));
  return { story, chapter: views - story };
}

/**
 * Expected samples over all runs, per endpoint, from the k6 options themselves.
 * The pages of the bots have their own endpoint, `bot`, and are not judged.
 */
export function plannedSamples(name) {
  return Object.fromEntries(Object.entries(samplesPerRun(PLAN[name].scenarios)).map(([k, n]) => [k, n * RUNS[name]]));
}
