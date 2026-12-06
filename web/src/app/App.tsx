import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { useState, type ReactNode } from "react";
import { BrowserRouter } from "react-router";

import { TooltipProvider } from "@/components/ui/tooltip";

import { ApiError } from "../api/client";
import { AuthProvider } from "../api/auth";
import { DemoBanner } from "../demo/DemoBanner";
import { DEMO } from "../demo/mode";
import { AppRoutes } from "./routes";

export function makeQueryClient(): QueryClient {
  return new QueryClient({
    defaultOptions: {
      queries: {
        // Client errors (401/403/404/422) will not fix themselves.
        retry: (failures, error) =>
          failures < 2 && !(error instanceof ApiError && error.status >= 400 && error.status < 500),
        refetchOnWindowFocus: true,
      },
    },
  });
}

/** Server state, sign-in and shared tooltip timing; must sit inside a router. */
export function AppProviders({ client, children }: { client?: QueryClient; children: ReactNode }) {
  const [fallback] = useState(makeQueryClient);
  return (
    <QueryClientProvider client={client ?? fallback}>
      <AuthProvider>
        <TooltipProvider>
          {DEMO && <DemoBanner />}
          {children}
        </TooltipProvider>
      </AuthProvider>
    </QueryClientProvider>
  );
}

/** The router's base: "/" normally, the Pages path (`/permo/`) in the demo build. */
const BASENAME = import.meta.env.BASE_URL.replace(/\/+$/, "") || "/";

export function App() {
  return (
    <BrowserRouter basename={BASENAME}>
      <AppProviders>
        <AppRoutes />
      </AppProviders>
    </BrowserRouter>
  );
}
