import next from "eslint-config-next";
import tseslint from "typescript-eslint";

export default [
  ...next,
  ...tseslint.configs.strict,
  {
    rules: {
      "react/no-danger": "error",
    },
  },
  { ignores: [".next/**", "node_modules/**"] },
];
