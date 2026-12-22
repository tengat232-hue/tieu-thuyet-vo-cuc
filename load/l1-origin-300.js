export const options = {
  stages: [{ duration: "2m", target: 300 }],
  thresholds: {
    "http_req_duration{type:page}": ["p(95)<800"],
    http_req_failed: ["rate<0.001"],
  },
};
export default function () {}
