import type { ReactNode } from "react";
import { Navigate, Route, Routes, useLocation } from "react-router";

import { useAuth } from "../api/auth";
import { AreasScreen } from "../areas/AreasScreen";
import { CheckHere } from "../check/CheckHere";
import { GasScreen } from "../gas/GasScreen";
import { IsolationsScreen } from "../isolations/IsolationsScreen";
import { HelpScreen } from "../help/HelpScreen";
import { MapScreen } from "../map/MapScreen";
import { OverridesReport } from "../override/OverridesReport";
import { PeopleScreen } from "../people/PeopleScreen";
import { PermitsWorkspace } from "../permits/PermitsWorkspace";
import { Me } from "../screens/Me";
import { Overview } from "../screens/Overview";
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
        <Route index element={<Overview />} />
        <Route path="map" element={<MapScreen />} />
        {/* One workspace: the queue, and the selected permit beside it. */}
        <Route path="permits" element={<PermitsWorkspace />} />
        <Route path="permits/:permit" element={<PermitsWorkspace />} />
        <Route path="check" element={<CheckHere />} />
        <Route path="overrides" element={<OverridesReport />} />
        <Route path="me" element={<Me />} />
        <Route path="areas" element={<AreasScreen />} />
        <Route path="isolations" element={<IsolationsScreen />} />
        <Route path="gas" element={<GasScreen />} />
        <Route path="people" element={<PeopleScreen />} />
        <Route path="help" element={<HelpScreen />} />
        <Route path="help/:article" element={<HelpScreen />} />
      </Route>
      <Route path="*" element={<Navigate to="/" replace />} />
    </Routes>
  );
}
