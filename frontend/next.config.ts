import path from "node:path";
import type { NextConfig } from "next";

const nextConfig: NextConfig = {
  output: "standalone",
  images: { unoptimized: true },
  cacheHandler: path.join(__dirname, "cache-handler.mjs"),
  // The browser calls same-origin /api/v1 (ADR-007). In production nginx
  // routes that to the API before Next.js sees it; without nginx (local
  // demo) this rewrite does the same when the internal API URL is set.
  async rewrites() {
    const base = process.env.VOCUC_INTERNAL_API_URL;
    if (!base) return [];
    const origin = base.replace(/(\/api\/v1)?\/*$/, "");
    return [{ source: "/api/v1/:path*", destination: `${origin}/api/v1/:path*` }];
  },
};

export default nextConfig;
