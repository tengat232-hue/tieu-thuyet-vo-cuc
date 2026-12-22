export const options = {
  scenarios: {
    spike: {
      executor: "ramping-arrival-rate",
      startRate: 1,
      timeUnit: "1s",
      preAllocatedVUs: 100,
      stages: [{ duration: "60s", target: 50 }],
    },
  },
  thresholds: {
    "http_req_duration{type:page}": ["p(95)<800"],
  },
};
export const publishAt = __ENV?.PUBLISH_AT ?? "";
export default function () {}
