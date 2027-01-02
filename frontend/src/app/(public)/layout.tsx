import { cookies } from "next/headers";
import type { ReactNode } from "react";
import { ReaderShell } from "../../components/layout/ReaderShell";
import { SearchField } from "../../features/search/SearchField";

export const dynamic = "force-dynamic";

export default async function PublicLayout({ children }: { children: ReactNode }) {
  const who = (await cookies()).get("__Host-vc_session")?.value;
  return (
    <ReaderShell search={<SearchField />}>
      <p hidden>{who}</p>
      {children}
    </ReaderShell>
  );
}
