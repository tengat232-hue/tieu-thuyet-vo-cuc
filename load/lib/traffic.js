export function loadWeights(manifest) {
  const list = manifest?.stories;
  if (!Array.isArray(list) || list.length === 0) {
    throw new Error("manifest.stories must be a non-empty array");
  }
  const sorted = [...list].sort((a, b) => b.weight - a.weight);
  const total = sorted.reduce((acc, s) => acc + s.weight, 0);
  if (!(total > 0)) {
    throw new Error("manifest weights must sum to > 0");
  }
  return sorted.map((s) => ({ slug: s.slug, weight: s.weight / total }));
}

function pickWeighted(bucket, rand) {
  const sum = bucket.reduce((acc, e) => acc + e.weight, 0);
  let target = rand() * sum;
  for (const item of bucket) {
    target -= item.weight;
    if (target <= 0) return item;
  }
  return bucket[bucket.length - 1];
}

export function pickStory(entries, rand = Math.random) {
  const cut = Math.max(1, Math.floor(entries.length * 0.2));
  const popular = entries.slice(0, cut);
  const rare = entries.slice(cut);
  if (rare.length === 0 || rand() < 0.8) {
    return pickWeighted(popular, rand);
  }
  return pickWeighted(rare, rand);
}

export function requireBasicAuth(env) {
  if (!env?.BASIC_AUTH) {
    throw new Error("BASIC_AUTH is required");
  }
  return env.BASIC_AUTH;
}

export const botScenario = {
  executor: "constant-arrival-rate",
  rate: 5,
  timeUnit: "1s",
  duration: "5m",
  preAllocatedVUs: 10,
};
