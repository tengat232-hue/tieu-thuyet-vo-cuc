export function percentileIntervalRanks(n, p = 0.95) {
  const sd = Math.sqrt(n * p * (1 - p));
  return [
    Math.max(1, Math.floor(n * p - 1.96 * sd)),
    Math.min(n, Math.ceil(n * p + 1.96 * sd)),
  ];
}

function rankValue(sorted, rank1Based) {
  return sorted[Math.min(sorted.length - 1, Math.max(0, rank1Based - 1))];
}

export function evaluateStage(samplesMs, barMs, p = 0.95) {
  const sorted = [...samplesMs].sort((a, b) => a - b);
  const n = sorted.length;
  if (n === 0) {
    return {
      n: 0,
      p50: 0,
      p95: 0,
      p99: 0,
      p99OverP50: 0,
      interval: { low: 0, high: 0, lowRank: 0, highRank: 0 },
      pass: false,
      reason: "requires at least 2000 samples",
    };
  }
  const [lowRank, highRank] = percentileIntervalRanks(n, p);
  const low = rankValue(sorted, lowRank);
  const high = rankValue(sorted, highRank);
  const p50 = rankValue(sorted, Math.ceil(0.5 * n));
  const p95 = rankValue(sorted, Math.ceil(0.95 * n));
  const p99 = rankValue(sorted, Math.ceil(0.99 * n));
  const p99OverP50 = p50 > 0 ? p99 / p50 : 0;
  if (n < 2000) {
    return {
      n,
      p50,
      p95,
      p99,
      p99OverP50,
      interval: { low, high, lowRank, highRank },
      pass: false,
      reason: `need >= 2000 samples, got ${n}`,
    };
  }
  return {
    n,
    p50,
    p95,
    p99,
    p99OverP50,
    interval: { low, high, lowRank, highRank },
    pass: high < barMs,
    reason: high < barMs ? undefined : `p95 upper bound ${high} >= ${barMs}`,
  };
}
