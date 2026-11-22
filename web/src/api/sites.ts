// The caller's site list (`GET /api/sites`), shared by the picker and shell.

import { useQuery } from "@tanstack/react-query";

import { api, type SiteListItem } from "./client";
import { keys } from "./keys";

export function useSites() {
  return useQuery({
    queryKey: keys.sites(),
    queryFn: ({ signal }) => api.get<SiteListItem[]>("/api/sites", { signal }),
  });
}
