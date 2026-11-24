// Sign-in state. The token lives in memory and in sessionStorage (never
// localStorage) so a reload keeps the session but closing the tab ends it;
// passwords are passed straight to the server and never kept.

import { useQueryClient } from "@tanstack/react-query";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useNavigate } from "react-router";

import { api, configureApi, resetSeqs, type TokenResponse, type WhoamiResponse } from "./client";

export const TOKEN_KEY = "permo.token";
/** Shown in the server's token list; never personal data. */
const TOKEN_LABEL = "web browser";

/** Why the user is on the sign-in screen, when it was not their choice. */
export type AuthNotice = "session-ended" | "signed-out";

export interface Auth {
  token: string | null;
  actor: string | null;
  notice: AuthNotice | null;
  signIn(username: string, password: string): Promise<void>;
  signOut(): Promise<void>;
}

const AuthContext = createContext<Auth | null>(null);

function readStoredToken(): string | null {
  try {
    return sessionStorage.getItem(TOKEN_KEY);
  } catch {
    return null;
  }
}

function storeToken(token: string | null): void {
  try {
    if (token === null) sessionStorage.removeItem(TOKEN_KEY);
    else sessionStorage.setItem(TOKEN_KEY, token);
  } catch {
    // Storage blocked: the token still lives in memory for this page.
  }
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const tokenRef = useRef<string | null>(readStoredToken());
  const [token, setToken] = useState<string | null>(tokenRef.current);
  const [actor, setActor] = useState<string | null>(null);
  const [notice, setNotice] = useState<AuthNotice | null>(null);

  const discard = useCallback(
    (why: AuthNotice) => {
      tokenRef.current = null;
      storeToken(null);
      setToken(null);
      setActor(null);
      setNotice(why);
      queryClient.clear();
      resetSeqs();
    },
    [queryClient],
  );

  // Configured during render (idempotent), not in an effect: children's
  // effects run first and their first requests already need the token.
  // A token 401 drops the token; the route guard then sends the user to
  // sign-in with the current route as `next`. A 401 for a token that is no
  // longer current (a request sent before sign-out or a new sign-in) is
  // stale and must not end the fresh session.
  configureApi({
    getToken: () => tokenRef.current,
    onUnauthorized: (tokenUsed) => {
      if (tokenUsed === null || tokenUsed !== tokenRef.current) return;
      discard("session-ended");
    },
  });

  useEffect(() => {
    if (token === null) return;
    let cancelled = false;
    api
      .get<WhoamiResponse>("/api/whoami")
      .then((who) => {
        if (!cancelled) setActor(who.actor);
      })
      .catch(() => {
        // A 401 is handled by onUnauthorized; otherwise the name stays unknown.
      });
    return () => {
      cancelled = true;
    };
  }, [token]);

  const signIn = useCallback(async (username: string, password: string) => {
    const res = await api.post<TokenResponse>(
      "/api/auth/token",
      { username, password, label: TOKEN_LABEL },
    );
    tokenRef.current = res.token;
    storeToken(res.token);
    setNotice(null);
    setToken(res.token);
  }, []);

  const signOut = useCallback(async () => {
    try {
      // Revokes this token on the server (a 401 means it already was).
      await api.post<undefined>("/api/auth/sign-out", undefined);
    } catch {
      // The token is discarded locally either way.
    } finally {
      discard("signed-out");
      navigate("/sign-in", { replace: true });
    }
  }, [discard, navigate]);

  const value = useMemo<Auth>(
    () => ({ token, actor, notice, signIn, signOut }),
    [token, actor, notice, signIn, signOut],
  );
  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): Auth {
  const auth = useContext(AuthContext);
  if (auth === null) throw new Error("useAuth outside AuthProvider");
  return auth;
}
