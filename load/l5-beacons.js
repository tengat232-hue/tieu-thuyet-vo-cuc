export const options = {
  scenarios: {
    beacons: {
      executor: "constant-arrival-rate",
      rate: 20,
      timeUnit: "1s",
      duration: "60s",
      preAllocatedVUs: 50,
    },
  },
  thresholds: {
    "http_req_duration{endpoint:/api/v1/reads}": ["p(95)<5"],
  },
};
export const summaryPath = "summary.json";
export default function () {}
