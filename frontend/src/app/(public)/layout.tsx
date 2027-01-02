import type { ReactNode } from "react";
import { ReaderShell } from "../../components/layout/ReaderShell";
import { SearchField } from "../../features/search/SearchField";

export default function PublicLayout({ children }: { children: ReactNode }) {
  return <ReaderShell search={<SearchField />}>{children}</ReaderShell>;
}
