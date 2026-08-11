import { SERVICE_IDS, useServicesStore } from "../../store/services";
import { useUiStore } from "../../store/ui";
import { ServiceBadge } from "../status/ServiceBadge";

export function StatusBar() {
  const statuses = useServicesStore((s) => s.statuses);
  const error = useServicesStore((s) => s.error);
  const logDrawer = useUiStore((s) => s.logDrawer);
  const toggleLogDrawer = useUiStore((s) => s.toggleLogDrawer);

  return (
    <footer className="flex h-7 flex-shrink-0 items-center gap-2 border-t border-zinc-800 bg-zinc-900/80 px-3 backdrop-blur-sm">
      {SERVICE_IDS.map((service) => (
        <ServiceBadge
          key={service}
          service={service}
          status={statuses[service]}
          active={logDrawer === service}
          onClick={() => toggleLogDrawer(service)}
        />
      ))}
      {error && (
        <span className="selectable min-w-0 truncate text-[11px] text-red-400" title={error}>
          {error}
        </span>
      )}
    </footer>
  );
}
