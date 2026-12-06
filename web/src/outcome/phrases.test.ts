import { describe, expect, it } from "vitest";
import type { Reason } from "../api/events";
import type { AreaView, PermitView } from "../api/queries";
import { familyOf, hazardWords, lineFacts, phraseReasons, REASON_FAMILIES, type PhraseContext } from "./phrases";

const r = (
  code: string,
  related: string[] = [],
  message = `server: ${code}`,
): Reason => ({
  code,
  source: "core",
  message,
  related,
});

const ctx: PhraseContext = {
  permits: new Map([
    ["GAS-1", { id: "GAS-1", work_type: "core/gas-line-work" } as PermitView],
  ]),
  workTypes: new Map([["core/gas-line-work", "Gas-line work"]]),
  areas: new Map([
    ["EVAC-1", { area: "EVAC-1", label: "Evacuation route" } as AreaView],
  ]),
  requestedWorkType: "Hot work",
};

const line = (reasons: Reason[]) => {
  const l = phraseReasons(reasons, ctx)[0];
  if (!l) throw new Error("no line");
  return l;
};

describe("lineFacts", () => {
  it("the_line_then_each_message_once", () => {
    const hz = ["ignition", "sparks"].map((t) => r(`hazard:${t}`, ["permit:GAS-1"]));
    const l = line([...hz, r("hazard:sparks", ["permit:GAS-1"])]);
    expect(lineFacts(l)).toEqual([l.text, "server: hazard:ignition", "server: hazard:sparks"]);
    // A line that is the server's message is not repeated.
    const unknown = line([r("zzz", [], "Something new.")]);
    expect(lineFacts(unknown)).toEqual(["Something new."]);
  });
});

describe("phraseReasons", () => {
  it("groups_hazards_by_permit", () => {
    const hz = ["flammable-atmosphere", "ignition", "sparks"].map((t) =>
      r(`hazard:${t}`, ["permit:GAS-1"]),
    );
    const lines = phraseReasons(hz, ctx);
    expect(lines).toHaveLength(1);
    expect(lines[0]?.text).toBe(
      "Gas-line work GAS-1 is under way here. Hazards: flammable atmosphere, ignition, sparks.",
    );
    expect(lines[0]?.reasons).toHaveLength(3);
    expect(lines[0]?.permit).toBe("GAS-1");
  });

  it("matrix_forbidden_phrase", () => {
    expect(line([r("matrix:forbidden", ["permit:GAS-1"])]).text).toBe(
      "Hot work is never allowed near gas-line work (GAS-1).",
    );
  });
  it("matrix_conditional_phrase", () => {
    expect(line([r("matrix:conditional", ["permit:GAS-1"])]).text).toBe(
      "Hot work near gas-line work (GAS-1) needs controls.",
    );
  });
  it("area_closed_phrase_with_prefix", () => {
    expect(line([r("area-closed", ["area:EVAC-1"])]).text).toBe(
      "This area is closed: Evacuation route.",
    );
  });
  it("area_closed_phrase", () => {
    expect(line([r("area-closed", ["EVAC-1"])]).text).toBe(
      "This area is closed: Evacuation route.",
    );
    expect(line([r("area-closed", ["area:X-2"])]).text).toBe(
      "This area is closed: X-2.",
    );
  });
  it("control_missing_phrase", () => {
    expect(line([r("control-missing:fire-watch")]).text).toBe(
      "Needs fire watch confirmed.",
    );
  });
  it("control_expired_phrase", () => {
    expect(line([r("control-expired:fire-watch")]).text).toBe(
      "Fire watch has expired. Confirm it again.",
    );
  });
  it("system_locked_out_phrase", () => {
    const l = line([
      r(
        "system-locked-out:boiler-1:cert-1,cert-2",
        [],
        "System Boiler is locked out under certificate cert-1",
      ),
    ]);
    expect(l.text).toBe("boiler-1 is locked out (cert-1, cert-2).");
    expect(l.text).not.toContain("System Boiler");
    expect(line([r("system-locked-out:boiler-1:")]).text).toBe(
      "boiler-1 is locked out.",
    );
  });
  it("atmosphere_unsafe_phrase_uses_the_label", () => {
    const l = line([
      r(
        "atmosphere-unsafe:oxygen-deficiency:tank-1",
        [],
        "Oxygen 18 % vol in Tank 1 (test GT-1)",
      ),
    ]);
    expect(l.text).toBe("Unsafe air: Oxygen 18 % vol in Tank 1 (test GT-1)");
  });
  it("system_locked_out_phrase_names_the_system", () => {
    const named = { ...ctx, systems: new Map([["boiler-1", "Boiler 1"]]) };
    const l = phraseReasons([r("system-locked-out:boiler-1:cert-1")], named)[0];
    expect(l?.text).toBe("Boiler 1 is locked out (cert-1).");
  });
  it("constraint_failure_phrase", () => {
    expect(line([r("constraint-failure:max-two")]).text).toBe(
      "A site rule (max-two) is not met.",
    );
  });
  it("input_error_phrase", () => {
    for (const code of [
      "invalid-input",
      "unknown-work-type",
      "unknown-hazard",
      "no-level-data",
    ]) {
      expect(line([r(code, [], "bad thing")]).text).toBe(
        "Permo couldn't check this: bad thing",
      );
    }
  });
  it("unknown_code_uses_server_message", () => {
    const x = r("future:thing", [], "hello");
    expect(line([x]).text).toBe("hello");
  });
  it("unknown_related_permit_keeps_the_line", () => {
    const lines = phraseReasons([r("hazard:sparks", ["permit:ZZ-9"])], ctx);
    expect(lines).toHaveLength(1);
    expect(lines[0]?.text).toBe("ZZ-9 is under way here. Hazards: sparks.");
    expect(lines[0]?.permit).toBe("ZZ-9");
  });
  it("no_reason_dropped", () => {
    const input = [
      r("hazard:a", ["permit:GAS-1"]),
      r("matrix:forbidden", ["permit:GAS-1"]),
      r("hazard:b", ["permit:ZZ-9"]),
      r("hazard:c", ["permit:GAS-1"]),
      r("area-closed", ["area:EVAC-1"]),
      r("future:thing"),
      r("hazard:d"),
      r("invalid-input"),
    ];
    const lines = phraseReasons(input, ctx);
    expect(lines.reduce((n, l) => n + l.reasons.length, 0)).toBe(input.length);
    expect(lines.map((l) => l.reasons[0]?.code)).toEqual([
      "hazard:a",
      "matrix:forbidden",
      "hazard:b",
      "area-closed",
      "future:thing",
      "hazard:d",
      "invalid-input",
    ]);
    expect(lines[0]?.reasons.map((x) => x.code)).toEqual([
      "hazard:a",
      "hazard:c",
    ]);
  });
  it("hazardWords", () => {
    expect(hazardWords("flammable-atmosphere")).toBe("flammable atmosphere");
  });
});

describe("reason families", () => {
  it("maps wire codes to families", () => {
    expect(familyOf("hazard:hot-work")).toBe("hazard");
    expect(familyOf("matrix:forbidden")).toBe("matrix-forbidden");
    expect(familyOf("system-locked-out:LV-2:ISO-1")).toBe("system-locked-out");
    expect(familyOf("no-level-data")).toBe("no-level-data");
    expect(familyOf("brand-new-code")).toBeUndefined();
    expect(REASON_FAMILIES.length).toBe(13);
  });

  it("tags each line with a help key", () => {
    expect(phraseReasons([r("area-closed", ["EVAC-1"])], ctx)[0]?.helpKey).toBe("area-closed");
    expect(phraseReasons([r("brand-new-code")], ctx)[0]?.helpKey).toBe("generic");
    const grouped = phraseReasons(
      [r("hazard:a", ["permit:GAS-1"]), r("hazard:b", ["permit:GAS-1"])],
      ctx,
    );
    expect(grouped).toHaveLength(1);
    expect(grouped[0]?.helpKey).toBe("hazard");
  });
});
