import next from "eslint-config-next";

// eslint-config-next already bundles @typescript-eslint; adding
// typescript-eslint strict on top redefines the plugin (flat config error).
export default [
  ...next,
  {
    rules: {
      "react/no-danger": "error",
    },
  },
  { ignores: [".next/**", "node_modules/**", "scripts/fixtures/**"] },
];
