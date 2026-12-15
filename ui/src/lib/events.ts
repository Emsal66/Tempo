import { type QueryClient, useQueryClient } from "@tanstack/react-query";
import { useEffect } from "react";
import { events, type Navigate } from "../bindings";
import { isSettingsSection, type Page, useNav } from "../state/nav";
import { queryKeys } from "./ipc";

/**
 * Applies a navigation requested by the shell (toast click or `mornfold://` link, D-08): warm via
 * the Navigate event, cold via the `ui_ready` result. `route` is a closed enum; an unknown section
 * id is dropped, so the page opens at the top (T-01-15-01).
 */
export function applyNavigate(nav: Navigate, queryClient: QueryClient): void {
  const page: Page = nav.route === "settings" ? "settings" : "status";
  const section = page === "settings" && isSettingsSection(nav.section) ? nav.section : undefined;
  useNav.getState().goTo(page, section);

  // The toast's "Sessize al" button mutes on the Rust side (saved before it navigates here), and
  // nothing else tells React Query that the sound settings changed (D-10, smoke S-6(c)).
  if (section === "notifications") {
    void queryClient.invalidateQueries({ queryKey: queryKeys.sound });
  }
}

/**
 * Subscribes once (mounted in App) to the shell's StatusChanged event and writes each snapshot
 * into the `status` query, so Durum updates live after every scheduler tick without polling.
 * It also refetches the sound settings, so a mute done while Bildirimler is already open appears
 * (only active queries refetch, so this costs nothing when Bildirimler is not mounted).
 */
export function useStatusEvents(): void {
  const queryClient = useQueryClient();

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    events.statusChanged
      .listen((event) => {
        queryClient.setQueryData(queryKeys.status, event.payload);
        void queryClient.invalidateQueries({ queryKey: queryKeys.sound });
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

/** Subscribes once (mounted in App) to the shell's Navigate event (warm toast activation). */
export function useNavigateEvents(): void {
  const queryClient = useQueryClient();

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;

    events.navigate
      .listen((event) => applyNavigate(event.payload, queryClient))
      .then((stop) => {
        if (disposed) stop();
        else unlisten = stop;
      })
      .catch((error: unknown) => console.error("navigate events unavailable", error));

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [queryClient]);
}
