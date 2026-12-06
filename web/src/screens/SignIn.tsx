import { useState, type FormEvent } from "react";
import { Navigate, useSearchParams } from "react-router";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

import { useAuth } from "../api/auth";
import { ApiError, userMessage } from "../api/client";
import { Notice } from "../app/Notice";
import { safeNext } from "../app/paths";
import { BrandMark } from "../app/BrandMark";
import { copy, roleLabel } from "../copy";
import { DEMO_PASSWORD } from "../demo/adapter";
import { DEMO } from "../demo/mode";
import { useDemoPeople } from "../demo/people";

function signInError(e: unknown): string {
  if (e instanceof ApiError) {
    if (e.status === 401) return copy.signIn.invalidCredentials;
    if (e.status === 429) return copy.signIn.tooManyAttempts(e.retryAfter);
  }
  return userMessage(e);
}

/** The demo's sample people; picking one fills the form. */
function DemoPeople({ onPick }: { onPick: (name: string) => void }) {
  const people = useDemoPeople();
  if (people === undefined) return null;
  if (people.length === 0) return <Notice tone="problem">{copy.demo.peopleUnavailable}</Notice>;
  return (
    <section className="grid gap-2.5" aria-labelledby="demo-people-title">
      <div className="grid gap-1">
        <h2 id="demo-people-title" className="text-sm font-bold">
          {copy.demo.peopleTitle}
        </h2>
        <p className="text-xs text-muted-foreground">{copy.demo.peopleIntro}</p>
      </div>
      <ul className="grid gap-1.5" aria-label={copy.demo.peopleTitle}>
        {people.map((p) => (
          <li key={p.name} className="flex items-center justify-between gap-3 rounded-xl border border-hairline px-3 py-2">
            <span className="grid min-w-0">
              <span className="text-sm font-semibold">{p.name}</span>
              <span className="truncate text-xs text-muted-foreground">{p.roles.map(roleLabel).join(", ")}</span>
            </span>
            <Button type="button" variant="outline" size="sm" onClick={() => onPick(p.name)}>
              {copy.demo.signInAs(p.name)}
            </Button>
          </li>
        ))}
      </ul>
    </section>
  );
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

  // A centred Card on the light grey page, outside the site shell.
  return (
    <main className="grid min-h-dvh place-items-center bg-canvas px-4 py-10" id="main">
      <Card className="w-full max-w-sm gap-6 rounded-3xl border-0 px-6 py-8 shadow-canvas sm:px-8 sm:py-10">
        <header className="grid gap-4">
          <span className="flex items-center gap-2.5">
            <BrandMark />
            <span className="text-base font-extrabold tracking-[-0.02em]">{copy.appName}</span>
          </span>
          <div className="grid gap-1.5">
            <h1 className="text-[1.75rem] leading-tight font-extrabold tracking-[-0.02em]">{copy.signIn.title}</h1>
            <p className="text-sm text-muted-foreground">{copy.signIn.intro}</p>
          </div>
        </header>
        {noticeText !== null && error === null && <Notice role="status">{noticeText}</Notice>}
        {/* method="post": even without scripts the password never lands in the URL. */}
        <form className="grid gap-4" method="post" onSubmit={(e) => void onSubmit(e)}>
          <div className="grid gap-2">
            <Label htmlFor="signin-username">{copy.signIn.username}</Label>
            <Input
              id="signin-username"
              name="username"
              autoComplete="username"
              autoCapitalize="none"
              spellCheck={false}
              required
              className="h-11"
              value={username}
              onChange={(e) => setUsername(e.target.value)}
            />
          </div>
          <div className="grid gap-2">
            <Label htmlFor="signin-password">{copy.signIn.password}</Label>
            <Input
              id="signin-password"
              name="password"
              type="password"
              autoComplete="current-password"
              required
              className="h-11"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
            />
          </div>
          {error !== null && (
            <Notice tone="problem" role="alert">
              {error}
            </Notice>
          )}
          <Button type="submit" className="h-11 w-full font-bold" disabled={busy}>
            {busy ? copy.signIn.submitting : copy.signIn.submit}
          </Button>
        </form>
        {DEMO && (
          <DemoPeople
            onPick={(name) => {
              setUsername(name);
              setPassword(DEMO_PASSWORD);
              setError(null);
            }}
          />
        )}
      </Card>
    </main>
  );
}
