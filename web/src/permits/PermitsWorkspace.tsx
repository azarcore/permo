// Permits, at /permits and /permits/:permit: the queue on the left, the
// selected permit in the middle and its context on the right ("Pick a
// permit" while none is selected). The "New permit" form opens under the
// header. On a phone the list is on its own and a permit is its own page.

import { MousePointerClickIcon, PlusIcon, XIcon } from "lucide-react";
import { useState } from "react";
import { useParams } from "react-router";

import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";

import { PageHeader } from "../app/PageHeader";
import { PHONE, useMediaQuery } from "../app/useMediaQuery";
import { copy } from "../copy";
import { CreatePermit } from "./CreatePermit";
import { PermitDetail } from "./PermitDetail";
import { PermitList } from "./PermitList";

function PickAPermit() {
  return (
    <Card className="items-center gap-2 rounded-xl border-dashed px-6 py-16 text-center shadow-none">
      <MousePointerClickIcon aria-hidden="true" className="mb-1 size-6 text-muted-foreground" />
      <h2 className="text-base font-semibold">{copy.permits.pickPermit}</h2>
      <p className="max-w-72 text-sm text-muted-foreground">{copy.permits.pickPermitHint}</p>
    </Card>
  );
}

export function PermitsWorkspace() {
  const { site = "", permit } = useParams();
  const phone = useMediaQuery(PHONE);
  const [creating, setCreating] = useState(false);
  // Opening a permit (e.g. "Open HOT-2" after creating it) closes the form.
  const [shownPermit, setShownPermit] = useState(permit);
  if (permit !== shownPermit) {
    setShownPermit(permit);
    setCreating(false);
  }

  // A phone shows the permit as its own page, with a link back to the list.
  if (phone && permit !== undefined) return <PermitDetail key={permit} site={site} id={permit} phone />;

  return (
    <section className="grid gap-6" aria-labelledby="permits-title">
      <PageHeader
        titleId="permits-title"
        title={copy.permits.title}
        subtitle={copy.permits.intro}
        actions={
          <Button
            variant={creating ? "outline" : "default"}
            aria-expanded={creating}
            className={creating ? undefined : "shadow-md shadow-primary/25"}
            onClick={() => setCreating((c) => !c)}
          >
            {creating ? <XIcon aria-hidden="true" /> : <PlusIcon aria-hidden="true" />}
            {creating ? copy.permits.hideNew : copy.permits.newPermit}
          </Button>
        }
      />

      {creating && (
        <Card className="gap-0 rounded-xl p-5 shadow-xs md:p-6">
          <CreatePermit site={site} />
        </Card>
      )}

      {phone ? (
        <PermitList site={site} />
      ) : (
        <div className="grid items-start gap-4 md:grid-cols-[17rem_minmax(0,1fr)] xl:grid-cols-[19rem_minmax(0,1fr)]">
          <PermitList site={site} selected={permit} />
          {permit === undefined ? <PickAPermit /> : <PermitDetail key={permit} site={site} id={permit} phone={false} />}
        </div>
      )}
    </section>
  );
}
