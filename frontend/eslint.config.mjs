import path from "node:path";
import next from "eslint-config-next";

const SRC = path.join(import.meta.dirname, "src");

/** `src/features/<name>/…` → `<name>`; undefined outside the features. */
const featureOf = (file) => /^features\/([^/]+)\//.exec(path.relative(SRC, file).replaceAll(path.sep, "/") + "/")?.[1];

/**
 * A feature is imported by pages (`src/app`) and by itself, nobody else (RELEASE-1 §3):
 * so two people can work on two features without waiting for each other.
 */
const featureBorders = {
  meta: { type: "problem", schema: [], messages: { border: "`{{name}}` belongs to another feature (RELEASE-1 §3)" } },
  create(context) {
    const inSrc = path.relative(SRC, context.filename);
    if (inSrc.startsWith("..") || inSrc.startsWith(`app${path.sep}`)) return {};
    const check = ({ source }) => {
      const from = source?.value;
      if (typeof from !== "string" || !/^(\.|@\/)/.test(from)) return;
      const target = from.startsWith("@/")
        ? path.join(SRC, from.slice(2))
        : path.resolve(path.dirname(context.filename), from);
      const name = featureOf(target);
      if (name && name !== featureOf(context.filename)) {
        context.report({ node: source, messageId: "border", data: { name } });
      }
    };
    return {
      ImportDeclaration: check,
      ImportExpression: check,
      ExportNamedDeclaration: check,
      ExportAllDeclaration: check,
    };
  },
};

// eslint-config-next already bundles @typescript-eslint; adding
// typescript-eslint strict on top redefines the plugin (flat config error).
export default [
  ...next,
  {
    plugins: { vocuc: { rules: { "feature-borders": featureBorders } } },
    rules: {
      "react/no-danger": "error",
      "vocuc/feature-borders": "error",
    },
  },
  { ignores: [".next/**", "node_modules/**", "scripts/fixtures/**"] },
];
