import type { ReactNode } from "react";
import { Navigate, Route, Routes, useLocation } from "react-router";

import { useAuth } from "../api/auth";
import { copy } from "../copy";
import { MapScreen } from "../map/MapScreen";
import { OverridesReport } from "../override/OverridesReport";
import { PermitDetail } from "../permits/PermitDetail";
import { PermitList } from "../permits/PermitList";
import { SignIn } from "../screens/SignIn";
import { SitePicker } from "../screens/SitePicker";
import { paths } from "./paths";
import { Shell } from "./Shell";

function RequireAuth({ children }: { children: ReactNode }) {
  const { token } = useAuth();
  const location = useLocation();
  if (token === null) {
    const here = location.pathname + location.search;
    const to = here === paths.sites ? paths.signIn : `${paths.signIn}?next=${encodeURIComponent(here)}`;
    return <Navigate to={to} replace />;
  }
  return <>{children}</>;
}

/** Stand-in for screens built in later tasks. */
function Placeholder({ title }: { title: string }) {
  return (
    <section className="screen">
      <h1>{title}</h1>
      <p className="muted">{copy.placeholder.comingSoon}</p>
    </section>
  );
}

export function AppRoutes() {
  return (
    <Routes>
      <Route path="/sign-in" element={<SignIn />} />
      <Route
        path="/"
        element={
          <RequireAuth>
            <SitePicker />
          </RequireAuth>
        }
      />
      <Route
        path="/sites/:site"
        element={
          <RequireAuth>
            <Shell />
          </RequireAuth>
        }
      >
        <Route index element={<Navigate to="map" replace />} />
        <Route path="map" element={<MapScreen />} />
        <Route path="permits" element={<PermitList />} />
        <Route path="permits/:permit" element={<PermitDetail />} />
        <Route path="check" element={<Placeholder title={copy.shell.check} />} />
        <Route path="overrides" element={<OverridesReport />} />
      </Route>
      <Route path="*" element={<Navigate to="/" replace />} />
    </Routes>
  );
}
