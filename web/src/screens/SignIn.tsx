import { useState, type FormEvent } from "react";
import { Navigate, useSearchParams } from "react-router";

import { useAuth } from "../api/auth";
import { ApiError, userMessage } from "../api/client";
import { safeNext } from "../app/paths";
import { copy } from "../copy";

function signInError(e: unknown): string {
  if (e instanceof ApiError) {
    if (e.status === 401) return copy.signIn.invalidCredentials;
    if (e.status === 429) return copy.signIn.tooManyAttempts(e.retryAfter);
  }
  return userMessage(e);
}

export function SignIn() {
  const { token, notice, signIn } = useAuth();
  const [params] = useSearchParams();
  const next = safeNext(params.get("next"));
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  if (token !== null) return <Navigate to={next} replace />;

  async function onSubmit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const typed = password;
    // The password is not kept: cleared from the field as soon as it is sent.
    setPassword("");
    setError(null);
    setBusy(true);
    try {
      await signIn(username, typed);
    } catch (err) {
      setError(signInError(err));
    } finally {
      setBusy(false);
    }
  }

  const noticeText =
    notice === "session-ended"
      ? copy.signIn.sessionEnded
      : notice === "signed-out"
        ? copy.signIn.signedOut
        : null;

  return (
    <main className="page page--narrow signin" id="main">
      <div className="sheet">
      <header className="page__header">
        <span className="brand">{copy.appName}</span>
        <h1>{copy.signIn.title}</h1>
        <p className="muted">{copy.signIn.intro}</p>
      </header>
      {noticeText !== null && error === null && (
        <p className="notice" role="status">
          {noticeText}
        </p>
      )}
      {/* method="post": even without scripts the password never lands in the URL. */}
      <form className="form" method="post" onSubmit={(e) => void onSubmit(e)}>
        <label className="field">
          <span>{copy.signIn.username}</span>
          <input
            name="username"
            autoComplete="username"
            autoCapitalize="none"
            spellCheck={false}
            required
            value={username}
            onChange={(e) => setUsername(e.target.value)}
          />
        </label>
        <label className="field">
          <span>{copy.signIn.password}</span>
          <input
            name="password"
            type="password"
            autoComplete="current-password"
            required
            value={password}
            onChange={(e) => setPassword(e.target.value)}
          />
        </label>
        {error !== null && (
          <p className="notice notice--error" role="alert">
            <span aria-hidden="true" className="notice__icon">
              !
            </span>
            {error}
          </p>
        )}
        <button type="submit" className="button button--primary" disabled={busy}>
          {busy ? copy.signIn.submitting : copy.signIn.submit}
        </button>
      </form>
      </div>
    </main>
  );
}
