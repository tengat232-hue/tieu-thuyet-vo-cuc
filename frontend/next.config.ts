import path from "node:path";
import type { NextConfig } from "next";

const nextConfig: NextConfig = {
  output: "standalone",
  images: { unoptimized: true },
  cacheHandler: path.join(__dirname, "cache-handler.mjs"),
};

export default nextConfig;
