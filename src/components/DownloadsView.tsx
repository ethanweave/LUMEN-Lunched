import type { Instance } from "../types";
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
  return (
    <VanillaDownloadsView
      selectedInstance={selectedInstance}
      onOpenInstances={onOpenInstances}
      onNotify={onNotify}
    />
  );
}
