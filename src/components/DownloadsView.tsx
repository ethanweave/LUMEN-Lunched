import { useState } from "react";
import type { Instance } from "../types";
import { CuratedDownloadsView } from "./CuratedDownloadsView";
import type { DownloadMode } from "./DownloadModeSwitch";
import { VanillaDownloadsView } from "./VanillaDownloadsView";

interface DownloadsViewProps {
  selectedInstance: Instance | null;
  onOpenInstances: () => void;
  onNotify: (message: string, detail?: string) => void;
}

export function DownloadsView({
  selectedInstance,
  onOpenInstances,
  onNotify,
}: DownloadsViewProps) {
  const [mode, setMode] = useState<DownloadMode>("vanilla");

  if (mode === "curated") {
    return (
      <CuratedDownloadsView
        onNotify={onNotify}
        onSwitchToVanilla={() => setMode("vanilla")}
      />
    );
  }

  return (
    <VanillaDownloadsView
      selectedInstance={selectedInstance}
      onOpenInstances={onOpenInstances}
      onSwitchToCurated={() => setMode("curated")}
      onNotify={onNotify}
    />
  );
}
