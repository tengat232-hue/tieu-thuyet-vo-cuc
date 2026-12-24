// Mutation tests of the load test code (ADR-047); how to run them: README.md. CI covers only frontend/.
export default {
  testRunner: "command",
  commandRunner: { command: "node --test test/m0_23.test.mjs && node --test test/acceptance_m0_23.test.mjs" },
  mutate: ["verdict.mjs", "lib/*.js"],
  plugins: [],
  reporters: ["clear-text"],
  timeoutMS: 60_000,
  thresholds: { high: 100, low: 100, break: 100 },
};
