import { useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { events } from "../bindings";
import { queryKeys } from "./ipc";

/**
 * Subscribes once (mounted in App) to the shell's StatusChanged event and writes each snapshot
 * into the `status` query, so Durum updates live after every scheduler tick without polling.
 */
export function useStatusEvents(): void {
  const queryClient = useQueryClient();

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    events.statusChanged
      .listen((event) => {
        queryClient.setQueryData(queryKeys.status, event.payload);
      })
      .then((stop) => {
        // Unmounted before the listener was registered: remove it right away.
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch((error: unknown) => console.error("status events unavailable", error));

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [queryClient]);
}
