import type { ReactElement } from "react";
import { AppProvider, useApp, type Page } from "./lib/app";
import { I18nProvider, type Lang } from "./i18n";
import { Shell } from "./components/Shell";
import { UpdatesProvider } from "./components/Updates";
import RecoveryCenter from "./pages/RecoveryCenter";
import RecycleBin from "./pages/RecycleBin";
import { Dashboard, Drives, History, Recovered } from "./pages/Overview";
import { Carving, DeepScan, Health, Imaging, Integrity, Metadata, Partitions } from "./pages/Tools";
import { About, Plugins, Reports, Sessions, Settings } from "./pages/Manage";

const pages: Record<Exclude<Page, "recovery">, () => ReactElement> = {
  dashboard: Dashboard,
  drives: Drives,
  recovered: Recovered,
  history: History,
  recyclebin: RecycleBin,
  deep: DeepScan,
  partitions: Partitions,
  carving: Carving,
  imaging: Imaging,
  health: Health,
  integrity: Integrity,
  metadata: Metadata,
  reports: Reports,
  plugins: Plugins,
  sessions: Sessions,
  settings: Settings,
  about: About,
};

function Router() {
  const { page } = useApp();
  const Current = page === "recovery" ? null : pages[page];
  return (
    <Shell>
      {/* The Recovery center stays mounted so a running scan keeps its live view. */}
      <div hidden={page !== "recovery"}>
        <RecoveryCenter />
      </div>
      {Current && <Current key={page} />}
    </Shell>
  );
}

export default function App({ lang }: { lang?: Lang }) {
  return (
    <I18nProvider lang={lang}>
      <AppProvider>
        <UpdatesProvider>
          <Router />
        </UpdatesProvider>
      </AppProvider>
    </I18nProvider>
  );
}
