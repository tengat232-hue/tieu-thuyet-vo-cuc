import type { ReactNode } from "react";
import { SETTINGS_SCRIPT } from "../../features/reader-settings/settings-script";
import "./reader.css";

/** The script comes first: it sets theme and size before anything is drawn. */
export default function ReaderLayout({ children }: { children: ReactNode }) {
  return (
    <>
      <script>{SETTINGS_SCRIPT}</script>
      {children}
    </>
  );
}
