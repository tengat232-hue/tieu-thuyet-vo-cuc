import { serverApi } from "../../lib/api/server";
import { cachePage } from "../../lib/cache-page";
import { tags } from "../../lib/cache-tags";
import { AnnouncementBar } from "./AnnouncementBar";

const HERE = "https://vocuc.invalid";

/** Only a path of our own site or https. */
function goodLink(link: string | null | undefined): string | null {
  if (!link) return null;
  try {
    const url = new URL(link, HERE);
    if (link.startsWith("/") ? url.origin === HERE : url.protocol === "https:") return link;
  } catch {
    // Not an address.
  }
  return null;
}

async function load() {
  try {
    const result = await serverApi.get("/api/v1/announcement", {}, { tags: [] });
    return result.ok && typeof result.data?.text === "string" ? result.data : null;
  } catch {
    return null; // no API address: the page is more important
  }
}

export async function Announcement() {
  const banner = await load();
  await cachePage({ tags: [tags.announcement], revalidate: false });
  return banner ? <AnnouncementBar text={banner.text} link={goodLink(banner.link)} endsAt={banner.endsAt} /> : null;
}
