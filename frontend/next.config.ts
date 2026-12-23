import path from "node:path";
import type { NextConfig } from "next";

const nextConfig: NextConfig = {
  output: "standalone",
  images: { unoptimized: true },
  cacheHandler: path.join(process.cwd(), "cache-handler.mjs"),
};

export default nextConfig;
