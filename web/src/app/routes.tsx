import type { ReactNode } from "react";
import { Navigate, Route, Routes, useLocation, useParams } from "react-router";

import { useAuth } from "../api/auth";
import { copy } from "../copy";
import { MapScreen } from "../map/MapScreen";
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
  const { permit } = useParams();
  return (
    <section className="screen">
      <h1>
        {title}
        {permit !== undefined && <span className="mono"> {permit}</span>}
      </h1>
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
        <Route path="permits" element={<Placeholder title={copy.shell.permits} />} />
        <Route path="permits/:permit" element={<Placeholder title={copy.shell.permits} />} />
        <Route path="check" element={<Placeholder title={copy.shell.check} />} />
        <Route path="overrides" element={<Placeholder title={copy.shell.overrides} />} />
      </Route>
      <Route path="*" element={<Navigate to="/" replace />} />
    </Routes>
  );
}
